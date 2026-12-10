mod support;

use std::sync::Arc;

use app::ai::EmbeddingsGateway;
use app::ai::testing::FakeEmbeddings;
use app::capabilities::CapabilityKey;
use app::clients::Client;
use app::config::notes::Notes;
use app::connections::{self, Issued};
use app::grants::{self, Change, GrantScope};
use app::models::{AuditEntry, Connection, GrantMode, Outcome, Reason, User};
use app::modules::notes::attachments::INLINE_MAX_BYTES;
use app::modules::notes::{self};
use app::modules::{self, Switch};
use app::spaces::{self, Saved, SpaceId, SpaceName};
use app::storage_claims;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use laravel::config::filesystems::{Filesystems, LaravelCloudDisk};
use laravel::db::{self, col, values};
use laravel::http::client::Attachment;
use laravel::model::update;
use laravel::storage;
use laravel::testing::prelude::*;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use support::{call_tool, structured};

const TINY_PNG: [u8; 67] = [
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00,
    0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4, 0x89, 0x00, 0x00, 0x00, 0x0a, 0x49,
    0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0x00, 0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0d, 0x0a, 0x2d, 0xb4, 0x00, 0x00,
    0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

fn attachments_app() -> Application {
    app::testing::configure()
        .with_env("MODULES", "notes")
        .with_env("ALLOWED_CLIENTS", "claude-ai,codex")
        .create()
}

fn one_mib_app() -> Application {
    app::testing::configure()
        .with_env("MODULES", "notes")
        .with_env("ALLOWED_CLIENTS", "claude-ai,codex")
        .with_env("NOTES_ATTACHMENT_MAX_MIB", "1")
        .create()
}

fn no_modules_app() -> Application {
    app::testing::configure()
        .with_env("MODULES", "")
        .with_env("ALLOWED_CLIENTS", "claude-ai,codex")
        .create()
}

async fn turn_on() -> laravel::Result<()> {
    modules::turn(notes::KEY, Switch::On).await?;
    Ok(())
}

async fn space(owner: &User, name: &str) -> laravel::Result<SpaceId> {
    let parsed = SpaceName::parse(name).expect("valid space name");
    match spaces::create(owner.id, &parsed).await? {
        Saved::Saved(space) => Ok(SpaceId::new(space.id)),
        _ => panic!("expected a new space"),
    }
}

async fn agent(owner: &User, name: &str, reach: &[(SpaceId, &[CapabilityKey])]) -> laravel::Result<Issued> {
    let issued = support::connection(owner, Client::ClaudeAi, 30).await?;
    update!(Connection::query().filter(Connection::id.eq(issued.connection_id)) { name: name }).await?;
    for (space, keys) in reach {
        for key in *keys {
            assert_eq!(
                grants::set(
                    owner.id,
                    issued.connection_id,
                    *key,
                    GrantScope::Space(*space),
                    GrantMode::Allow,
                )
                .await?,
                Change::Applied
            );
        }
    }
    Ok(issued)
}

async fn call(app: &Application, issued: &Issued, tool: &str, arguments: Value) -> Value {
    let (status, response) = call_tool(app, &issued.token, tool, arguments).await;
    assert_eq!(status, StatusCode::OK, "{tool} answered {response}");
    response
}

async fn succeed(app: &Application, issued: &Issued, tool: &str, arguments: Value) -> Value {
    let response = call(app, issued, tool, arguments).await;
    assert_eq!(response["result"]["isError"], false, "{tool} failed: {response}");
    structured(&response).clone()
}

async fn create_note(app: &Application, issued: &Issued, space: SpaceId, title: &str, body: &str) -> i64 {
    let created = succeed(
        app,
        issued,
        "create_note",
        json!({ "space": space.get(), "title": title, "body": body }),
    )
    .await;
    created["note"]["id"].as_i64().expect("note id")
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

fn path_of_url(url: &str) -> String {
    url.split_once("://")
        .and_then(|(_, rest)| rest.find('/').map(|idx| rest[idx..].to_owned()))
        .unwrap_or_else(|| url.to_owned())
}

#[laravel::test(app = attachments_app)]
async fn owner_attaches_downloads_and_removes_files_without_touching_note_version_or_embeddings(
    app: Application,
) -> laravel::Result<()> {
    let disk = storage::fake("local")?;
    let fake = Arc::new(FakeEmbeddings::new());
    app.swap_as::<dyn EmbeddingsGateway>(fake);
    turn_on().await?;

    let owner = support::user("owner-files@example.com").await?;
    let stranger = support::user("stranger-files@example.com").await?;
    let personal = space(&owner, "Personal").await?;
    let writer = agent(&owner, "Claude laptop", &[(personal, &[notes::READ, notes::WRITE])]).await?;

    let note_id = create_note(&app, &writer, personal, "Lease", "Signed in May.").await;
    let version_before: i64 = db::table("notes")
        .filter(col("id").eq(note_id))
        .value("version")
        .await?
        .expect("note exists");
    let embeddings_before: Vec<Vec<u8>> = db::table("note_embeddings")
        .filter(col("user_id").eq(owner.id) & col("note_id").eq(note_id))
        .pluck("embedding")
        .await?;
    assert_eq!(embeddings_before.len(), 1);

    let payload = b"<html><body><script>alert(1)</script>hello</body></html>";
    app.post(format!("/notes/{note_id}/attachments"))
        .acting_as(&owner)
        .form(json!({ "submission_key": "web-key-1" }))
        .attach("file", Attachment::from_data(payload.to_vec(), "résumé final.html"))
        .await
        .assert_redirect();

    let quoted = app
        .post(format!("/notes/{note_id}/attachments"))
        .acting_as(&owner)
        .header("accept", "application/json")
        .header("x-requested-with", "XMLHttpRequest")
        .form(json!({ "filename": "June \"Field\" 32.csv", "submission_key": "web-key-quoted" }))
        .attach(
            "file",
            Attachment::from_data(b"a,b\n1,2\n".to_vec(), "June %22Field%22 32.csv"),
        )
        .await;
    quoted.assert_ok();
    let quoted_id = quoted.json()["id"].as_i64().expect("quoted id");
    let stored_quoted_name: String = db::table("note_attachments")
        .filter(col("id").eq(quoted_id))
        .value("filename")
        .await?
        .expect("quoted filename");
    assert_eq!(stored_quoted_name, "June \"Field\" 32.csv");
    app.delete(format!("/notes/{note_id}/attachments/{quoted_id}"))
        .acting_as(&owner)
        .await
        .assert_redirect();

    app.post(format!("/notes/{note_id}/attachments"))
        .acting_as(&owner)
        .form(json!({ "submission_key": "web-key-1" }))
        .attach("file", Attachment::from_data(payload.to_vec(), "résumé final.html"))
        .await
        .assert_redirect();

    assert_eq!(
        db::table("note_attachments")
            .filter(col("user_id").eq(owner.id) & col("note_id").eq(note_id))
            .count()
            .await?,
        1
    );

    let version_after: i64 = db::table("notes")
        .filter(col("id").eq(note_id))
        .value("version")
        .await?
        .expect("note exists");
    assert_eq!(version_after, version_before);
    let embeddings_after: Vec<Vec<u8>> = db::table("note_embeddings")
        .filter(col("user_id").eq(owner.id) & col("note_id").eq(note_id))
        .pluck("embedding")
        .await?;
    assert_eq!(embeddings_after, embeddings_before);

    let (attachment_id, claim_id): (i64, String) = {
        #[derive(db::FromRow)]
        struct Row {
            id: i64,
            claim_id: String,
        }
        let row: Row = db::table("note_attachments")
            .filter(col("user_id").eq(owner.id) & col("note_id").eq(note_id))
            .select(["id", "claim_id"])
            .first()
            .await?
            .expect("attachment stored");
        (row.id, row.claim_id)
    };
    let object_key = storage_claims::object_key(&claim_id);
    disk.assert_exists(&object_key).await;

    let download = app
        .get(format!("/notes/{note_id}/attachments/{attachment_id}"))
        .acting_as(&owner)
        .await;
    download.assert_ok();
    assert_eq!(download.text().as_bytes(), payload);
    assert_eq!(download.header("content-type"), Some("application/octet-stream"));
    assert_eq!(download.header("x-content-type-options"), Some("nosniff"));
    assert_eq!(
        download.header("content-security-policy"),
        Some("sandbox; default-src 'none'")
    );
    assert_eq!(download.header("cache-control"), Some("private, no-store"));
    assert_eq!(download.header("referrer-policy"), Some("no-referrer"));
    let disposition = download.header("content-disposition").expect("disposition");
    assert!(disposition.starts_with("attachment;"), "{disposition}");
    assert!(disposition.contains("filename*=UTF-8''"), "{disposition}");

    let partial = app
        .get(format!("/notes/{note_id}/attachments/{attachment_id}"))
        .acting_as(&owner)
        .header("range", "bytes=0-5")
        .await;
    partial.assert_status(StatusCode::PARTIAL_CONTENT);
    assert_eq!(partial.text().as_bytes(), &payload[0..6]);

    app.get(format!("/notes/{note_id}/attachments/{attachment_id}"))
        .acting_as(&stranger)
        .await
        .assert_not_found();
    app.delete(format!("/notes/{note_id}/attachments/{attachment_id}"))
        .acting_as(&stranger)
        .await
        .assert_not_found();

    modules::turn(notes::KEY, Switch::Off).await?;
    app.get(format!("/notes/{note_id}/attachments/{attachment_id}"))
        .acting_as(&owner)
        .await
        .assert_ok();
    app.post(format!("/notes/{note_id}/attachments"))
        .acting_as(&owner)
        .attach("file", Attachment::from_data(b"blocked".to_vec(), "x.txt"))
        .await
        .assert_status(StatusCode::CONFLICT);
    app.delete(format!("/notes/{note_id}/attachments/{attachment_id}"))
        .acting_as(&owner)
        .await
        .assert_status(StatusCode::CONFLICT);

    modules::turn(notes::KEY, Switch::On).await?;
    app.delete(format!("/notes/{note_id}/attachments/{attachment_id}"))
        .acting_as(&owner)
        .await
        .assert_redirect();

    disk.assert_missing(&object_key).await;
    assert_eq!(
        db::table("private_storage_claims")
            .filter(col("id").eq(claim_id.as_str()))
            .count()
            .await?,
        0
    );
    app.get(format!("/notes/{note_id}/attachments/{attachment_id}"))
        .acting_as(&owner)
        .await
        .assert_not_found();

    Ok(())
}

#[laravel::test(app = attachments_app)]
async fn agents_list_read_attach_and_remove_inline_attachments_within_space_grants(
    app: Application,
) -> laravel::Result<()> {
    let disk = storage::fake("local")?;
    turn_on().await?;

    let owner = support::user("inline-mcp@example.com").await?;
    let personal = space(&owner, "Personal").await?;
    let private_space = space(&owner, "Private").await?;
    let agent_a = agent(&owner, "Claude web", &[(personal, &[notes::READ, notes::WRITE])]).await?;
    let agent_b = agent(&owner, "Codex", &[(personal, &[notes::READ, notes::WRITE])]).await?;
    let private_writer = agent(
        &owner,
        "Private agent",
        &[(private_space, &[notes::READ, notes::WRITE])],
    )
    .await?;

    let note_id = create_note(&app, &agent_a, personal, "Expenses", "Q4 summary.").await;
    let private_note_id = create_note(&app, &private_writer, private_space, "Secret", "Tax docs.").await;

    let csv_body = "item,amount\ncoffee,4\n";
    let attached = succeed(
        &app,
        &agent_a,
        "attach_to_note",
        json!({
            "space": personal.get(),
            "note_id": note_id,
            "filename": "../budget.csv",
            "content_text": csv_body,
            "upload_key": "same-key-1"
        }),
    )
    .await;
    assert_eq!(attached["outcome"], "attached");
    assert_eq!(attached["attachment"]["filename"], "budget.csv");
    assert_eq!(attached["attachment"]["media_type"], "text/csv; charset=utf-8");
    assert_eq!(attached["attachment"]["sha256"], sha256_hex(csv_body.as_bytes()));
    assert_eq!(attached["attachment"]["added_by"], "this_connection");
    let csv_id = attached["attachment"]["id"].as_i64().expect("csv id");

    let replay = succeed(
        &app,
        &agent_a,
        "attach_to_note",
        json!({
            "space": personal.get(),
            "note_id": note_id,
            "filename": "budget.csv",
            "content_text": csv_body,
            "upload_key": "same-key-1"
        }),
    )
    .await;
    assert_eq!(replay["outcome"], "already_attached");
    assert_eq!(replay["attachment"]["id"], csv_id);

    let other_actor = succeed(
        &app,
        &agent_b,
        "attach_to_note",
        json!({
            "space": personal.get(),
            "note_id": note_id,
            "filename": "pixel.png",
            "content_base64": STANDARD.encode(TINY_PNG),
            "upload_key": "same-key-1"
        }),
    )
    .await;
    assert_eq!(other_actor["outcome"], "attached");
    assert_eq!(other_actor["attachment"]["media_type"], "image/png");
    let png_id = other_actor["attachment"]["id"].as_i64().expect("png id");
    assert_ne!(png_id, csv_id);

    let pdf_bytes = b"%PDF-1.4\n1 0 obj\n<<>>\nendobj\n";
    let pdf = succeed(
        &app,
        &agent_a,
        "attach_to_note",
        json!({
            "space": personal.get(),
            "note_id": note_id,
            "filename": "lease.pdf",
            "content_base64": STANDARD.encode(pdf_bytes)
        }),
    )
    .await;
    let pdf_id = pdf["attachment"]["id"].as_i64().expect("pdf id");

    let private_att = succeed(
        &app,
        &private_writer,
        "attach_to_note",
        json!({
            "space": private_space.get(),
            "note_id": private_note_id,
            "filename": "tax.txt",
            "content_text": "confidential"
        }),
    )
    .await;
    let private_att_id = private_att["attachment"]["id"].as_i64().expect("private id");

    let got = succeed(&app, &agent_a, "get_note", json!({ "id": note_id })).await;
    assert_eq!(got["note"]["attachments"].as_array().expect("attachments").len(), 3);

    let read_csv = call(&app, &agent_a, "read_note_attachment", json!({ "id": csv_id })).await;
    assert_eq!(structured(&read_csv)["outcome"], "read");
    assert_eq!(structured(&read_csv)["delivered"], "text");
    assert_eq!(read_csv["result"]["content"][1]["text"], csv_body);

    let read_png = call(&app, &agent_a, "read_note_attachment", json!({ "id": png_id })).await;
    assert_eq!(structured(&read_png)["outcome"], "read");
    assert_eq!(structured(&read_png)["delivered"], "image");
    assert_eq!(read_png["result"]["content"][1]["type"], "image");
    assert_eq!(read_png["result"]["content"][1]["mimeType"], "image/png");
    assert_eq!(read_png["result"]["content"][1]["data"], STANDARD.encode(TINY_PNG));

    let read_pdf = call(&app, &agent_a, "read_note_attachment", json!({ "id": pdf_id })).await;
    assert_eq!(structured(&read_pdf)["outcome"], "not_inline");
    assert_eq!(structured(&read_pdf)["delivered"], "none");

    let cross_read = call(&app, &agent_a, "read_note_attachment", json!({ "id": private_att_id })).await;
    assert_eq!(cross_read["result"]["isError"], true);
    assert_eq!(structured(&cross_read)["reason"], "not_found");

    let cross_write = call(
        &app,
        &agent_a,
        "remove_note_attachment",
        json!({ "space": private_space.get(), "id": private_att_id }),
    )
    .await;
    assert_eq!(cross_write["result"]["isError"], true);
    assert_eq!(structured(&cross_write)["reason"], "not_granted");

    let oversized = call(
        &app,
        &agent_a,
        "attach_to_note",
        json!({
            "space": personal.get(),
            "note_id": note_id,
            "filename": "huge.txt",
            "content_text": "a".repeat(INLINE_MAX_BYTES + 1)
        }),
    )
    .await;
    assert_eq!(oversized["result"]["isError"], true);
    assert_eq!(structured(&oversized)["reason"], "invalid_input");

    let claim_id: String = db::table("note_attachments")
        .filter(col("id").eq(csv_id))
        .value("claim_id")
        .await?
        .expect("claim");
    let removed = succeed(
        &app,
        &agent_a,
        "remove_note_attachment",
        json!({ "space": personal.get(), "id": csv_id }),
    )
    .await;
    assert_eq!(removed["outcome"], "removed");
    disk.assert_missing(&storage_claims::object_key(&claim_id)).await;

    let repeat_remove = call(
        &app,
        &agent_a,
        "remove_note_attachment",
        json!({ "space": personal.get(), "id": csv_id }),
    )
    .await;
    assert_eq!(repeat_remove["result"]["isError"], true);
    assert_eq!(structured(&repeat_remove)["reason"], "not_found");

    Ok(())
}

#[laravel::test(app = attachments_app)]
async fn transfer_tickets_stream_files_and_recheck_grants_revocation_and_pause_live(
    app: Application,
) -> laravel::Result<()> {
    let _disk = storage::fake("local")?;
    turn_on().await?;

    let owner = support::user("transfers@example.com").await?;
    let personal = space(&owner, "Personal").await?;
    let cli = agent(&owner, "Codex", &[(personal, &[notes::READ, notes::WRITE])]).await?;
    let note_id = create_note(&app, &cli, personal, "Archive", "Reference files.").await;

    let upload_oversized = call(
        &app,
        &cli,
        "upload_to_note",
        json!({
            "space": personal.get(),
            "note_id": note_id,
            "filename": "too-big.bin",
            "size_bytes": 26_u64 * 1024 * 1024
        }),
    )
    .await;
    assert_eq!(upload_oversized["result"]["isError"], true);
    assert_eq!(structured(&upload_oversized)["reason"], "invalid_input");
    assert!(
        !upload_oversized["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or_default()
            .contains("too-big.bin")
    );

    let comma_upload = call(
        &app,
        &cli,
        "upload_to_note",
        json!({
            "space": personal.get(),
            "note_id": note_id,
            "filename": "Sample, \"January\".csv",
            "size_bytes": 16
        }),
    )
    .await;
    let comma_text = comma_upload["result"]["content"][0]["text"].as_str().expect("text");
    assert!(
        comma_text.contains(r#"'file=@"./Sample, \"January\".csv"'"#),
        "{comma_text}"
    );
    assert!(comma_text.contains("-H 'Authorization: Bearer "), "{comma_text}");

    let secret_filename = "tax-return-canary-2026.pdf";
    let minted_upload = succeed(
        &app,
        &cli,
        "upload_to_note",
        json!({
            "space": personal.get(),
            "note_id": note_id,
            "filename": secret_filename,
            "size_bytes": 1024
        }),
    )
    .await;
    assert_eq!(minted_upload["outcome"], "upload_ready");
    let upload_url = minted_upload["upload"]["url"].as_str().expect("upload url");
    let upload_auth = minted_upload["upload"]["headers"]["Authorization"]
        .as_str()
        .expect("upload authorization header");
    let upload_token = upload_auth.strip_prefix("Bearer ").expect("bearer token");
    assert!(!upload_url.contains(secret_filename));
    assert!(!upload_url.contains("space="));
    assert!(!upload_url.contains(upload_token));
    let upload_path = path_of_url(upload_url);
    assert_eq!(upload_path, "/transfers/notes/uploads");

    let file_bytes = b"%PDF-1.7\nCANARY-BINARY-PAYLOAD\n";
    let uploaded = app
        .post(&upload_path)
        .header("authorization", upload_auth)
        .attach(
            "file",
            Attachment::from_data(file_bytes.to_vec(), "ignored-client-name.bin"),
        )
        .await;
    uploaded.assert_status(StatusCode::CREATED);
    let uploaded_json = uploaded.json();
    assert_eq!(uploaded_json["outcome"], "attached");
    assert_eq!(uploaded_json["attachment"]["filename"], secret_filename);
    assert_eq!(uploaded_json["attachment"]["sha256"], sha256_hex(file_bytes));
    let attachment_id = uploaded_json["attachment"]["id"].as_i64().expect("attachment id");

    let replayed = app
        .post(&upload_path)
        .header("authorization", upload_auth)
        .attach("file", Attachment::from_data(file_bytes.to_vec(), "retry.bin"))
        .await;
    replayed.assert_ok();
    let replayed_json = replayed.json();
    assert_eq!(replayed_json["outcome"], "already_attached");
    assert_eq!(replayed_json["attachment"]["id"], attachment_id);

    let minted_download = succeed(&app, &cli, "download_note_attachment", json!({ "id": attachment_id })).await;
    assert_eq!(minted_download["outcome"], "link_ready");
    let download_url = minted_download["download"]["url"].as_str().expect("download url");
    let download_auth = minted_download["download"]["headers"]["Authorization"]
        .as_str()
        .expect("download authorization header");
    let download_token = download_auth.strip_prefix("Bearer ").expect("bearer token");
    assert!(!download_url.contains(secret_filename));
    assert!(!download_url.contains(download_token));
    let download_path = path_of_url(download_url);
    assert_eq!(download_path, "/transfers/notes/downloads");

    let downloaded = app.get(&download_path).header("authorization", download_auth).await;
    downloaded.assert_ok();
    assert_eq!(downloaded.text().as_bytes(), file_bytes);
    assert_eq!(downloaded.header("content-type"), Some("application/octet-stream"));
    assert_eq!(downloaded.header("x-content-type-options"), Some("nosniff"));
    assert_eq!(
        downloaded.header("content-security-policy"),
        Some("sandbox; default-src 'none'")
    );
    assert_eq!(downloaded.header("cache-control"), Some("private, no-store"));

    let range_res = app
        .get(&download_path)
        .header("authorization", download_auth)
        .header("range", "bytes=0-7")
        .await;
    range_res.assert_status(StatusCode::PARTIAL_CONTENT);
    assert_eq!(range_res.text().as_bytes(), &file_bytes[0..8]);

    let bad_range = app
        .get(&download_path)
        .header("authorization", download_auth)
        .header("range", format!("bytes={}-", file_bytes.len()))
        .await;
    bad_range.assert_status(StatusCode::RANGE_NOT_SATISFIABLE);
    assert_eq!(
        bad_range.header("content-range"),
        Some(format!("bytes */{}", file_bytes.len()).as_str())
    );
    assert_eq!(bad_range.header("cache-control"), Some("private, no-store"));
    let latest_download_audit = AuditEntry::query()
        .filter(AuditEntry::user_id.eq(owner.id) & AuditEntry::tool.eq("download_note_attachment"))
        .order_by(AuditEntry::id.desc())
        .first()
        .await?
        .expect("download audit entry");
    assert_eq!(latest_download_audit.outcome, Some(Outcome::Failed));
    assert_eq!(latest_download_audit.reason, Some(Reason::InvalidInput));

    let missing_auth = app.get("/transfers/notes/downloads").await;
    missing_auth.assert_status(StatusCode::FORBIDDEN);
    assert_eq!(missing_auth.json()["reason"], "ticket_invalid");

    let tampered = app
        .get("/transfers/notes/downloads")
        .header(
            "authorization",
            "Bearer 0000000000000000000000000000000000000000000000000000000000000000",
        )
        .await;
    tampered.assert_status(StatusCode::FORBIDDEN);
    assert_eq!(tampered.json()["reason"], "ticket_invalid");

    let wrong_endpoint = app
        .get("/transfers/notes/downloads")
        .header("authorization", upload_auth)
        .await;
    wrong_endpoint.assert_status(StatusCode::FORBIDDEN);
    assert_eq!(wrong_endpoint.json()["reason"], "ticket_invalid");

    modules::turn(notes::KEY, Switch::Off).await?;
    let paused_res = app.get(&download_path).header("authorization", download_auth).await;
    paused_res.assert_status(StatusCode::CONFLICT);
    assert_eq!(paused_res.json()["reason"], "module_off");
    modules::turn(notes::KEY, Switch::On).await?;

    grants::remove(owner.id, cli.connection_id, notes::READ, GrantScope::Space(personal)).await?;
    let ungranted_res = app.get(&download_path).header("authorization", download_auth).await;
    ungranted_res.assert_status(StatusCode::FORBIDDEN);
    assert_eq!(ungranted_res.json()["reason"], "not_granted");

    grants::set(
        owner.id,
        cli.connection_id,
        notes::READ,
        GrantScope::Space(personal),
        GrantMode::Allow,
    )
    .await?;
    connections::revoke(owner.id, cli.connection_id).await?;
    let revoked_res = app.get(&download_path).header("authorization", download_auth).await;
    revoked_res.assert_status(StatusCode::UNAUTHORIZED);
    assert_eq!(revoked_res.json()["reason"], "connection_revoked");

    let fresh_cli = agent(&owner, "Codex 2", &[(personal, &[notes::READ])]).await?;
    let fresh_link = succeed(
        &app,
        &fresh_cli,
        "download_note_attachment",
        json!({ "id": attachment_id }),
    )
    .await;
    let fresh_path = path_of_url(fresh_link["download"]["url"].as_str().expect("url"));
    let fresh_auth = fresh_link["download"]["headers"]["Authorization"]
        .as_str()
        .expect("fresh auth");
    app.travel(11.minutes());
    let expired_res = app.get(&fresh_path).header("authorization", fresh_auth).await;
    expired_res.assert_status(StatusCode::FORBIDDEN);
    assert_eq!(expired_res.json()["reason"], "ticket_expired");

    let audits = AuditEntry::query()
        .filter(AuditEntry::user_id.eq(owner.id))
        .get()
        .await?;
    let serialized = serde_json::to_string(&audits)?;
    assert!(!serialized.contains(secret_filename));
    assert!(!serialized.contains("CANARY-BINARY-PAYLOAD"));
    assert!(!serialized.contains(upload_token));
    assert!(!serialized.contains(download_token));
    assert!(
        audits
            .iter()
            .any(|entry| entry.tool.as_deref() == Some("upload_to_note"))
    );
    assert!(
        audits
            .iter()
            .any(|entry| entry.tool.as_deref() == Some("download_note_attachment")
                && entry.reason == Some(Reason::NotGranted))
    );
    assert!(
        audits
            .iter()
            .any(|entry| entry.reason == Some(Reason::ConnectionRevoked))
    );

    Ok(())
}

#[laravel::test(app = attachments_app)]
async fn note_space_and_user_deletes_cascade_claims_and_storage_reap_cleans_orphans(
    app: Application,
) -> laravel::Result<()> {
    let disk = storage::fake("local")?;
    turn_on().await?;

    let owner = support::user("cascade-owner@example.com").await?;
    let doomed_user = support::user("doomed-owner@example.com").await?;
    let keep_space = space(&owner, "Keep").await?;
    let drop_space = space(&owner, "Drop").await?;
    let doomed_space = space(&doomed_user, "Doomed").await?;

    let writer = agent(
        &owner,
        "Claude",
        &[
            (keep_space, &[notes::READ, notes::WRITE]),
            (drop_space, &[notes::READ, notes::WRITE]),
        ],
    )
    .await?;
    let doomed_writer = agent(&doomed_user, "Claude", &[(doomed_space, &[notes::READ, notes::WRITE])]).await?;

    let keep_note = create_note(&app, &writer, keep_space, "Keep", "Stay.").await;
    let drop_note = create_note(&app, &writer, keep_space, "Drop note", "Bye.").await;
    let space_note = create_note(&app, &writer, drop_space, "Drop space", "Bye space.").await;
    let user_note = create_note(&app, &doomed_writer, doomed_space, "Drop user", "Bye user.").await;

    let attach = async |issued: &Issued, sp: SpaceId, nid: i64, name: &str| -> laravel::Result<String> {
        let res = succeed(
            &app,
            issued,
            "attach_to_note",
            json!({ "space": sp.get(), "note_id": nid, "filename": name, "content_text": "hello" }),
        )
        .await;
        let aid = res["attachment"]["id"].as_i64().expect("id");
        let claim_id: String = db::table("note_attachments")
            .filter(col("id").eq(aid))
            .value("claim_id")
            .await?
            .expect("claim");
        Ok(claim_id)
    };

    let keep_claim = attach(&writer, keep_space, keep_note, "keep.txt").await?;
    let keep_claim_two = attach(&writer, keep_space, keep_note, "keep-2.txt").await?;
    let keep_claim_three = attach(&writer, keep_space, keep_note, "keep-3.txt").await?;
    let note_claim = attach(&writer, keep_space, drop_note, "note.txt").await?;
    let space_claim = attach(&writer, drop_space, space_note, "space.txt").await?;
    let user_claim = attach(&doomed_writer, doomed_space, user_note, "user.txt").await?;

    storage_claims::release(owner.id, &keep_claim).await;
    disk.assert_exists(&storage_claims::object_key(&keep_claim)).await;

    succeed(
        &app,
        &writer,
        "delete_note",
        json!({ "space": keep_space.get(), "id": drop_note, "expected_version": 1 }),
    )
    .await;
    disk.assert_missing(&storage_claims::object_key(&note_claim)).await;
    assert_eq!(
        db::table("private_storage_claims")
            .filter(col("id").eq(note_claim.as_str()))
            .count()
            .await?,
        0
    );

    assert!(spaces::delete(owner.id, drop_space.get()).await?);
    assert_eq!(
        db::table("private_storage_claims")
            .filter(col("id").eq(space_claim.as_str()))
            .count()
            .await?,
        0
    );

    User::query().filter(User::id.eq(doomed_user.id)).delete().await?;
    assert_eq!(
        db::table("private_storage_claims")
            .filter(col("id").eq(user_claim.as_str()))
            .count()
            .await?,
        0
    );

    let pending_claim = storage_claims::reserve(owner.id).await?;
    storage::put(pending_claim.object_key(), b"abandoned").await?;

    modules::turn(notes::KEY, Switch::Off).await?;
    app.travel(2.hours());

    let cmd = app.command("storage:reap").await;
    cmd.assert_successful();

    disk.assert_exists(&storage_claims::object_key(&keep_claim)).await;
    disk.assert_exists(&storage_claims::object_key(&keep_claim_two)).await;
    disk.assert_exists(&storage_claims::object_key(&keep_claim_three)).await;
    disk.assert_missing(&storage_claims::object_key(&space_claim)).await;
    disk.assert_missing(&storage_claims::object_key(&user_claim)).await;
    disk.assert_missing(pending_claim.object_key()).await;

    Ok(())
}

#[laravel::test(app = no_modules_app)]
async fn storage_reap_runs_without_notes_installed_and_honors_blast_radius_guard(
    app: Application,
) -> laravel::Result<()> {
    let disk = storage::fake("local")?;
    let owner = support::user("blast@example.com").await?;

    let live_claim = storage_claims::reserve(owner.id).await?;
    assert!(storage_claims::publish(owner.id, live_claim.id()).await?);
    storage::put(live_claim.object_key(), b"live").await?;

    let mut orphan_keys = Vec::new();
    for _ in 0..2 {
        let orphan_id = laravel::str::Uuid::new_v4().to_string();
        let key = storage_claims::object_key(&orphan_id);
        storage::put(&key, b"orphan").await?;
        orphan_keys.push(key);
    }

    let report = storage_claims::reap().await.expect("reap completes with guard");
    assert!(report.skipped_blast_radius);
    assert_eq!(report.deleted_objects, 0);
    assert_eq!(report.failed_objects, 0);
    for key in &orphan_keys {
        disk.assert_exists(key).await;
    }
    disk.assert_exists(live_claim.object_key()).await;

    app.command("storage:reap").await.assert_failed();

    Ok(())
}

#[laravel::test(app = one_mib_app)]
async fn configured_attachment_cap_enforces_limits_on_web_and_transfer_routes(app: Application) -> laravel::Result<()> {
    let _disk = storage::fake("local")?;
    turn_on().await?;

    let owner = support::user("cap@example.com").await?;
    let personal = space(&owner, "Personal").await?;
    let cli = agent(&owner, "Codex", &[(personal, &[notes::READ, notes::WRITE])]).await?;
    let note_id = create_note(&app, &cli, personal, "Cap", "Body.").await;

    let over_slack = vec![b'x'; 1024 * 1024 + 80 * 1024];
    let between_cap_and_slack = vec![b'y'; 1024 * 1024 + 1024];

    app.post(format!("/notes/{note_id}/attachments"))
        .acting_as(&owner)
        .attach("file", Attachment::from_data(over_slack.clone(), "big.bin"))
        .await
        .assert_status(StatusCode::PAYLOAD_TOO_LARGE);

    app.post(format!("/notes/{note_id}/attachments"))
        .acting_as(&owner)
        .attach(
            "file",
            Attachment::from_data(between_cap_and_slack.clone(), "slightly-big.bin"),
        )
        .await
        .assert_redirect();
    assert_eq!(
        db::table("note_attachments")
            .filter(col("user_id").eq(owner.id))
            .count()
            .await?,
        0
    );

    let minted = succeed(
        &app,
        &cli,
        "upload_to_note",
        json!({ "space": personal.get(), "note_id": note_id, "filename": "slightly-big.bin" }),
    )
    .await;
    assert_eq!(minted["upload"]["max_bytes"], 1024 * 1024);
    let upload_path = path_of_url(minted["upload"]["url"].as_str().expect("url"));
    let upload_auth = minted["upload"]["headers"]["Authorization"].as_str().expect("auth");

    let audits_before = AuditEntry::query()
        .filter(AuditEntry::user_id.eq(owner.id))
        .count()
        .await?;

    app.post(&upload_path)
        .header("authorization", upload_auth)
        .attach("file", Attachment::from_data(over_slack, "big.bin"))
        .await
        .assert_status(StatusCode::PAYLOAD_TOO_LARGE);

    let after_413 = AuditEntry::query()
        .filter(AuditEntry::user_id.eq(owner.id))
        .order_by(AuditEntry::id.desc())
        .first()
        .await?
        .expect("413 audit entry");
    assert_eq!(after_413.tool.as_deref(), Some("upload_to_note"));
    assert_eq!(after_413.outcome, Some(Outcome::Failed));
    assert_eq!(after_413.reason, Some(Reason::InvalidInput));

    let non_file = app
        .post(&upload_path)
        .header("authorization", upload_auth)
        .form(json!({ "file": "not-a-file.txt" }))
        .await;
    non_file.assert_status(StatusCode::UNPROCESSABLE_ENTITY);

    let rejected = app
        .post(&upload_path)
        .header("authorization", upload_auth)
        .attach("file", Attachment::from_data(between_cap_and_slack, "slightly-big.bin"))
        .await;
    rejected.assert_status(StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(rejected.json()["max_bytes"], 1024 * 1024);

    let audits_after = AuditEntry::query()
        .filter(AuditEntry::user_id.eq(owner.id))
        .count()
        .await?;
    assert_eq!(audits_after, audits_before + 3);

    let show = app.get(format!("/notes/{note_id}")).acting_as(&owner).await;
    show.assert_ok();
    assert!(show.text().contains("1048576"));

    Ok(())
}

#[test]
fn notes_config_inline_arithmetic_and_private_disk_guard_fail_closed() {
    assert!(INLINE_MAX_BYTES.div_ceil(3) * 4 + 64 * 1024 < 2 * 1024 * 1024);

    assert_eq!(
        Notes {
            attachment_max_mib: None
        }
        .validate(),
        Ok(25 * 1024 * 1024)
    );
    assert_eq!(
        Notes {
            attachment_max_mib: Some(" 10 ".to_owned())
        }
        .validate(),
        Ok(10 * 1024 * 1024)
    );
    let empty_env_app = app::testing::configure()
        .with_env("MODULES", "notes")
        .with_env("NOTES_ATTACHMENT_MAX_MIB", "")
        .create();
    assert_eq!(
        empty_env_app.config().section::<Notes>().validate(),
        Ok(25 * 1024 * 1024)
    );
    for invalid in ["   ", "0", "-1", "257", "5MB", "abc"] {
        let invalid_app = app::testing::configure()
            .with_env("MODULES", "notes")
            .with_env("NOTES_ATTACHMENT_MAX_MIB", invalid)
            .create();
        assert!(invalid_app.config().section::<Notes>().validate().is_err(), "{invalid}");
    }

    let public_app = app::testing::configure().with_env("FILESYSTEM_DISK", "public").create();
    assert!(storage_claims::verify_private_disk(public_app.config()).is_err());

    let mut filesystems = Filesystems {
        default: "cloud".to_owned(),
        ..Default::default()
    };
    filesystems.add_disk(
        "cloud",
        LaravelCloudDisk::new("bucket", "https://example.r2.cloudflarestorage.com", "k", "s")
            .public_url("https://files.example.com"),
    );
    assert!(filesystems.disks.contains_key("cloud"));

    let _ = values! { id: 1_i64 };
}
