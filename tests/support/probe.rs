use app::capabilities::{Capability, CapabilityKey, Naming};
use app::gate::{Admission, Attempt, Claims, EntryId, Failure, Finished};
use app::mcp::{self, ToolCall};
use app::models::{GrantMode, User};
use app::modules::{self, Module, ModuleKey};
use app::spaces;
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
pub const READ: CapabilityKey = CapabilityKey::new("probe.read");
pub const TOOL: &str = "write_probe_note";
pub const READ_TOOL: &str = "list_probe_notes";
pub const READ_LIMIT_MAX: u64 = 50;

pub fn module() -> Module {
    Module::new(KEY.as_str(), "Probe")
        .capability(
            Capability::tool::<ReadNotes>(READ.as_str(), "Read notes", &[GrantMode::Allow]).in_space(Naming::Optional),
        )
        .capability(
            Capability::tool::<WriteNote>(WRITE.as_str(), "Write notes", &[GrantMode::Allow])
                .in_space(Naming::Required),
        )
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
    pub space_id: i64,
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
        let Some(space) = admission.space() else {
            return Finished::Failed(Failure::Internal);
        };

        match create!(ProbeNote {
            user_id: admission.user_id,
            space_id: space.id.get(),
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

pub struct ReadNotes {
    limit: Option<u64>,
}

impl Attempt for ReadNotes {
    type Output = (u64, Vec<ProbeNote>);

    fn is_valid(&self) -> bool {
        self.limit.is_some()
    }

    async fn record(&self, _entry: EntryId, _user_id: i64) -> laravel::Result<()> {
        Ok(())
    }

    async fn perform(self, admission: Admission) -> Finished<Self::Output> {
        let Some(limit) = self.limit else {
            return Finished::Failed(Failure::InvalidInput);
        };
        let within = ProbeNote::query()
            .use_write_connection()
            .filter(ProbeNote::user_id.eq(admission.user_id) & ProbeNote::space_id.is_in(admission.space_ids()));

        let total = within.count().await;
        let notes = within.order_by(ProbeNote::id.desc()).limit(limit).get().await;
        match (total, notes) {
            (Ok(total), Ok(notes)) => Finished::Succeeded((total, notes)),
            _ => Finished::Failed(Failure::Internal),
        }
    }
}

impl ToolCall for ReadNotes {
    const NAME: &'static str = READ_TOOL;
    const ACTION: &'static str = "read probe notes";
    const NOTHING_DONE: &'static str = "Nothing was read.";

    fn describe() -> Tool {
        let input_schema = mcp::json_object(json!({
            "type": "object",
            "properties": {
                "limit": { "type": "integer", "minimum": 1, "maximum": READ_LIMIT_MAX }
            }
        }));
        Tool::new(Self::NAME, "List the user's newest probe notes.", input_schema)
    }

    fn parse(arguments: JsonObject) -> (Claims, Self) {
        let limit = match arguments.get("limit") {
            None => Some(20),
            Some(value) => value.as_u64().filter(|limit| (1..=READ_LIMIT_MAX).contains(limit)),
        };
        (Claims::default(), Self { limit })
    }

    fn invalid(&self) -> String {
        format!("OS didn't read probe notes: limit must be between 1 and {READ_LIMIT_MAX}. Nothing was read.")
    }

    fn finished(finished: Finished<Self::Output>) -> CallToolResult {
        match finished {
            Finished::Succeeded((total, notes)) => {
                let notes: Vec<Value> = notes
                    .iter()
                    .map(|note| json!({ "id": note.id, "space": note.space_id, "body": note.body }))
                    .collect();
                mcp::reply_ok(
                    "Read the notes.",
                    json!({ "outcome": "read", "total": total, "notes": notes }),
                )
            }
            Finished::Failed(failure) => mcp::reply_error(
                "OS couldn't read the notes.",
                json!({ "outcome": "not_read", "reason": failure.reason() }),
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
    #[validate(required)]
    space: i64,
}

pub async fn store_note(
    Authenticated(user): Authenticated<User>,
    Valid(input): Valid<NewNote>,
) -> laravel::Result<Json<Value>> {
    let Some(space) = spaces::find(user.id, input.space).await? else {
        laravel::abort!(404);
    };
    let note = create!(ProbeNote {
        user_id: user.id,
        space_id: space.id,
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
