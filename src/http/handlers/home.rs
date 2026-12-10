use laravel::auth::Authenticated;
use laravel::container::Inject;
use laravel::inertia::{self, Page, props};

use crate::agents;
use crate::clients::Client;
use crate::connections;
use crate::events::Changes;
use crate::inbox;
use crate::models::User;
use crate::modules::{self, notes, tasks};
use crate::oauth;
use crate::push::PushKey;
use crate::spaces;

#[laravel::auth::page(home)]
pub async fn show(Authenticated(user): Authenticated<User>, push_key: Inject<PushKey>) -> laravel::Result<Page> {
    let now = laravel::now().timestamp();
    let (connections, on) = tokio::try_join!(connections::connections(user.id, now), modules::on_keys())?;
    let (recent_entries, spaces, agents, notes, tasks) = tokio::try_join!(
        inbox::recent_for_home(user.id, now, &connections),
        spaces::summary(user.id, &connections, &on),
        agents::count(user.id),
        notes::pages::home(&user, &on),
        tasks::pages::home(&user, &on)
    )?;
    let changes = Changes::of(user.id);

    Ok(inertia::render(
        "Home",
        props! {
            account => user.id,
            name => &user.name,
            email => &user.email,
            recentEntries => inertia::live(recent_entries, changes.inbox()?).live(changes.agents()?),
            connections => inertia::live(connections, changes.connections()?),
            spaces => inertia::live(spaces, changes.spaces()?),
            agents => inertia::live(agents, changes.agents()?),
            checkedAt => inertia::live(now, changes.inbox()?)
                .live(changes.connections()?)
                .live(changes.spaces()?)
                .live(changes.notes()?),
            mcpUrl => oauth::resource(),
            clients => Client::catalog(),
            pushKey => push_key.public(),
            notes => inertia::live(notes, changes.notes()?),
            tasks => inertia::live(tasks, changes.tasks()?),
        },
    )
    .with_header("cache-control", "private, no-store"))
}
