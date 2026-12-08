mod support;

use std::fs;
use std::path::{Path, PathBuf};

use app::modules::notes::import_nook::extract_title_and_body;
use app::modules::notes::store::{NoteId, Within};
use app::modules::notes::{self, attachments};
use app::spaces::{self, SpaceName};
use laravel::db::{self, col, values};
use laravel::storage;
use laravel::str::Uuid;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

fn notes_app() -> Application {
    app::testing::configure()
        .with_env("MODULES", "notes")
        .with_env("ALLOWED_CLIENTS", "claude-ai,codex")
        .with_env("NOTES_ATTACHMENT_MAX_MIB", "1")
        .create()
}

async fn turn_notes_on(app: &Application) {
    app.command_args(["module:on", "notes"]).await.assert_successful();
}

struct TempExport {
    root: PathBuf,
}

impl TempExport {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("os-nook-import-test-{}", Uuid::new_v4()));
        fs::create_dir_all(root.join("files")).expect("create temp export dir");
        Self { root }
    }

    fn write_file(&self, rel: &str, bytes: &[u8]) -> (u64, String) {
        let full = self.root.join(rel);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).expect("create parent dirs");
        }
        fs::write(&full, bytes).expect("write fixture file");
        (u64::try_from(bytes.len()).expect("len"), sha256_hex(bytes))
    }

    fn write_json(&self, rel: &str, value: &Value) -> PathBuf {
        let full = self.root.join(rel);
        fs::write(&full, serde_json::to_string_pretty(value).expect("json")).expect("write json");
        full
    }

    fn path(&self) -> &Path {
        &self.root
    }
}

impl Drop for TempExport {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hasher.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn title_extraction_handles_headings_glossary_indented_code_hard_breaks_and_fences() {
    assert_eq!(
        extract_title_and_body("# Migration plan\n\nStep one.\nStep two."),
        ("Migration plan".to_owned(), "Step one.\nStep two.".to_owned())
    );

    assert_eq!(
        extract_title_and_body("# C#\n\nManaged language."),
        ("C#".to_owned(), "Managed language.".to_owned())
    );

    assert_eq!(
        extract_title_and_body("# Closed Heading ##\n\nBody text."),
        ("Closed Heading".to_owned(), "Body text.".to_owned())
    );

    assert_eq!(
        extract_title_and_body("**Cognitive friction**\n\nExtra effort needed to choose."),
        (
            "Cognitive friction".to_owned(),
            "Extra effort needed to choose.".to_owned()
        )
    );

    assert_eq!(
        extract_title_and_body("**Idempotency**: repeating an operation leaves the same state.\n\nExtra detail."),
        (
            "Idempotency".to_owned(),
            "repeating an operation leaves the same state.\n\nExtra detail.".to_owned()
        )
    );

    assert_eq!(
        extract_title_and_body("**Break**: first line  \nsecond line"),
        ("Break".to_owned(), "first line  \nsecond line".to_owned())
    );

    assert_eq!(
        extract_title_and_body("**Scale:** ratio between dimensions."),
        ("Scale".to_owned(), "ratio between dimensions.".to_owned())
    );

    let indented_code = "    # shell comment\n    echo hi";
    assert_eq!(
        extract_title_and_body(indented_code),
        ("shell comment".to_owned(), indented_code.to_owned())
    );

    let fenced_sql = "```sql\nSELECT 1;\n```";
    assert_eq!(
        extract_title_and_body(fenced_sql),
        ("SELECT 1;".to_owned(), fenced_sql.to_owned())
    );

    assert_eq!(
        extract_title_and_body("**First** and **Second** on one line.\nBody."),
        (
            "First and Second on one line.".to_owned(),
            "**First** and **Second** on one line.\nBody.".to_owned()
        )
    );

    let plain = "Acme office printer runs on the local network.\nSecond line with details.";
    assert_eq!(
        extract_title_and_body(plain),
        (
            "Acme office printer runs on the local network.".to_owned(),
            plain.to_owned()
        )
    );

    let long_words = vec!["word"; 60].join(" ");
    let (derived_title, kept_body) = extract_title_and_body(&long_words);
    assert!(derived_title.chars().count() <= 200);
    assert!(derived_title.ends_with('…'));
    assert_eq!(kept_body, long_words);

