pub mod actions;
pub mod cycles;
pub mod pages;
pub mod store;
pub mod text;
pub mod tools;
pub mod waiting;

use crate::capabilities::{Capability, CapabilityKey, Naming};
use crate::config::tasks::Tasks;
use crate::models::GrantMode;
use crate::modules::{Module, ModuleKey};
use tools::{CommentOnTask, CreateTask, GetTask, ListTasks, SearchTaskHistory, UpdateTask};

pub const KEY: ModuleKey = ModuleKey::new("tasks");
pub const READ: CapabilityKey = CapabilityKey::new("tasks.read");
pub const WRITE: CapabilityKey = CapabilityKey::new("tasks.write");

laravel::db::migrations!(fn migrations = "src/modules/tasks/migrations");

pub fn module() -> Module {
    Module::new(KEY.as_str(), "Tasks")
        .check(|config| config.section::<Tasks>().validate())
        .capability(
            Capability::in_spaces(READ.as_str(), "Read your tasks", &[GrantMode::Allow])
                .tool::<ListTasks>(Naming::Optional)
                .tool::<GetTask>(Naming::Optional)
                .tool::<SearchTaskHistory>(Naming::Optional),
        )
        .capability(
            Capability::in_spaces(WRITE.as_str(), "Write your tasks", &[GrantMode::Allow])
                .tool::<CreateTask>(Naming::Required)
                .tool::<UpdateTask>(Naming::Required)
                .tool::<CommentOnTask>(Naming::Required),
        )
        .mount(|mount| {
            mount.migrations(migrations());
            mount.user_read_routes(pages::routes);
            mount.user_write_routes(actions::routes);
        })
}
