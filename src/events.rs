use std::time::Duration;

use laravel::broadcast::{self, Broadcast};
use laravel::event::Event;
use laravel::inertia::{self, LiveListener};

const PUBLISH_BUDGET: Duration = Duration::from_secs(1);

#[derive(Event)]
#[event(broadcast(private = "users.{user_id}"))]
pub struct InboxUpdated {
    #[event(skip)]
    pub user_id: i64,
}

#[derive(Event)]
#[event(broadcast(private = "users.{user_id}"))]
pub struct ConnectionsUpdated {
    #[event(skip)]
    pub user_id: i64,
}

#[derive(Event)]
#[event(broadcast(private = "users.{user_id}"))]
pub struct SpacesUpdated {
    #[event(skip)]
    pub user_id: i64,
}

#[derive(Event)]
#[event(broadcast(private = "users.{user_id}"))]
pub struct AgentsUpdated {
    #[event(skip)]
    pub user_id: i64,
}

#[derive(Event)]
#[event(broadcast(private = "users.{user_id}"))]
pub struct NotesUpdated {
    #[event(skip)]
    pub user_id: i64,
}

#[derive(Event)]
#[event(broadcast(private = "users.{user_id}"))]
pub struct TasksUpdated {
    #[event(skip)]
    pub user_id: i64,
}

pub async fn publish<E: Broadcast + Send + Sync + 'static>(event: E) {
    let name = std::any::type_name::<E>();
    match tokio::time::timeout(PUBLISH_BUDGET, broadcast::event(event).to_others()).await {
        Ok(Ok(())) => {}
        Ok(Err(error)) => tracing::warn!(%error, event = name, "OS could not broadcast a change to open pages"),
        Err(_) => tracing::warn!(event = name, "Broadcasting a change to open pages timed out"),
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Changes {
    user_id: i64,
}

impl Changes {
    pub const fn of(user_id: i64) -> Self {
        Self { user_id }
    }

    pub fn inbox(self) -> laravel::Result<Vec<LiveListener>> {
        inertia::on(&InboxUpdated { user_id: self.user_id })
    }

    pub fn connections(self) -> laravel::Result<Vec<LiveListener>> {
        inertia::on(&ConnectionsUpdated { user_id: self.user_id })
    }

    pub fn spaces(self) -> laravel::Result<Vec<LiveListener>> {
        inertia::on(&SpacesUpdated { user_id: self.user_id })
    }

    pub fn agents(self) -> laravel::Result<Vec<LiveListener>> {
        inertia::on(&AgentsUpdated { user_id: self.user_id })
    }

    pub fn notes(self) -> laravel::Result<Vec<LiveListener>> {
        inertia::on(&NotesUpdated { user_id: self.user_id })
    }

    pub fn tasks(self) -> laravel::Result<Vec<LiveListener>> {
        inertia::on(&TasksUpdated { user_id: self.user_id })
    }
}
