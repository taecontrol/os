use std::collections::HashSet;

use laravel::config::Config;
use laravel::config::filesystems::{DiskConfig, Filesystems};
use laravel::container::{Container, Registrar};
use laravel::db::{self, col, values};
use laravel::foundation::ServiceProvider;
use laravel::prelude::*;
use laravel::storage;
use laravel::str::Uuid;
use laravel::stream::TryStreamExt;

pub const OBJECT_PREFIX: &str = "os-managed/v1";
const PENDING_TTL_HOURS: i64 = 1;
const REAP_BATCH_SIZE: usize = 500;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Claim {
    id: String,
    object_key: String,
}

impl Claim {
    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn object_key(&self) -> &str {
        &self.object_key
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReapReport {
    pub expired_tickets: u64,
    pub expired_claims: u64,
    pub deleted_objects: u64,
    pub failed_objects: u64,
    pub skipped_blast_radius: bool,
}

#[derive(Debug)]
pub struct ReapFailure {
    pub error: laravel::Error,
    pub expired_tickets: u64,
    pub expired_claims: u64,
}

pub fn object_key(claim_id: &str) -> String {
    format!("{OBJECT_PREFIX}/{claim_id}")
}

pub fn is_valid_claim_id(raw: &str) -> bool {
    raw.len() == 36 && Uuid::parse_str(raw).is_ok_and(|parsed| parsed.to_string() == raw)
}

pub async fn reserve(user_id: i64) -> laravel::Result<Claim> {
    let id = Uuid::new_v4().to_string();
    let expires_at = laravel::now().plus(PENDING_TTL_HOURS.hours()).timestamp();

    db::table("private_storage_claims")
        .insert(values! {
            id: id.as_str(),
            user_id: user_id,
            expires_at: expires_at,
        })
        .await?;

    Ok(Claim {
        object_key: object_key(&id),
        id,
    })
}

pub async fn publish(user_id: i64, claim_id: &str) -> laravel::Result<bool> {
    let now = laravel::now().timestamp();
    let updated = db::table("private_storage_claims")
        .filter(
            col("user_id").eq(user_id)
                & col("id").eq(claim_id)
                & (col("expires_at").is_null() | col("expires_at").gt(now)),
        )
        .update(values! {
            expires_at: Option::<laravel::time::Timestamp>::None,
        })
        .await?;

    Ok(updated > 0)
}

pub async fn release(user_id: i64, claim_id: &str) {
    match db::table("private_storage_claims")
        .filter(col("user_id").eq(user_id) & col("id").eq(claim_id) & col("expires_at").is_not_null())
        .delete()
        .await
    {
        Ok(deleted) if deleted > 0 => delete_objects(&[object_key(claim_id)]).await,
        Ok(_) => {}
        Err(error) => {
            tracing::warn!(%error, "OS could not delete a pending storage claim");
        }
    }
}

pub async fn delete_objects(keys: &[String]) {
    if keys.is_empty() {
        return;
    }

    let mut failed = 0_u64;
    for key in keys {
        if storage::delete(key).await.is_err() {
            failed += 1;
        }
    }
    if failed > 0 {
        tracing::warn!(
            failed,
            total = keys.len(),
            "OS left storage objects for the daily reaper"
        );
    }
}

pub fn verify_private_disk(config: &Config) -> Result<(), String> {
    let filesystems = config.section::<Filesystems>();
    let mut visited = HashSet::new();
    check_disk_private(filesystems, &filesystems.default, &mut visited)
}

fn check_disk_private(filesystems: &Filesystems, name: &str, visited: &mut HashSet<String>) -> Result<(), String> {
    if !visited.insert(name.to_owned()) {
        return Err(format!("filesystem disk `{name}` has a cyclic read-through reference"));
    }
    let Some(disk) = filesystems.disks.get(name) else {
        return Err(format!("default filesystem disk `{name}` is not configured"));
    };
    match disk {
        DiskConfig::Local(local) => {
            if local.public {
                Err(format!("default filesystem disk `{name}` is marked public"))
            } else {
                Ok(())
            }
        }
        DiskConfig::LaravelCloud(cloud) => {
            if cloud.public_url.is_some() {
                Err(format!("default filesystem disk `{name}` has a public URL configured"))
            } else {
                Ok(())
            }
        }
        DiskConfig::S3(s3) => {
            if s3.public_url.is_some() {
                Err(format!("default filesystem disk `{name}` has a public URL configured"))
            } else {
                Ok(())
            }
        }
        DiskConfig::ReadThrough(through) => {
            check_disk_private(filesystems, &through.primary, visited)?;
            check_disk_private(filesystems, &through.fallback, visited)
        }
    }
}

pub async fn reap() -> Result<ReapReport, ReapFailure> {
    let prefix = format!("{OBJECT_PREFIX}/");
    let listed: Vec<String> = match storage::files(OBJECT_PREFIX) {
        Ok(stream) => stream.try_collect().await.map_err(|error| ReapFailure {
            error,
            expired_tickets: 0,
            expired_claims: 0,
        })?,
        Err(error) if error.is::<storage::NotFound>() => Vec::new(),
        Err(error) => {
            return Err(ReapFailure {
                error,
                expired_tickets: 0,
                expired_claims: 0,
            });
        }
    };

    let now = laravel::now().timestamp();
    let expired_tickets = db::table("transfer_tickets")
        .filter(col("expires_at").le(now))
        .delete()
        .await
        .map_err(|error| ReapFailure {
            error,
            expired_tickets: 0,
            expired_claims: 0,
        })?;
    let expired_claims = db::table("private_storage_claims")
        .filter(col("expires_at").is_not_null() & col("expires_at").le(now))
        .delete()
        .await
        .map_err(|error| ReapFailure {
            error,
            expired_tickets,
            expired_claims: 0,
        })?;

    let managed: Vec<(String, String)> = listed
        .into_iter()
        .filter_map(|path| {
            let suffix = path.strip_prefix(&prefix)?.to_owned();
            is_valid_claim_id(&suffix).then_some((suffix, path))
        })
        .collect();

    if managed.is_empty() {
        return Ok(ReapReport {
            expired_tickets,
            expired_claims,
            deleted_objects: 0,
            failed_objects: 0,
            skipped_blast_radius: false,
        });
    }

    let mut live_ids = HashSet::new();
    for chunk in managed.chunks(REAP_BATCH_SIZE) {
        let ids: Vec<&str> = chunk.iter().map(|(id, _)| id.as_str()).collect();
        let found: Vec<String> = db::table("private_storage_claims")
            .use_write_connection()
            .filter(col("id").is_in(ids))
            .pluck("id")
            .await
            .map_err(|error| ReapFailure {
                error,
                expired_tickets,
                expired_claims,
            })?;
        live_ids.extend(found);
    }

    let orphans: Vec<&str> = managed
        .iter()
        .filter(|(id, _)| !live_ids.contains(id))
        .map(|(_, path)| path.as_str())
        .collect();

    if orphans.len() * 2 > managed.len() {
        tracing::error!(
            total_objects = managed.len(),
            orphan_objects = orphans.len(),
            "OS skipped storage reaping because more than half of managed objects appeared unreferenced"
        );
        return Ok(ReapReport {
            expired_tickets,
            expired_claims,
            deleted_objects: 0,
            failed_objects: 0,
            skipped_blast_radius: true,
        });
    }

    let mut deleted_objects = 0_u64;
    let mut failed_objects = 0_u64;
    for path in orphans {
        match storage::delete(path).await {
            Ok(()) => deleted_objects += 1,
            Err(error) => {
                failed_objects += 1;
                tracing::warn!(%error, "OS could not delete an unreferenced storage object");
            }
        }
    }

    Ok(ReapReport {
        expired_tickets,
        expired_claims,
        deleted_objects,
        failed_objects,
        skipped_blast_radius: false,
    })
}

async fn reap_scheduled() -> laravel::Result<()> {
    match reap().await {
        Ok(report) if report.failed_objects > 0 => {
            tracing::error!(
                failed_objects = report.failed_objects,
                deleted_objects = report.deleted_objects,
                "OS finished daily storage reaping with object deletion failures"
            );
        }
        Ok(_) => {}
        Err(failure) => {
            tracing::error!(error = %failure.error, "OS could not run the daily storage reaper");
        }
    }
    Ok(())
}

pub struct Provider;

impl ServiceProvider for Provider {
    fn register(&self, app: &mut Registrar) {
        app.schedule().call(reap_scheduled).daily();
    }

    async fn boot(&self, app: &Container) -> laravel::Result<()> {
        verify_private_disk(app.config()).map_err(|problem| {
            laravel::Error::msg(format!(
                "OS refuses to start with a non-private default storage disk: {problem}."
            ))
        })
    }
}
