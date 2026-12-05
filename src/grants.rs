use std::collections::HashMap;

use laravel::db::{self, values};
use laravel::model::update;
use serde::Serialize;

use crate::capabilities::{self, Capability, CapabilityKey, Owner};
use crate::models::{Connection, Grant, GrantMode, Liveness};
use crate::modules;
use crate::notifications;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Permission {
    pub capability: &'static str,
    pub title: &'static str,
    pub mode: Option<GrantMode>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Applied,
    CapabilityMissing,
    ConnectionMissing,
    ConnectionEnded,
    ModeNotSettable,
}

pub async fn permissions(owner_id: i64, connection_id: i64) -> laravel::Result<Option<Vec<Permission>>> {
    let exists = Connection::query()
        .filter(Connection::id.eq(connection_id) & Connection::user_id.eq(owner_id))
        .exists()
        .await?;
    if !exists {
        return Ok(None);
    }

    let rows = Grant::query()
        .filter(Grant::user_id.eq(owner_id) & Grant::connection_id.eq(connection_id))
        .get()
        .await?;
    let modes: HashMap<String, GrantMode> = rows.into_iter().map(|row| (row.capability, row.mode)).collect();
    let catalog = capabilities::catalog().await?;

    Ok(Some(
        catalog
            .all()
            .iter()
            .map(|capability| Permission {
                capability: capability.key().as_str(),
                title: capability.title(),
                mode: modes.get(capability.key().as_str()).copied(),
            })
            .collect(),
    ))
}

pub async fn notifications_allowed_by_connection(owner_id: i64) -> laravel::Result<HashMap<i64, bool>> {
    let rows = Grant::query()
        .filter(
            Grant::user_id.eq(owner_id)
                & Grant::capability.eq(notifications::SEND.as_str())
                & Grant::mode.eq(GrantMode::Allow),
        )
        .get()
        .await?;

    Ok(rows.into_iter().map(|row| (row.connection_id, true)).collect())
}

pub async fn set(
    owner_id: i64,
    connection_id: i64,
    capability: CapabilityKey,
    mode: GrantMode,
) -> laravel::Result<Change> {
    let catalog = capabilities::catalog().await?;
    let Some(capability) = catalog.find(capability.as_str()).copied() else {
        return Ok(Change::CapabilityMissing);
    };

    db::transaction_with_attempts(3, async |_| {
        let Some(connection) = Connection::query()
            .filter(Connection::id.eq(connection_id) & Connection::user_id.eq(owner_id))
            .shared_lock()
            .first()
            .await?
        else {
            return Ok(Change::ConnectionMissing);
        };

        let now = laravel::now().timestamp();
        if matches!(connection.liveness(now), Liveness::Revoked | Liveness::Ended) {
            return Ok(Change::ConnectionEnded);
        }

        if !capability.settable_modes().contains(&mode) {
            return Ok(Change::ModeNotSettable);
        }

        let key = capability.key().as_str();
        let inserted = db::table("grants")
            .insert_or_ignore(values! {
                user_id: owner_id,
                connection_id: connection_id,
                capability: key,
                mode: mode,
                created_at: now,
                updated_at: now,
            })
            .await?;
        if inserted == 0 {
            update!(Grant::query().filter(
                Grant::user_id.eq(owner_id)
                    & Grant::connection_id.eq(connection_id)
                    & Grant::capability.eq(key)
            ) {
                mode: mode,
            })
            .await?;
        }

        Ok(Change::Applied)
    })
    .await
}

pub async fn remove(owner_id: i64, connection_id: i64, capability: CapabilityKey) -> laravel::Result<Change> {
    db::transaction_with_attempts(3, async |_| {
        let Some(connection) = Connection::query()
            .filter(Connection::id.eq(connection_id) & Connection::user_id.eq(owner_id))
            .shared_lock()
            .first()
            .await?
        else {
            return Ok(Change::ConnectionMissing);
        };

        let now = laravel::now().timestamp();
        if matches!(connection.liveness(now), Liveness::Revoked | Liveness::Ended) {
            return Ok(Change::ConnectionEnded);
        }

        Grant::query()
            .filter(
                Grant::user_id.eq(owner_id)
                    & Grant::connection_id.eq(connection_id)
                    & Grant::capability.eq(capability.as_str()),
            )
            .delete()
            .await?;

        Ok(Change::Applied)
    })
    .await
}

pub(crate) async fn mode_locked(
    user_id: i64,
    connection_id: i64,
    capability: CapabilityKey,
) -> laravel::Result<Option<GrantMode>> {
    Grant::query()
        .filter(
            Grant::user_id.eq(user_id)
                & Grant::connection_id.eq(connection_id)
                & Grant::capability.eq(capability.as_str()),
        )
        .shared_lock()
        .value(Grant::mode)
        .await
}

pub(crate) async fn visible(user_id: i64, connection_id: i64) -> laravel::Result<Vec<Capability>> {
    let Some(connection) = Connection::query()
        .filter(Connection::id.eq(connection_id) & Connection::user_id.eq(user_id))
        .first()
        .await?
    else {
        return Ok(Vec::new());
    };

    let now = laravel::now().timestamp();
    if connection.liveness(now) != Liveness::Active {
        return Ok(Vec::new());
    }

    let rows = Grant::query()
        .filter(
            Grant::user_id.eq(user_id)
                & Grant::connection_id.eq(connection_id)
                & Grant::mode.is_in([GrantMode::Allow, GrantMode::Ask]),
        )
        .get()
        .await?;
    let granted: Vec<String> = rows.into_iter().map(|row| row.capability).collect();
    let on = modules::on_keys().await?;
    let catalog = capabilities::catalog().await?;

    Ok(catalog
        .all()
        .iter()
        .filter(|capability| granted.iter().any(|key| key == capability.key().as_str()))
        .filter(|capability| match capability.owner() {
            Owner::Core => true,
            Owner::Module(module) => on.contains(&module),
        })
        .copied()
        .collect())
}
