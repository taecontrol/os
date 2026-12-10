use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::agents;
use crate::clients::Client;
use crate::events::{self, ConnectionsUpdated};
use crate::gate;
use crate::grants;
use crate::inbox::EntryConnection;
use crate::models::{AgentToken, Connection, Liveness};

const TOKEN_PREFIX: &str = "os_at_";
const TOKEN_LENGTH: usize = 43;

#[derive(Clone, Debug)]
pub struct AuthenticatedConnection {
    connection_id: i64,
    user_id: i64,
    client: Client,
}

pub enum Refusal {
    Missing,
    Invalid,
    Unavailable(laravel::Error),
}

pub struct Approval {
    pub client: Client,
    pub name: String,
    pub lifetime_days: i16,
}

pub struct Issued {
    pub connection_id: i64,
    pub token: String,
    pub expires_at: Timestamp,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionRow {
    id: i64,
    name: String,
    client: &'static str,
    client_key: &'static str,
    connected_at: Timestamp,
    ends_at: Timestamp,
    revoked_at: Option<Timestamp>,
    liveness: Liveness,
    notifications_allowed: bool,
    agent_creation_allowed: bool,
}

impl ConnectionRow {
    pub const fn id(&self) -> i64 {
        self.id
    }

    pub const fn liveness(&self) -> Liveness {
        self.liveness
    }

    pub fn name(&self) -> &str {
        &self.name
    }
}

impl From<&ConnectionRow> for EntryConnection {
    fn from(row: &ConnectionRow) -> Self {
        Self {
            id: row.id,
            name: row.name.clone(),
            client: row.client,
            client_key: row.client_key,
            liveness: row.liveness,
            notifications_allowed: row.notifications_allowed,
        }
    }
}

impl AuthenticatedConnection {
    pub const fn connection_id(&self) -> i64 {
        self.connection_id
    }

    pub const fn user_id(&self) -> i64 {
        self.user_id
    }