    let long_h1 = format!("# {}", vec!["heading"; 40].join(" "));
    let (h1_title, h1_body) = extract_title_and_body(&long_h1);
    assert!(h1_title.chars().count() <= 200);
    assert_eq!(h1_body, long_h1);
}

#[derive(db::FromRow)]
struct NoteRow {
    id: i64,
    space_id: i64,
    title: String,
    body: String,
    submission_key: Option<String>,
    created_by_connection_id: Option<i64>,
    edited_by_connection_id: Option<i64>,
    created_at: Timestamp,
    updated_at: Timestamp,
}

#[laravel::test(app = notes_app)]
async fn dry_run_import_idempotency_partial_recovery_and_isolation_work_end_to_end(
    app: Application,
) -> laravel::Result<()> {
    let _disk = storage::fake("local");
    let owner = support::user("owner@example.com").await?;
    let stranger = support::user("stranger@example.com").await?;

    let existing_glossary = match spaces::create(owner.id, &SpaceName::parse("Glossary").expect("space")).await? {
        spaces::Saved::Saved(space) => space,
        other => panic!("expected saved space, got {other:?}"),
    };

    let export = TempExport::new();
    let md_bytes = b"# API Annex\n\nSynthetic attachment content.";
    let (md_size, md_sha) = export.write_file("files/22222222-2222-4222-8222-222222222222/annex.md", md_bytes);
    let pdf_bytes = b"%PDF-1.7\n1 0 obj\n<<>>\nendobj\n%%EOF\n";
    let (pdf_size, pdf_sha) = export.write_file("files/22222222-2222-4222-8222-222222222222/manual.pdf", pdf_bytes);

    let manifest = json!({
        "version": 1,
        "exported_at": "2026-12-08T10:00:00Z",
        "buckets": [
            { "path": "me/glossary", "created_at": "2026-10-04T22:57:28.767Z" },
            { "path": "me/glossary/games", "created_at": "2026-10-05T10:00:00.000Z" },
            { "path": "work/acme/billing", "created_at": "2026-11-01T12:00:00.000Z" },
            { "path": "work/acme/office", "created_at": "2026-11-02T12:00:00.000Z" },
            { "path": "work/skip-me", "created_at": "2026-11-03T12:00:00.000Z" }
        ],
        "memories": [
            {
                "id": "11111111-1111-4111-8111-111111111111",
                "bucket": "me/glossary",
                "content": "**Idempotency**: repeating the action leaves the same state.",
                "tags": ["durable", "architecture"],
                "created_at": "2026-10-10T14:20:00.123Z",
                "updated_at": "2026-10-11T09:15:30.456Z",
                "files": []
            },
            {
                "id": "11111111-1111-4111-8111-111111111112",
                "bucket": "me/glossary/games",
                "content": "**Coyote time**\n\nBrief window after leaving a ledge.",
                "tags": ["durable", "ux"],
                "created_at": "2026-10-12T18:00:00.000Z",
                "updated_at": "2026-10-12T18:00:00.000Z",
                "files": []
            },
            {
                "id": "22222222-2222-4222-8222-222222222222",
                "bucket": "work/acme/billing",
                "content": "# Billing integration\n\nInvoice and credit note workflow.",
                "tags": ["durable", "billing", "invoices"],
                "created_at": "2026-11-07T22:00:00.000Z",
                "updated_at": "2026-11-13T15:24:21.359Z",
                "files": [
                    {
                        "name": "annex.md",
                        "media_type": "text/markdown",
                        "size": md_size,
                        "sha256": md_sha,
                        "attached_at": "2026-11-13T15:24:19.589Z",
                        "path": "files/22222222-2222-4222-8222-222222222222/annex.md"
                    },
                    {
                        "name": "manual.pdf",
                        "media_type": "application/pdf",
                        "size": pdf_size,
                        "sha256": pdf_sha,
                        "attached_at": "2026-11-07T22:07:40.009Z",
                        "path": "files/22222222-2222-4222-8222-222222222222/manual.pdf"
                    }
                ]
            },
            {
                "id": "33333333-3333-4333-8333-333333333333",
                "bucket": "work/acme/office",
                "content": "Acme office printer runs on the local network.\nUse the shared queue.",
                "tags": ["durable", "office"],
                "created_at": "2026-11-20T08:00:00.000Z",
                "updated_at": "2026-11-20T08:30:00.000Z",
                "files": []
            },
            {
                "id": "44444444-4444-4444-8444-444444444444",
                "bucket": "work/skip-me",
                "content": "# Skipped by bucket\n\nMust not be imported.",
                "tags": ["log"],
                "created_at": "2026-11-21T08:00:00.000Z",
                "updated_at": "2026-11-21T08:00:00.000Z",
                "files": []
            },
            {
                "id": "55555555-5555-4555-8555-555555555555",
                "bucket": "work/acme/billing",
                "content": "# Skipped by ID\n\nAlso excluded.",
                "tags": ["log"],
                "created_at": "2026-11-22T08:00:00.000Z",
                "updated_at": "2026-11-22T08:00:00.000Z",
                "files": []
            }
        ]
    });
    export.write_json("manifest.json", &manifest);

    let map_path = export.write_json(
        "mapping.json",
        &json!({
            "buckets": {
                "me/glossary": { "space": "Glossary", "tags": [] },
                "me/glossary/games": { "space": "Glossary", "tags": ["games"] },
                "work/acme/billing": { "space": "Acme", "tags": ["billing"] },
                "work/acme/office": { "space": "Acme", "tags": ["office"] }
            },
            "skip_buckets": ["work/skip-me"],
            "skip_ids": ["55555555-5555-4555-8555-555555555555"],
            "drop_tags": ["durable", "log"]
        }),
    );

    let dir_arg = export.path().to_string_lossy().into_owned();
    let map_arg = map_path.to_string_lossy().into_owned();

    app.command_args([
        "notes:import-nook",
        &dir_arg,
        "--user",
        "owner@example.com",
        "--map",
        &map_arg,
    ])
    .await
    .assert_failed()
    .assert_error_output_contains("Notes is turned off");
    app.assert_database_count("notes", 0).await;

    turn_notes_on(&app).await;

    app.command_args([
        "notes:import-nook",
        &dir_arg,
        "--user",
        " OWNER@example.com ",
        "--map",
        &map_arg,
        "--dry-run",
    ])
    .await
    .assert_successful()
    .assert_error_output_contains(
        "Dry run complete: 1 spaces to create (1 existing), 4 notes to import (0 existing, 2 skipped by map), 2 attachments to upload (0 existing).",
    );

    app.assert_database_count("spaces", 1).await;
    app.assert_database_count("notes", 0).await;
    app.assert_database_count("note_tags", 0).await;
    app.assert_database_count("note_attachments", 0).await;
    app.assert_database_count("private_storage_claims", 0).await;

    app.command_args([
        "notes:import-nook",
        &dir_arg,
        "--user",
        "owner@example.com",
        "--map",
        &map_arg,
    ])
    .await
    .assert_successful()
    .assert_error_output_contains(
        "Imported 4 notes (0 existing, 2 skipped by map) and 2 attachments (0 existing) into 2 spaces (1 created, 1 existing).",
    )
    .assert_error_output_contains("os notes:embed-stale");

    app.assert_database_count("spaces", 2).await;
    app.assert_database_count("notes", 4).await;
    app.assert_database_count("note_attachments", 2).await;
    app.assert_database_count("private_storage_claims", 2).await;

    let acme = spaces::named(owner.id, &SpaceName::parse("Acme").expect("space"))
        .await?
        .expect("Acme space created");

    let rows: Vec<NoteRow> = db::table("notes")
        .filter(col("user_id").eq(owner.id))
        .select([
            "id",
            "space_id",
            "title",
            "body",
            "submission_key",
            "created_by_connection_id",
            "edited_by_connection_id",
            "created_at",
            "updated_at",
        ])
        .order_by(col("created_at").asc())
        .get()
        .await?;
    assert_eq!(rows.len(), 4);

    assert_eq!(rows[0].space_id, existing_glossary.id);
    assert_eq!(rows[0].title, "Idempotency");
    assert_eq!(rows[0].body, "repeating the action leaves the same state.");
    assert_eq!(
        rows[0].submission_key.as_deref(),
        Some("nook:11111111-1111-4111-8111-111111111111")
    );
    assert_eq!(rows[0].created_by_connection_id, None);
    assert_eq!(rows[0].edited_by_connection_id, None);
    assert_eq!(
        rows[0].created_at.as_second(),
        "2026-10-10T14:20:00.123Z".parse::<Timestamp>()?.as_second()
    );
    assert_eq!(
        rows[0].updated_at.as_second(),
        "2026-10-11T09:15:30.456Z".parse::<Timestamp>()?.as_second()
    );

    assert_eq!(rows[1].space_id, existing_glossary.id);
    assert_eq!(rows[1].title, "Coyote time");
    assert_eq!(rows[1].body, "Brief window after leaving a ledge.");

    let billing_note = &rows[2];
    assert_eq!(billing_note.space_id, acme.id);
    assert_eq!(billing_note.title, "Billing integration");
    assert_eq!(billing_note.body, "Invoice and credit note workflow.");

    assert_eq!(rows[3].space_id, acme.id);
    assert_eq!(rows[3].title, "Acme office printer runs on the local network.");
    assert_eq!(
        rows[3].body,
        "Acme office printer runs on the local network.\nUse the shared queue."
    );

    let glossary_tags: Vec<String> = db::table("note_tags")
        .filter(col("user_id").eq(owner.id) & col("note_id").eq(rows[1].id))
        .order_by(col("tag").asc())
        .pluck("tag")
        .await?;
    assert_eq!(glossary_tags, vec!["games", "ux"]);

    let billing_tags: Vec<String> = db::table("note_tags")
        .filter(col("user_id").eq(owner.id) & col("note_id").eq(billing_note.id))
        .order_by(col("tag").asc())
        .pluck("tag")
        .await?;
    assert_eq!(billing_tags, vec!["billing", "invoices"]);

    let billing_id = NoteId::parse(billing_note.id).expect("note id");
    let attached = attachments::list(&Within::owner(&owner), billing_id).await?;
    assert_eq!(attached.len(), 2);
    assert_eq!(attached[0].filename, "annex.md");
    assert_eq!(attached[0].media_type, "text/markdown; charset=utf-8");
    assert_eq!(attached[0].sha256, md_sha);
    assert_eq!(
        attached[0].created_at.as_second(),
        "2026-11-13T15:24:19.589Z".parse::<Timestamp>()?.as_second()
    );
    assert_eq!(attached[1].filename, "manual.pdf");
    assert_eq!(attached[1].media_type, "application/pdf");
    assert_eq!(attached[1].sha256, pdf_sha);

    let download = app
        .get(format!(
            "/notes/{}/attachments/{}",
            billing_id.get(),
            attached[1].id.get()
        ))
        .acting_as(&owner)
        .await;
    download.assert_ok();
    assert_eq!(download.text().as_bytes(), pdf_bytes);

    app.get(format!(
        "/notes/{}/attachments/{}",
        billing_id.get(),
        attached[1].id.get()
    ))
    .acting_as(&stranger)
    .await
    .assert_not_found();

    let found = notes::store::search(
        &Within::owner(&owner),
        &notes::store::Filter {
            terms: notes::text::Terms::parse("invoice").expect("terms"),
            tags: notes::text::Tags::parse(&["billing"]).expect("tags"),
            limit: 10,
            after: None,
        },
    )
    .await?;
    assert_eq!(found.notes.len(), 1);
    assert_eq!(found.notes[0].id, billing_id);

    app.command_args([
        "notes:import-nook",
        &dir_arg,
        "--user",
        "owner@example.com",
        "--map",
        &map_arg,
    ])
    .await
    .assert_successful()
    .assert_error_output_contains(
        "Imported 0 notes (4 existing, 2 skipped by map) and 0 attachments (2 existing) into 2 spaces (0 created, 2 existing).",
    );
    app.assert_database_count("notes", 4).await;
    app.assert_database_count("note_attachments", 2).await;
    app.assert_database_count("private_storage_claims", 2).await;

    db::table("note_attachments")
        .filter(col("user_id").eq(owner.id) & col("id").eq(attached[0].id.get()))
        .delete()
        .await?;
    app.assert_database_count("note_attachments", 1).await;

    app.command_args([
        "notes:import-nook",
        &dir_arg,
        "--user",
        "owner@example.com",
        "--map",
        &map_arg,
    ])
    .await
    .assert_successful()
    .assert_error_output_contains(
        "Imported 0 notes (4 existing, 2 skipped by map) and 1 attachments (1 existing) into 2 spaces (0 created, 2 existing).",
    );
    app.assert_database_count("note_attachments", 2).await;

    Ok(())
}

#[laravel::test(app = notes_app)]
async fn retries_fail_closed_on_space_drift_changed_attachment_or_cap_and_dedup_sixteen_tags(
    app: Application,
) -> laravel::Result<()> {
    let _disk = storage::fake("local");
    turn_notes_on(&app).await;
    let owner = support::user("retry@example.com").await?;

    let export = TempExport::new();
    let (v1_size, v1_sha) = export.write_file("files/66666666-6666-4666-8666-666666666666/spec.txt", b"four");

    export.write_json(
        "manifest.json",
        &json!({
            "version": 1,
            "exported_at": "2026-12-08T10:00:00Z",
            "memories": [{
                "id": "66666666-6666-4666-8666-666666666666",
                "bucket": "team/shared",
                "content": "# Shared note\n\nBody.",
                "tags": ["t1", "t2", "t3", "t4", "t5", "t6", "t7", "t8", "t9", "Shared"],
                "created_at": "2026-11-01T10:00:00Z",
                "updated_at": "2026-11-01T10:00:00Z",
                "files": [{
                    "name": "spec.txt",
                    "media_type": "text/plain",
                    "size": v1_size,
                    "sha256": v1_sha,
                    "attached_at": "2026-11-01T10:00:00Z",
                    "path": "files/66666666-6666-4666-8666-666666666666/spec.txt"
                }]
            }]
        }),
    );

    let shared_map = export.write_json(
        "shared-map.json",
        &json!({
            "buckets": {
                "team/shared": {
                    "space": "Shared",
                    "tags": ["shared", "m1", "m2", "m3", "m4", "m5", "m6"]
                }
            }
        }),
    );
    let dir_arg = export.path().to_string_lossy().into_owned();

    app.command_args([
        "notes:import-nook",
        &dir_arg,
        "--user",
        "retry@example.com",
        "--map",
        &shared_map.to_string_lossy(),
    ])
    .await
    .assert_successful();
    app.assert_database_count("note_tags", 16).await;

    let private_map = export.write_json(
        "private-map.json",
        &json!({
            "buckets": { "team/shared": { "space": "Private", "tags": [] } }
        }),
    );
    app.command_args([
        "notes:import-nook",
        &dir_arg,
        "--user",
        "retry@example.com",
        "--map",
        &private_map.to_string_lossy(),
    ])
    .await
    .assert_failed()
    .assert_error_output_contains("differs from mapped Space `Private`");
    app.assert_database_count("spaces", 1).await;

    let (v2_size, v2_sha) = export.write_file("files/66666666-6666-4666-8666-666666666666/spec.txt", b"twelve bytes");
    export.write_json(
        "manifest.json",
        &json!({
            "version": 1,
            "exported_at": "2026-12-08T10:00:00Z",
            "memories": [{
                "id": "66666666-6666-4666-8666-666666666666",
                "bucket": "team/shared",
                "content": "# Shared note\n\nBody.",
                "tags": [],
                "created_at": "2026-11-01T10:00:00Z",
                "updated_at": "2026-11-01T10:00:00Z",
                "files": [{
                    "name": "spec.txt",
                    "media_type": "text/plain",
                    "size": v2_size,
                    "sha256": v2_sha,
                    "attached_at": "2026-11-01T10:00:00Z",
                    "path": "files/66666666-6666-4666-8666-666666666666/spec.txt"
                }]
            }]
        }),
    );
    app.command_args([
        "notes:import-nook",
        &dir_arg,
        "--user",
        "retry@example.com",
        "--map",
        &shared_map.to_string_lossy(),
    ])
    .await
    .assert_failed()
    .assert_error_output_contains("already imported with different content");

    let note_id: i64 = db::table("notes")
        .filter(col("user_id").eq(owner.id))
        .value("id")
        .await?
        .expect("note id");
    let now = laravel::now().timestamp();
    for idx in 1..99_u32 {
        let claim_id = Uuid::new_v4().to_string();
        db::table("private_storage_claims")
            .insert(values! {
                id: claim_id.as_str(),
                user_id: owner.id,
                expires_at: Option::<Timestamp>::None,
            })
            .await?;
        db::table("note_attachments")
            .insert(values! {
                user_id: owner.id,
                note_id: note_id,
                claim_id: claim_id.as_str(),
                filename: format!("pad-{idx}.txt"),
                media_type: "text/plain",
                size_bytes: 1_i64,
                sha256: "a".repeat(64),
                submission_hash: Option::<String>::None,
                created_by_connection_id: Option::<i64>::None,
                created_at: now,
            })
            .await?;
    }
    app.assert_database_count("note_attachments", 99).await;

    let (a_size, a_sha) = export.write_file("files/66666666-6666-4666-8666-666666666666/a.txt", b"a");
    let (b_size, b_sha) = export.write_file("files/66666666-6666-4666-8666-666666666666/b.txt", b"b");
    export.write_json(
        "manifest.json",
        &json!({
            "version": 1,
            "exported_at": "2026-12-08T10:00:00Z",
            "memories": [{
                "id": "66666666-6666-4666-8666-666666666666",
                "bucket": "team/shared",
                "content": "# Shared note\n\nBody.",
                "tags": [],
                "created_at": "2026-11-01T10:00:00Z",
                "updated_at": "2026-11-01T10:00:00Z",
                "files": [
                    {
                        "name": "a.txt",
                        "media_type": "text/plain",
                        "size": a_size,
                        "sha256": a_sha,
                        "attached_at": "2026-11-01T10:00:00Z",
                        "path": "files/66666666-6666-4666-8666-666666666666/a.txt"
                    },
                    {
                        "name": "b.txt",
                        "media_type": "text/plain",
                        "size": b_size,
                        "sha256": b_sha,
                        "attached_at": "2026-11-01T10:00:00Z",
                        "path": "files/66666666-6666-4666-8666-666666666666/b.txt"
                    }
                ]
            }]
        }),
    );

    app.command_args([
        "notes:import-nook",
        &dir_arg,
        "--user",
        "retry@example.com",
        "--map",
        &shared_map.to_string_lossy(),
    ])
    .await
    .assert_failed()
    .assert_error_output_contains("exceed 100 attachments");
    app.assert_database_count("note_attachments", 99).await;

    Ok(())
}

#[laravel::test(app = notes_app)]
async fn invalid_inputs_fail_closed_before_writing_anything(app: Application) -> laravel::Result<()> {
    let _disk = storage::fake("local");
    turn_notes_on(&app).await;
    let _owner = support::user("owner@example.com").await?;

    let export = TempExport::new();
    let (file_size, file_sha) = export.write_file("files/aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa/ok.txt", b"hello");

    let base_manifest = json!({
        "version": 1,
        "exported_at": "2026-12-08T10:00:00Z",
        "buckets": [{ "path": "me/glossary", "created_at": "2026-10-04T22:57:28.767Z" }],
        "memories": [{
            "id": "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa",
            "bucket": "me/glossary",
            "content": "# Hello\n\nBody.",
            "tags": ["valid"],
            "created_at": "2026-10-10T10:00:00Z",
            "updated_at": "2026-10-10T10:00:00Z",
            "files": [{
                "name": "ok.txt",
                "media_type": "text/plain",
                "size": file_size,
                "sha256": file_sha,
                "attached_at": "2026-10-10T10:00:00Z",
                "path": "files/aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa/ok.txt"
            }]
        }]
    });
    export.write_json("manifest.json", &base_manifest);

    let good_map = export.write_json(
        "good-map.json",
        &json!({
            "buckets": { "me/glossary": { "space": "Glossary", "tags": [] } }
        }),
    );

    let dir_arg = export.path().to_string_lossy().into_owned();
    let good_map_arg = good_map.to_string_lossy().into_owned();

    app.command_args([
        "notes:import-nook",
        &dir_arg,
        "--user",
        "nobody@example.com",
        "--map",
        &good_map_arg,
    ])
    .await
    .assert_failed()
    .assert_error_output_contains("No user has `nobody@example.com`");

    let unmapped_map = export.write_json("unmapped.json", &json!({ "buckets": {} }));
    app.command_args([
        "notes:import-nook",
        &dir_arg,
        "--user",
        "owner@example.com",
        "--map",
        &unmapped_map.to_string_lossy(),
    ])
    .await
    .assert_failed()
    .assert_error_output_contains("Bucket `me/glossary`");

    let typo_map = export.write_json(
        "typo.json",
        &json!({
            "buckets": { "me/glossary": { "space": "Glossary" } },
            "skip_bucket": ["work/other"]
        }),
    );
    app.command_args([
        "notes:import-nook",
        &dir_arg,
        "--user",
        "owner@example.com",
        "--map",
        &typo_map.to_string_lossy(),
    ])
    .await
    .assert_failed()
    .assert_error_output_contains("unknown field `skip_bucket`");

    let overlap_map = export.write_json(
        "overlap.json",
        &json!({
            "buckets": { "me/glossary": { "space": "Glossary" } },
            "skip_buckets": ["me/glossary"]
        }),
    );
    app.command_args([
        "notes:import-nook",
        &dir_arg,
        "--user",
        "owner@example.com",
        "--map",
        &overlap_map.to_string_lossy(),
    ])
    .await
    .assert_failed()
    .assert_error_output_contains("both `buckets` and `skip_buckets`");

    let bad_sha_manifest = json!({
        "version": 1,
        "exported_at": "2026-12-08T10:00:00Z",
        "memories": [{
            "id": "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa",
            "bucket": "me/glossary",
            "content": "# Hello\n\nBody.",
            "tags": [],
            "created_at": "2026-10-10T10:00:00Z",
            "updated_at": "2026-10-10T10:00:00Z",
            "files": [{
                "name": "ok.txt",
                "media_type": "text/plain",
                "size": file_size,
                "sha256": "0".repeat(64),
                "attached_at": "2026-10-10T10:00:00Z",
                "path": "files/aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa/ok.txt"
            }]
        }]
    });
    export.write_json("manifest.json", &bad_sha_manifest);
    app.command_args([
        "notes:import-nook",
        &dir_arg,
        "--user",
        "owner@example.com",
        "--map",
        &good_map_arg,
    ])
    .await
    .assert_failed()
    .assert_error_output_contains("SHA-256 mismatch");

    let traversal_manifest = json!({
        "version": 1,
        "exported_at": "2026-12-08T10:00:00Z",
        "memories": [{
            "id": "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa",
            "bucket": "me/glossary",
            "content": "# Hello\n\nBody.",
            "tags": [],
            "created_at": "2026-10-10T10:00:00Z",
            "updated_at": "2026-10-10T10:00:00Z",
            "files": [{
                "name": "ok.txt",
                "media_type": "text/plain",
                "size": file_size,
                "sha256": file_sha,
                "attached_at": "2026-10-10T10:00:00Z",
                "path": "files/../manifest.json"
            }]
        }]
    });
    export.write_json("manifest.json", &traversal_manifest);
    app.command_args([
        "notes:import-nook",
        &dir_arg,
        "--user",
        "owner@example.com",
        "--map",
        &good_map_arg,
    ])
    .await
    .assert_failed()
    .assert_error_output_contains("unsafe attachment path");

    let oversized_manifest = json!({
        "version": 1,
        "exported_at": "2026-12-08T10:00:00Z",
        "memories": [{
            "id": "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa",
            "bucket": "me/glossary",
            "content": "# Hello\n\nBody.",
            "tags": [],
            "created_at": "2026-10-10T10:00:00Z",
            "updated_at": "2026-10-10T10:00:00Z",
            "files": [{
                "name": "huge.bin",
                "media_type": "application/octet-stream",
                "size": 2_000_000,
                "sha256": file_sha,
                "attached_at": "2026-10-10T10:00:00Z",
                "path": "files/aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa/ok.txt"
            }]
        }]
    });
    export.write_json("manifest.json", &oversized_manifest);
    app.command_args([
        "notes:import-nook",
        &dir_arg,
        "--user",
        "owner@example.com",
        "--map",
        &good_map_arg,
    ])
    .await
    .assert_failed()
    .assert_error_output_contains("byte limit");

    let bad_timestamps_manifest = json!({
        "version": 1,
        "exported_at": "2026-12-08T10:00:00Z",
        "memories": [{
            "id": "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa",
            "bucket": "me/glossary",
            "content": "# Hello\n\nBody.",
            "tags": [],
            "created_at": "2026-10-12T10:00:00Z",
            "updated_at": "2026-10-10T10:00:00Z",
            "files": []
        }]
    });
    export.write_json("manifest.json", &bad_timestamps_manifest);
    app.command_args([
        "notes:import-nook",
        &dir_arg,
        "--user",
        "owner@example.com",
        "--map",
        &good_map_arg,
    ])
    .await
    .assert_failed()
    .assert_error_output_contains("updated_at earlier than created_at");

    #[cfg(unix)]
    {
        let link_path = export
            .path()
            .join("files/aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa/escape.txt");
        std::os::unix::fs::symlink(export.path().join("good-map.json"), &link_path).expect("symlink");
        let map_bytes = fs::read(export.path().join("good-map.json")).expect("read map");
        let symlink_manifest = json!({
            "version": 1,
            "exported_at": "2026-12-08T10:00:00Z",
            "memories": [{
                "id": "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa",
                "bucket": "me/glossary",
                "content": "# Hello\n\nBody.",
                "tags": [],
                "created_at": "2026-10-10T10:00:00Z",
                "updated_at": "2026-10-10T10:00:00Z",
                "files": [{
                    "name": "escape.txt",
                    "media_type": "text/plain",
                    "size": u64::try_from(map_bytes.len()).expect("len"),
                    "sha256": sha256_hex(&map_bytes),
                    "attached_at": "2026-10-10T10:00:00Z",
                    "path": "files/aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa/escape.txt"
                }]
            }]
        });
        export.write_json("manifest.json", &symlink_manifest);
        app.command_args([
            "notes:import-nook",
            &dir_arg,
            "--user",
            "owner@example.com",
            "--map",
            &good_map_arg,
        ])
        .await
        .assert_failed()
        .assert_error_output_contains("symbolic link");

        let linked_export = TempExport::new();
        let outside_files = linked_export.path().join("outside-files");
        fs::create_dir_all(outside_files.join("aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa")).expect("outside dir");
        fs::write(
            outside_files.join("aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa/ok.txt"),
            b"hello",
        )
        .expect("write outside");
        fs::remove_dir_all(linked_export.path().join("files")).expect("remove files");
        std::os::unix::fs::symlink(&outside_files, linked_export.path().join("files")).expect("symlink files");
        linked_export.write_json("manifest.json", &base_manifest);
        let linked_dir = linked_export.path().to_string_lossy().into_owned();
        app.command_args([
            "notes:import-nook",
            &linked_dir,
            "--user",
            "owner@example.com",
            "--map",
            &good_map_arg,
        ])
        .await
        .assert_failed()
        .assert_error_output_contains("real directory");
    }

    app.assert_database_count("spaces", 0).await;
    app.assert_database_count("notes", 0).await;
    app.assert_database_count("note_attachments", 0).await;
    app.assert_database_count("private_storage_claims", 0).await;

    Ok(())
}

#[cfg(unix)]
#[test]
fn exporter_stages_atomically_enforces_private_modes_and_handles_account_discovery() {
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;

    let work = TempExport::new();
    let fake_wrangler = work.path().join("fake-wrangler");
    let script_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/nook-export.mjs");

    let one_bytes = b"verified thirty-one byte sample";
    let two_bytes = b"second bucket file";
    let one_sha = sha256_hex(one_bytes);
    let two_sha = sha256_hex(two_bytes);

    let wrapper = format!(
        r#"#!/usr/bin/env node
import fs from 'node:fs';
const args = process.argv.slice(2);
const mode = process.env.FAKE_MODE || 'ok';
const account = process.env.CLOUDFLARE_ACCOUNT_ID || '';
if (args[0] === 'whoami') {{
    if (mode === 'ambiguous' || mode === 'first_fails') {{
        console.log('Account A aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\nAccount B bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb');
    }} else {{
        console.log('Account A aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa');
    }}
    process.exit(0);
}}
if (args[0] === 'd1' && args[1] === 'list') {{
    if (mode === 'ambiguous') {{
        console.log(JSON.stringify([{{ name: 'nook' }}]));
        process.exit(0);
    }}
    if (mode === 'first_fails') {{
        if (account === 'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa') {{
            console.error('forbidden');
            process.exit(1);
        }}
        console.log(JSON.stringify([{{ name: 'nook' }}]));
        process.exit(0);
    }}
    console.log(JSON.stringify([{{ name: 'nook' }}]));
    process.exit(0);
}}
if (args[0] === 'd1' && args[1] === 'execute') {{
    const sql = args[args.length - 1];
    if (sql.includes('FROM buckets')) {{
        console.log(JSON.stringify([{{ results: [
            {{ path: 'work/a', created_at: '2026-10-01T00:00:00Z' }},
            {{ path: 'work/b', created_at: '2026-10-01T00:00:00Z' }}
        ] }}]));
        process.exit(0);
    }}
    if (sql.includes('FROM memories')) {{
        const idA = mode === 'bad_id' ? 'bad id with spaces' : '11111111-1111-4111-8111-111111111111';
        console.log(JSON.stringify([{{ results: [
            {{ id: idA, bucket: 'work/a', created_at: '2026-10-01T00:00:00Z', updated_at: '2026-10-01T00:00:00Z', content: '# Note A\n\nBody A', tags: '["a"]' }},
            {{ id: '22222222-2222-4222-8222-222222222222', bucket: 'work/b', created_at: '2026-10-02T00:00:00Z', updated_at: '2026-10-02T00:00:00Z', content: '# Note B\n\nBody B', tags: '["b"]' }}
        ] }}]));
        process.exit(0);
    }}
    if (sql.includes('FROM memory_files')) {{
        console.log(JSON.stringify([{{ results: [
            {{ memory_id: '11111111-1111-4111-8111-111111111111', name: 'one.txt', object_key: 'k1', media_type: 'text/plain', size: {}, sha256: '{}', attached_at: '2026-10-01T00:00:00Z' }},
            {{ memory_id: '22222222-2222-4222-8222-222222222222', name: 'two.txt', object_key: 'k2', media_type: 'text/plain', size: {}, sha256: '{}', attached_at: '2026-10-02T00:00:00Z' }}
        ] }}]));
        process.exit(0);
    }}
}}
if (args[0] === 'r2' && args[1] === 'object' && args[2] === 'get') {{
    const key = args[3];
    const fileIdx = args.indexOf('--file');
    const outPath = args[fileIdx + 1];
    if (mode === 'truncate') {{
        fs.writeFileSync(outPath, 'short!!');
        process.exit(0);
    }}
    if (key.endsWith('/k1')) {{
        fs.writeFileSync(outPath, 'verified thirty-one byte sample');
    }} else {{
        fs.writeFileSync(outPath, 'second bucket file');
    }}
    process.exit(0);
}}
process.exit(1);
"#,
        one_bytes.len(),
        one_sha,
        two_bytes.len(),
        two_sha
    );

    fs::write(&fake_wrangler, wrapper).expect("write fake wrangler");
    fs::set_permissions(&fake_wrangler, fs::Permissions::from_mode(0o700)).expect("chmod");

    let out_dir = work.path().join("bundle");
    let run_export = |mode: &str, extra: &[&str]| {
        let mut cmd = Command::new("node");
        cmd.arg(&script_path)
            .arg("--out")
            .arg(&out_dir)
            .arg("--wrangler")
            .arg(&fake_wrangler)
            .env("FAKE_MODE", mode);
        for arg in extra {
            cmd.arg(arg);
        }
        cmd.output().expect("run exporter")
    };

    let ok = run_export("first_fails", &[]);
    assert!(ok.status.success(), "{}", String::from_utf8_lossy(&ok.stderr));
    assert_eq!(
        fs::metadata(&out_dir).expect("stat").permissions().mode() & 0o777,
        0o700
    );
    assert_eq!(
        fs::metadata(out_dir.join("manifest.json"))
            .expect("stat")
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    let one_path = out_dir.join("files/11111111-1111-4111-8111-111111111111/one.txt");
    let two_path = out_dir.join("files/22222222-2222-4222-8222-222222222222/two.txt");
    assert_eq!(fs::read(&one_path).expect("one"), one_bytes);
    assert_eq!(fs::read(&two_path).expect("two"), two_bytes);
    assert_eq!(
        fs::metadata(&one_path).expect("stat").permissions().mode() & 0o777,
        0o600
    );

    let skipped_files = run_export("ok", &["--skip-files"]);
    assert!(
        skipped_files.status.success(),
        "{}",
        String::from_utf8_lossy(&skipped_files.stderr)
    );
    assert_eq!(fs::read(&one_path).expect("skip-files preserves one"), one_bytes);
    assert_eq!(fs::read(&two_path).expect("skip-files preserves two"), two_bytes);

    let unrelated_dir = work.path().join("unrelated");
    fs::create_dir_all(unrelated_dir.join("files")).expect("unrelated dir");
    fs::write(unrelated_dir.join("files/keep.txt"), b"keep").expect("unrelated file");
    let refused_unrelated = Command::new("node")
        .arg(&script_path)
        .arg("--out")
        .arg(&unrelated_dir)
        .arg("--wrangler")
        .arg(&fake_wrangler)
        .output()
        .expect("run exporter on unrelated dir");
    assert!(!refused_unrelated.status.success());
    assert!(
        String::from_utf8_lossy(&refused_unrelated.stderr).contains("no manifest.json"),
        "{}",
        String::from_utf8_lossy(&refused_unrelated.stderr)
    );
    assert_eq!(
        fs::read(unrelated_dir.join("files/keep.txt")).expect("unrelated preserved"),
        b"keep"
    );

    let truncated = run_export("truncate", &[]);
    assert!(!truncated.status.success());
    assert_eq!(fs::read(&one_path).expect("previous preserved"), one_bytes);

    let narrowed = run_export("ok", &["--bucket", "work/a", "--overwrite-mapping"]);
    assert!(
        narrowed.status.success(),
        "{}",
        String::from_utf8_lossy(&narrowed.stderr)
    );
    assert!(one_path.exists());
    assert!(!two_path.exists());

    let ambiguous = run_export("ambiguous", &[]);
    assert!(!ambiguous.status.success());
    assert!(String::from_utf8_lossy(&ambiguous.stderr).contains("Multiple Cloudflare accounts"));

    let bad_id = run_export("bad_id", &[]);
    assert!(!bad_id.status.success());
    assert!(String::from_utf8_lossy(&bad_id.stderr).contains("Unsafe memory ID"));
}
