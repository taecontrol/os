pub mod attachments;
pub mod import_nook;
pub mod pages;
pub mod recall;
pub mod store;
pub mod text;
pub mod tools;
pub mod transfers;

use crate::capabilities::{Capability, CapabilityKey, Naming};
use crate::config::notes::Notes;
use crate::models::GrantMode;
use crate::modules::{Module, ModuleKey};
use tools::{
    AttachToNote, CreateNote, DeleteNote, DownloadNoteAttachment, GetNote, ListNoteTags, ReadNoteAttachment,
    RemoveNoteAttachment, SearchNotes, UpdateNote, UploadToNote,
};

pub const KEY: ModuleKey = ModuleKey::new("notes");
pub const READ: CapabilityKey = CapabilityKey::new("notes.read");
pub const WRITE: CapabilityKey = CapabilityKey::new("notes.write");

pub fn module() -> Module {
    Module::new(KEY.as_str(), "Notes")
        .check(|config| config.section::<Notes>().validate().map(|_| ()))
        .capability(
            Capability::in_spaces(READ.as_str(), "Read your notes", &[GrantMode::Allow])
                .tool::<SearchNotes>(Naming::Optional)
                .tool::<GetNote>(Naming::Optional)
                .tool::<ListNoteTags>(Naming::Optional)
                .tool::<ReadNoteAttachment>(Naming::Optional)
                .tool::<DownloadNoteAttachment>(Naming::Optional),
        )
        .capability(
            Capability::in_spaces(WRITE.as_str(), "Write your notes", &[GrantMode::Allow])
                .tool::<CreateNote>(Naming::Required)
                .tool::<UpdateNote>(Naming::Required)
                .tool::<DeleteNote>(Naming::Required)
                .tool::<AttachToNote>(Naming::Required)
                .tool::<UploadToNote>(Naming::Required)
                .tool::<RemoveNoteAttachment>(Naming::Required),
        )
        .mount(|mount| {
            let uploads = mount.config().section::<Notes>().upload_route_limit();
            mount.migrations(laravel::db::migrations!("src/modules/notes/migrations"));
            mount.user_read_routes(pages::routes);
            mount.user_write_routes(pages::write_routes(uploads));
            mount.agent_transfer_routes(transfers::routes(uploads));
            mount.schedule().job(recall::EmbedStaleNotes).daily();
            mount.commands().add::<recall::EmbedStale>();
            mount.commands().add::<import_nook::ImportNook>();
        })
}