    pub const fn client(&self) -> Client {
        self.client
    }
}

pub async fn authenticate(bearer: Option<&str>) -> Result<AuthenticatedConnection, Refusal> {
    let token = bearer.ok_or(Refusal::Missing)?;
    let now = laravel::now().timestamp();

    let connection = Connection::query()
        .use_write_connection()
        .join(
            "agent_tokens",
            AgentToken::connection_id.eq(Connection::id) & AgentToken::user_id.eq(Connection::user_id),
        )
        .filter(AgentToken::hash.eq(fingerprint(token)))
        .first()
        .await
        .map_err(Refusal::Unavailable)?
        .ok_or(Refusal::Invalid)?;

    admit(connection, now).await
}

pub async fn resume(user_id: i64, connection_id: i64) -> Result<AuthenticatedConnection, Refusal> {
    let now = laravel::now().timestamp();

    let connection = Connection::query()
        .use_write_connection()
        .filter(Connection::id.eq(connection_id) & Connection::user_id.eq(user_id))
        .first()
        .await
        .map_err(Refusal::Unavailable)?
        .ok_or(Refusal::Invalid)?;

    admit(connection, now).await
}

async fn admit(connection: Connection, now: Timestamp) -> Result<AuthenticatedConnection, Refusal> {
    let liveness = connection.liveness(now);
    if liveness != Liveness::Active {
        if gate::refuse_connection(connection.user_id, connection.id, liveness)
            .await
            .is_err()
        {
            tracing::error!(
                connection_id = connection.id,
                "OS could not record an inactive connection refusal"
            );
        }
        return Err(Refusal::Invalid);
    }

    Ok(AuthenticatedConnection {
        connection_id: connection.id,
        user_id: connection.user_id,
        client: connection.client,
    })
}

pub async fn connect(owner_id: i64, approval: Approval) -> laravel::Result<Issued> {
    let expires_at = laravel::now()
        .plus(i64::from(approval.lifetime_days).days())
        .timestamp();
    let token = format!("{TOKEN_PREFIX}{}", laravel::str::random(TOKEN_LENGTH));

    let connection = create!(Connection {
        user_id: owner_id,
        client: approval.client,
        name: approval.name,
        expires_at: expires_at,
    })
    .await?;
    create!(AgentToken {
        user_id: owner_id,
        connection_id: connection.id,
        hash: fingerprint(&token),
    })
    .await?;

    Ok(Issued {
        connection_id: connection.id,
        token,
        expires_at,
    })
}

pub async fn discard(issued: Issued) -> laravel::Result<()> {
    Connection::query()
        .filter(Connection::id.eq(issued.connection_id))
        .delete()
        .await?;

    Ok(())
}

pub async fn revoke(owner_id: i64, connection_id: i64) -> laravel::Result<bool> {
    let now = laravel::now().timestamp();
    let owned = Connection::query().filter(Connection::id.eq(connection_id) & Connection::user_id.eq(owner_id));

    let revoked = update!(owned.clone().filter(Connection::revoked_at.is_null() & Connection::expires_at.gt(now)) {
        revoked_at: now,
    })
    .await?;
    if revoked > 0 {
        events::publish(ConnectionsUpdated { user_id: owner_id }).await;
    }

    owned.use_write_connection().exists().await
}

pub async fn exists(owner_id: i64, connection_id: i64) -> laravel::Result<bool> {
    Connection::query()
        .use_write_connection()
        .filter(Connection::id.eq(connection_id) & Connection::user_id.eq(owner_id))
        .exists()
        .await
}

pub async fn active_names(owner_id: i64, now: Timestamp) -> laravel::Result<Vec<String>> {
    let connections = Connection::query()
        .use_write_connection()
        .filter(Connection::user_id.eq(owner_id))
        .order_by(Connection::created_at.desc())
        .order_by(Connection::id.desc())
        .get()
        .await?;

    Ok(connections
        .into_iter()
        .filter(|connection| connection.liveness(now) == Liveness::Active)
        .map(|connection| connection.name)
        .collect())
}

pub async fn connections(owner_id: i64, now: Timestamp) -> laravel::Result<Vec<ConnectionRow>> {
    let (connections, allowed, creators) = tokio::try_join!(
        Connection::query()
            .use_write_connection()
            .filter(Connection::user_id.eq(owner_id))
            .order_by(Connection::created_at.desc())
            .order_by(Connection::id.desc())
            .get(),
        grants::notifications_allowed_by_connection(owner_id),
        grants::allowed_by_connection(owner_id, agents::CREATE)
    )?;

    Ok(connections
        .into_iter()
        .map(|connection| {
            let notifications_allowed = allowed.get(&connection.id).copied().unwrap_or(false);
            let agent_creation_allowed = creators.get(&connection.id).copied().unwrap_or(false);
            ConnectionRow {
                id: connection.id,
                client: connection.client.name(),
                client_key: connection.client.key(),
                connected_at: connection.created_at,
                ends_at: connection.expires_at,
                revoked_at: connection.revoked_at,
                liveness: connection.liveness(now),
                name: connection.name,
                notifications_allowed,
                agent_creation_allowed,
            }
        })
        .collect())
}

pub async fn connection(owner_id: i64, connection_id: i64, now: Timestamp) -> laravel::Result<Option<ConnectionRow>> {
    let (connection, allowed, creators) = tokio::try_join!(
        Connection::query()
            .use_write_connection()
            .filter(Connection::id.eq(connection_id) & Connection::user_id.eq(owner_id))
            .first(),
        grants::notifications_allowed_by_connection(owner_id),
        grants::allowed_by_connection(owner_id, agents::CREATE)
    )?;
    let Some(connection) = connection else {
        return Ok(None);
    };
    let notifications_allowed = allowed.get(&connection.id).copied().unwrap_or(false);
    let agent_creation_allowed = creators.get(&connection.id).copied().unwrap_or(false);

    Ok(Some(ConnectionRow {
        id: connection.id,
        client: connection.client.name(),
        client_key: connection.client.key(),
        connected_at: connection.created_at,
        ends_at: connection.expires_at,
        revoked_at: connection.revoked_at,
        liveness: connection.liveness(now),
        name: connection.name,
        notifications_allowed,
        agent_creation_allowed,
    }))
}

pub fn fingerprint(secret: &str) -> String {
    Sha256::digest(secret)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
