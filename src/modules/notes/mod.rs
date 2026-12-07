pub mod pages;
pub mod recall;
pub mod store;
pub mod text;
pub mod tools;

use crate::capabilities::{Capability, CapabilityKey, Naming};
use crate::models::GrantMode;
use crate::modules::{Module, ModuleKey};
use tools::{CreateNote, DeleteNote, GetNote, ListNoteTags, SearchNotes, UpdateNote};

pub const KEY: ModuleKey = ModuleKey::new("notes");
pub const READ: CapabilityKey = CapabilityKey::new("notes.read");
pub const WRITE: CapabilityKey = CapabilityKey::new("notes.write");

pub fn module() -> Module {
    Module::new(KEY.as_str(), "Notes")
        .capability(
            Capability::in_spaces(READ.as_str(), "Read your notes", &[GrantMode::Allow])
                .tool::<SearchNotes>(Naming::Optional)
                .tool::<GetNote>(Naming::Optional)
                .tool::<ListNoteTags>(Naming::Optional),
        )
        .capability(
            Capability::in_spaces(WRITE.as_str(), "Write your notes", &[GrantMode::Allow])
                .tool::<CreateNote>(Naming::Required)
                .tool::<UpdateNote>(Naming::Required)
                .tool::<DeleteNote>(Naming::Required),
        )
        .mount(|mount| {
            mount.migrations(laravel::db::migrations!("src/modules/notes/migrations"));
            mount.user_read_routes(pages::routes);
            mount.user_write_routes(pages::write_routes);
            mount.schedule().job(recall::EmbedStaleNotes).daily();
            mount.commands().add::<recall::EmbedStale>();
        })
}
