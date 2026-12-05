use app::capabilities::{Capability, CapabilityKey};
use app::gate::{Admission, Attempt, Claims, EntryId, Failure, Finished};
use app::mcp::{self, ToolCall};
use app::models::{GrantMode, User};
use app::modules::{self, Module, ModuleKey};
use laravel::auth::Authenticated;
use laravel::console::{Console, clap};
use laravel::model::{create, model, update};
use laravel::prelude::*;
use laravel::queue::{IntoMiddleware, Queueable, job};
use laravel::time::Timestamp;
use rmcp::model::{CallToolResult, JsonObject, Tool};
use serde_json::{Value, json};

pub const KEY: ModuleKey = ModuleKey::new("probe");
pub const WRITE: CapabilityKey = CapabilityKey::new("probe.write");
pub const TOOL: &str = "write_probe_note";

pub fn module() -> Module {
    Module::new(KEY.as_str(), "Probe")
        .capability(Capability::tool::<WriteNote>(
            WRITE.as_str(),
            "Write probe notes",
            &[GrantMode::Allow],
        ))
        .mount(|mount| {
            mount.migrations(laravel::db::migrations!("tests/support/migrations"));
            mount.user_read_routes(read_routes);
            mount.user_write_routes(write_routes);
            mount.schedule().job(SweepNotes).every_minute();
            mount.commands().add::<CountNotes>();
        })
}

#[model]
pub struct ProbeNote {
    pub id: i64,
    pub user_id: i64,
    pub body: String,
    #[default]
    pub swept: bool,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

pub struct WriteNote {
    body: Option<String>,
}

impl Attempt for WriteNote {
    type Output = i64;

    fn is_valid(&self) -> bool {
        self.body.is_some()
    }

    async fn record(&self, _entry: EntryId, _user_id: i64) -> laravel::Result<()> {
        Ok(())
    }

    async fn perform(self, admission: Admission) -> Finished<Self::Output> {
        let Some(body) = self.body else {
            return Finished::Failed(Failure::InvalidInput);
        };

        match create!(ProbeNote {
            user_id: admission.user_id,
            body: body,
        })
        .await
        {
            Ok(note) => Finished::Succeeded(note.id),
            Err(_) => Finished::Failed(Failure::Internal),
        }
    }
}

impl ToolCall for WriteNote {
    const NAME: &'static str = TOOL;
    const ACTION: &'static str = "write probe notes";
    const NOTHING_DONE: &'static str = "Nothing was written.";

    fn describe() -> Tool {
        let input_schema = mcp::json_object(json!({
            "type": "object",
            "required": ["body"],
            "properties": {
                "body": { "type": "string", "minLength": 1, "maxLength": 200 }
            }
        }));
        Tool::new(Self::NAME, "Write a probe note for the user.", input_schema)
    }

    fn parse(arguments: JsonObject) -> (Claims, Self) {
        let body = arguments
            .get("body")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|body| !body.is_empty() && body.chars().count() <= 200)
            .map(str::to_owned);
        (Claims::default(), Self { body })
    }

    fn invalid(&self) -> String {
        "OS didn't write this probe note: provide a non-blank body of at most 200 characters. Nothing was written."
            .to_owned()
    }

    fn finished(finished: Finished<Self::Output>) -> CallToolResult {
        match finished {
            Finished::Succeeded(note) => {
                mcp::reply_ok("Wrote the note.", json!({ "outcome": "written", "note": note }))
            }
            Finished::Failed(failure) => mcp::reply_error(
                "OS couldn't write the note.",
                json!({ "outcome": "not_written", "reason": failure.reason() }),
            ),
        }
    }
}

fn read_routes(route: &mut Router) {
    route.get("/probe/notes", list_notes);
    route.delete("/probe/notes", misplaced_write);
}

fn write_routes(route: &mut Router) {
    route.post("/probe/notes", store_note);
}

pub async fn list_notes(Authenticated(user): Authenticated<User>) -> laravel::Result<Json<Value>> {
    let notes = ProbeNote::query()
        .filter(ProbeNote::user_id.eq(user.id))
        .order_by(ProbeNote::id.asc())
        .get()
        .await?;

    Ok(Json(json!({ "on": modules::is_on(KEY).await, "notes": notes })))
}

pub async fn misplaced_write(Authenticated(user): Authenticated<User>) -> laravel::Result<Json<Value>> {
    let deleted = ProbeNote::query()
        .filter(ProbeNote::user_id.eq(user.id))
        .delete()
        .await?;

    Ok(Json(json!({ "deleted": deleted })))
}

#[laravel::input]
#[validate(authenticated)]
pub struct NewNote {
    #[validate(required)]
    body: String,
}

pub async fn store_note(
    Authenticated(user): Authenticated<User>,
    Valid(input): Valid<NewNote>,
) -> laravel::Result<Json<Value>> {
    let note = create!(ProbeNote {
        user_id: user.id,
        body: input.body,
    })
    .await?;

    Ok(Json(json!({ "note": note.id })))
}

#[derive(Queueable)]
pub struct SweepNotes;

#[job]
impl SweepNotes {
    fn middleware(&self) -> impl IntoMiddleware {
        modules::while_on(KEY)
    }

    async fn handle(self) -> laravel::Result<()> {
        update!(ProbeNote::query() { swept: true }).await?;

        Ok(())
    }
}

#[derive(clap::Parser)]
#[command(name = "probe:count", about = "Count every probe note")]
pub struct CountNotes;

#[laravel::console::command]
impl CountNotes {
    async fn handle(self, console: &mut Console) -> laravel::Result<()> {
        let count = ProbeNote::query().count().await?;
        console.line(format!("{count} probe notes"));

        Ok(())
    }
}
