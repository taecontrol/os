use std::collections::HashMap;

use laravel::db::{self, Condition, values};
use laravel::model::update;
use serde::Serialize;

use crate::capabilities::{self, Capability, CapabilityKey, Catalog, Owner, Scope, Tool};
use crate::config::database::reserve_sqlite_writer;
use crate::events::{self, ConnectionsUpdated, SpacesUpdated};
use crate::models::{Connection, Grant, GrantMode, Liveness, Space};
use crate::modules;
use crate::notifications;
use crate::spaces::SpaceId;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GrantScope {
    Installation,
    Space(SpaceId),
}

impl GrantScope {
    const fn fits(self, scope: Scope) -> bool {
        matches!(
            (self, scope),
            (Self::Installation, Scope::Installation) | (Self::Space(_), Scope::Space)
        )
    }

    const fn space_id(self) -> Option<i64> {
        match self {
            Self::Installation => None,
            Self::Space(id) => Some(id.get()),
        }
    }

    fn rows(self) -> Condition {
        match self {
            Self::Installation => Grant::space_id.is_null(),
            Self::Space(id) => Grant::space_id.eq(id.get()),
        }
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Permission {
    pub capability: &'static str,
    pub title: &'static str,
    pub mode: Option<GrantMode>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpaceGrant {
    pub connection_id: i64,
    pub space_id: i64,
    pub capability: &'static str,
    pub mode: GrantMode,
}

impl SpaceGrant {
    pub const fn is_reaching(&self) -> bool {
        matches!(self.mode, GrantMode::Allow | GrantMode::Ask)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Applied,
    CapabilityMissing,
    ScopeMismatch,
    ConnectionMissing,
    ConnectionEnded,
    SpaceMissing,
    ModeNotSettable,
}

pub async fn permissions(owner_id: i64, connection_id: i64) -> laravel::Result<Option<Vec<Permission>>> {
    if !owns_connection(owner_id, connection_id).await? {
        return Ok(None);
    }

    let rows = Grant::query()
        .use_write_connection()
        .filter(Grant::user_id.eq(owner_id) & Grant::connection_id.eq(connection_id) & Grant::space_id.is_null())
        .get()
        .await?;
    let modes: HashMap<String, GrantMode> = rows.into_iter().map(|row| (row.capability, row.mode)).collect();
    let catalog = capabilities::catalog().await?;

    Ok(Some(
        catalog
            .all()
            .iter()
            .filter(|capability| capability.scope() == Scope::Installation)
            .map(|capability| Permission {
                capability: capability.key().as_str(),
                title: capability.title(),
                mode: modes.get(capability.key().as_str()).copied(),
            })
            .collect(),
    ))
}

pub async fn space_permissions(owner_id: i64, connection_id: i64) -> laravel::Result<Option<Vec<SpaceGrant>>> {
    if !owns_connection(owner_id, connection_id).await? {
        return Ok(None);
    }

    Ok(Some(space_grants(owner_id, Some(connection_id)).await?))
}

pub async fn space_grants(owner_id: i64, connection_id: Option<i64>) -> laravel::Result<Vec<SpaceGrant>> {
    let mut query = Grant::query()
        .use_write_connection()
        .filter(Grant::user_id.eq(owner_id) & Grant::space_id.is_not_null());
    if let Some(connection_id) = connection_id {
        query = query.filter(Grant::connection_id.eq(connection_id));
    }
    let rows = query.order_by(Grant::id.asc()).get().await?;
    let catalog = capabilities::catalog().await?;

    Ok(rows
        .into_iter()
        .filter_map(|row| {
            let capability = space_capability(&catalog, &row.capability)?;
            Some(SpaceGrant {
                connection_id: row.connection_id,
                space_id: row.space_id?,
                capability: capability.key().as_str(),
                mode: row.mode,
            })
        })
        .collect())
}

pub async fn notifications_allowed_by_connection(owner_id: i64) -> laravel::Result<HashMap<i64, bool>> {
    allowed_by_connection(owner_id, notifications::SEND).await
}

pub async fn allowed_by_connection(owner_id: i64, capability: CapabilityKey) -> laravel::Result<HashMap<i64, bool>> {
    let rows = Grant::query()
        .use_write_connection()
        .filter(
            Grant::user_id.eq(owner_id)
                & Grant::capability.eq(capability.as_str())
                & Grant::space_id.is_null()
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
    scope: GrantScope,
    mode: GrantMode,
) -> laravel::Result<Change> {
    let catalog = capabilities::catalog().await?;
    let Some(capability) = catalog.find(capability.as_str()) else {
        return Ok(Change::CapabilityMissing);
    };
    if !scope.fits(capability.scope()) {
        return Ok(Change::ScopeMismatch);
    }
    let key = capability.key().as_str();
    let settable_modes = capability.settable_modes();

    let change = db::transaction_with_attempts(3, async |_| {
        reserve_sqlite_writer().await?;
        if let Some(refused) = lock_open_target(owner_id, connection_id, scope).await? {
            return Ok(refused);
        }

        if !settable_modes.contains(&mode) {
            return Ok(Change::ModeNotSettable);
        }

        let now = laravel::now().timestamp();
        let inserted = db::table("grants")
            .insert_or_ignore(values! {
                user_id: owner_id,
                connection_id: connection_id,
                capability: key,
                mode: mode,
                space_id: scope.space_id(),
                created_at: now,
                updated_at: now,
            })
            .await?;
        if inserted == 0 {
            update!(Grant::query().filter(
                Grant::user_id.eq(owner_id)
                    & Grant::connection_id.eq(connection_id)
                    & Grant::capability.eq(key)
                    & scope.rows()
            ) {
                mode: mode,
            })
            .await?;
        }

        Ok(Change::Applied)
    })
    .await?;

    Ok(announced(owner_id, change).await)
}

pub async fn remove(
    owner_id: i64,
    connection_id: i64,
    capability: CapabilityKey,
    scope: GrantScope,
) -> laravel::Result<Change> {
    let catalog = capabilities::catalog().await?;
    let Some(capability) = catalog.find(capability.as_str()) else {
        return Ok(Change::CapabilityMissing);
    };
    if !scope.fits(capability.scope()) {
        return Ok(Change::ScopeMismatch);
    }
    let key = capability.key().as_str();

    let change = db::transaction_with_attempts(3, async |_| {
        reserve_sqlite_writer().await?;
        if let Some(refused) = lock_open_target(owner_id, connection_id, scope).await? {
            return Ok(refused);
        }

        Grant::query()
            .filter(
                Grant::user_id.eq(owner_id)
                    & Grant::connection_id.eq(connection_id)
                    & Grant::capability.eq(key)
                    & scope.rows(),
            )
            .delete()
            .await?;

        Ok(Change::Applied)
    })
    .await?;

    Ok(announced(owner_id, change).await)
}

pub async fn clear_space(owner_id: i64, connection_id: i64, space: SpaceId) -> laravel::Result<Change> {
    let catalog = capabilities::catalog().await?;
    let space_capabilities: Vec<&'static str> = catalog
        .all()
        .iter()
        .filter(|capability| capability.scope() == Scope::Space)
        .map(|capability| capability.key().as_str())
        .collect();
    let scope = GrantScope::Space(space);

    let change = db::transaction_with_attempts(3, async |_| {
        reserve_sqlite_writer().await?;
        if let Some(refused) = lock_open_target(owner_id, connection_id, scope).await? {
            return Ok(refused);
        }
        if space_capabilities.is_empty() {
            return Ok(Change::Applied);
        }

        Grant::query()
            .filter(
                Grant::user_id.eq(owner_id)
                    & Grant::connection_id.eq(connection_id)
                    & Grant::capability.is_in(space_capabilities.clone())
                    & scope.rows(),
            )
            .delete()
            .await?;

        Ok(Change::Applied)
    })
    .await?;

    Ok(announced(owner_id, change).await)
}

async fn announced(owner_id: i64, change: Change) -> Change {
    if change == Change::Applied {
        events::publish(ConnectionsUpdated { user_id: owner_id }).await;
        events::publish(SpacesUpdated { user_id: owner_id }).await;
    }
    change
}

pub(crate) async fn standing_locked(
    user_id: i64,
    connection_id: i64,
    capability: CapabilityKey,
    scope: GrantScope,
) -> laravel::Result<Option<GrantMode>> {
    Grant::query()
        .filter(
            Grant::user_id.eq(user_id)
                & Grant::connection_id.eq(connection_id)
                & Grant::capability.eq(capability.as_str())
                & scope.rows(),
        )
        .shared_lock()
        .value(Grant::mode)
        .await
}

pub(crate) async fn in_spaces_locked(
    user_id: i64,
    connection_id: i64,
    capabilities: Vec<&'static str>,
) -> laravel::Result<Vec<SpaceGrant>> {
    let rows = Grant::query()
        .filter(
            Grant::user_id.eq(user_id)
                & Grant::connection_id.eq(connection_id)
                & Grant::space_id.is_not_null()
                & Grant::capability.is_in(capabilities.clone()),
        )
        .order_by(Grant::id.asc())
        .shared_lock()
        .get()
        .await?;

    Ok(rows
        .into_iter()
        .filter_map(|row| {
            let capability = capabilities.iter().find(|key| **key == row.capability)?;
            Some(SpaceGrant {
                connection_id: row.connection_id,
                space_id: row.space_id?,
                capability,
                mode: row.mode,
            })
        })
        .collect())
}

pub(crate) async fn reaching_installation_locked(
    user_id: i64,
    connection_id: i64,
    capabilities: Vec<&'static str>,
) -> laravel::Result<Vec<&'static str>> {
    if capabilities.is_empty() {
        return Ok(Vec::new());
    }

    let rows = Grant::query()
        .filter(
            Grant::user_id.eq(user_id)
                & Grant::connection_id.eq(connection_id)
                & Grant::space_id.is_null()
                & Grant::capability.is_in(capabilities.clone())
                & Grant::mode.is_in([GrantMode::Allow, GrantMode::Ask]),
        )
        .order_by(Grant::id.asc())
        .shared_lock()
        .get()
        .await?;

    Ok(rows
        .into_iter()
        .filter_map(|row| capabilities.iter().find(|key| **key == row.capability).copied())
        .collect())
}

pub(crate) async fn visible(user_id: i64, connection_id: i64) -> laravel::Result<Vec<Tool>> {
    let Some(connection) = Connection::query()
        .use_write_connection()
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
        .use_write_connection()
        .filter(
            Grant::user_id.eq(user_id)
                & Grant::connection_id.eq(connection_id)
                & Grant::mode.is_in([GrantMode::Allow, GrantMode::Ask]),
        )
        .get()
        .await?;
    let on = modules::on_keys().await?;
    let catalog = capabilities::catalog().await?;
    let is_on = |capability: &Capability| match capability.owner() {
        Owner::Core => true,
        Owner::Module(module) => on.contains(&module),
    };
    let granted = |capability: &Capability| {
        rows.iter().any(|row| {
            row.capability == capability.key().as_str()
                && match capability.scope() {
                    Scope::Installation => row.space_id.is_none(),
                    Scope::Space => row.space_id.is_some(),
                    Scope::Discovery => false,
                }
        })
    };
    let reaches_through = |scope: Scope| {
        catalog
            .all()
            .iter()
            .any(|capability| capability.scope() == scope && granted(capability) && is_on(capability))
    };

    Ok(catalog
        .all()
        .iter()
        .filter(|capability| match capability.scope() {
            Scope::Discovery => capability
                .discovered_through()
                .iter()
                .any(|scope| reaches_through(*scope)),
            Scope::Installation | Scope::Space => granted(capability) && is_on(capability),
        })
        .flat_map(|capability| capability.tools().iter().copied())
        .collect())
}

async fn owns_connection(owner_id: i64, connection_id: i64) -> laravel::Result<bool> {
    crate::connections::exists(owner_id, connection_id).await
}

async fn lock_open_target(owner_id: i64, connection_id: i64, scope: GrantScope) -> laravel::Result<Option<Change>> {
    let Some(connection) = Connection::query()
        .filter(Connection::id.eq(connection_id) & Connection::user_id.eq(owner_id))
        .shared_lock()
        .first()
        .await?
    else {
        return Ok(Some(Change::ConnectionMissing));
    };

    if let GrantScope::Space(space) = scope {
        let held = Space::query()
            .filter(Space::id.eq(space.get()) & Space::user_id.eq(owner_id))
            .shared_lock()
            .value(Space::id)
            .await?;
        if held.is_none() {
            return Ok(Some(Change::SpaceMissing));
        }
    }

    let now = laravel::now().timestamp();
    if matches!(connection.liveness(now), Liveness::Revoked | Liveness::Ended) {
        return Ok(Some(Change::ConnectionEnded));
    }

    Ok(None)
}

fn space_capability<'a>(catalog: &'a Catalog, key: &str) -> Option<&'a Capability> {
    catalog
        .find(key)
        .filter(|capability| capability.scope() == Scope::Space)
}
