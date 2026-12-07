# ADR-0013: Note attachments with private storage claims and gated transfer tickets

Date: 2026-12-07
Status: Accepted

## Context

Notes hold Markdown text and tags, and users also keep reference documents (PDFs, images, spreadsheets, archives) that do not belong in a Git repository. Both the owner in the web app and authorized agents need to attach, inspect or download, and remove files on notes before the owner's real memories and attachments move from Nook (#8).

Two constraints shape the design:

- **Database and object storage do not share a transaction.** On Laravel Cloud, container disks reset on deploy, so production files live in a private Laravel Cloud Object Storage bucket (`laravel::storage`), while ownership and cascade deletes live in SQLite or PostgreSQL. Deleting a note, Space, or user removes database rows by cascade even when the `notes` module is paused or uninstalled, so physical object cleanup cannot depend on `notes` running.
- **MCP clients differ in how they move bytes.** Remote web clients such as `claude.ai` can only call MCP tools, while local agents (`Claude Code`, `Codex`, `Cursor`) have shell tools (`curl`) and cannot pass a 25 MiB file through model context tokens. At the same time, every agent byte transfer must honor live connection liveness, Space grants, module pauses, configurable size limits, and the Core audit log.

## Decision

Store each attachment as one immutable object on the default private disk, tracked by Core storage claims, and move agent bytes through bounded inline MCP calls plus Core opaque transfer tickets that re-enter `gate::run`.

- **Core private storage claims (`src/storage_claims.rs`).** Every managed object lives at `os-managed/v1/<claim_uuid>` and corresponds to a row in `private_storage_claims(id, user_id, expires_at)` with `ON DELETE CASCADE` from `users`. In-flight uploads reserve a 1-hour pending claim, write the object first, then atomically publish (`expires_at = NULL`) inside the owning transaction. `note_attachments` holds a composite foreign key to `private_storage_claims(user_id, id)` and an `AFTER DELETE` trigger (on both SQLite and PostgreSQL) that deletes the claim when a note, Space, or attachment is deleted. A daily Core reaper (`storage:reap`, aligned with the single daily maintenance window so serverless PostgreSQL keeps scale-to-zero) purges expired tickets, expired pending claims, and unreferenced objects under `os-managed/v1/`, failing closed on database errors and skipping deletion if more than half of managed objects look unreferenced. At boot, Core refuses to start if the default filesystem disk is configured as public.
- **Core opaque transfer tickets (`src/transfers.rs`).** For files larger than inline MCP limits, gated tools (`download_note_attachment`, `upload_to_note`) mint a 256-bit random token valid for 10 minutes and persist only its SHA-256 hash and metadata in `transfer_tickets`. Requests target fixed `/transfers/<module>/downloads` and `/transfers/<module>/uploads` paths and carry the ticket in `Authorization: Bearer <ticket>`, keeping filenames, user IDs, Space IDs, and bearer tokens out of HTTP access logs. Every HTTP redemption validates the ticket, strips the `Authorization` header, resumes the connection via `agents::resume` (recording inactive connection refusals just like bearer auth), and runs `gate::run` directly in the module handler so revocation, grant changes, module pauses, and invalid upload/range inputs apply live and land in the audit log.
- **Bounded inline MCP + ticketed HTTP transfers.** `notes.read` gains `read_note_attachment` (UTF-8 text up to 256 KiB framed as untrusted data, or sniffed PNG/JPEG/GIF/WebP up to 1 MiB as an image block) and `download_note_attachment` (10-minute GET ticket); `get_note` returns attached file metadata. `notes.write` gains `attach_to_note` (inline text or base64 up to `min(1 MiB, configured cap)`), `upload_to_note` (10-minute multipart POST ticket with idempotent `upload_key`), and `remove_note_attachment`.
- **Configurable size cap and safe downloads.** `NOTES_ATTACHMENT_MAX_MIB` (default `25` when unset or empty per Laravel's `.env` semantics, range `1..=256`, fail-closed at boot when set to any other non-integer or out-of-range value) drives both web and transfer `LimitUploads` middleware, upload validation, and the UI prop from one source. HTTP downloads always serve `Content-Type: application/octet-stream` with `Content-Disposition: attachment`, `X-Content-Type-Options: nosniff`, `Content-Security-Policy: sandbox; default-src 'none'`, `Cache-Control: private, no-store`, and `Referrer-Policy: no-referrer`. Sniffed `media_type` is stored strictly for display and inline MCP inspection.
- **Independent of note text version.** Attaching or removing a file never increments `notes.version`, never changes `notes.updated_at`, and never drops `note_embeddings`. Owner reads and downloads on `/notes/{id}` keep working while `notes` is paused; uploads and removals fail closed with `409` (rechecked under `modules::availability_locked` inside the publish transaction).

## Consequences

- Agents on `claude.ai` can read small text/images and attach small files in one MCP call, while `Claude Code`, `Codex`, and `Cursor` stream files up to `NOTES_ATTACHMENT_MAX_MIB` with zero file bytes entering model context.
- Future modules (such as Google account email or Drive attachments) can reuse `storage_claims` and `transfers` unchanged without touching `gate.rs`.
- Deleting a note or attachment reclaims the object immediately after commit; Space and user deletions end access immediately in SQL and reclaim physical objects by the next daily `storage:reap` pass (or on demand via `os storage:reap`).
- Ticketed transfers record two Inbox entries per transfer (ticket issued and bytes moved), keeping the audit ledger honest without inventing a second audit store.
- Production deployments on Laravel Cloud must attach a private Object Storage bucket as the environment's default disk.

## Alternatives considered

- **MCP-only chunked base64 transfers.** Keeps all traffic on `POST /mcp`, but real `Claude Code`, `Codex`, and `Cursor` clients pass every MCP tool argument and result through LLM context tokens, making 25 MiB transfers impractical and discarding native HTTP Range/HEAD streaming (`FileResponse`).
- **Presigned Laravel Cloud bucket URLs.** Verified in `laravel-rust`'s `laravel_cloud.rs` that presigned URLs sign only the `host` header with `UNSIGNED-PAYLOAD`, so they cannot enforce `NOTES_ATTACHMENT_MAX_MIB`, cannot be revoked, bypass `gate::run` and audit, and lose download security headers.
- **Stateless signed query URLs without `transfer_tickets`.** Saves one Core table, but places filenames, user IDs, connection IDs, and Space IDs into URL query strings visible to reverse-proxy logs.
- **Module-owned cleanup sweep inside Notes.** Stops running if Notes is removed from `MODULES` and would force a module job to run while the module is paused.

## References

- [ADR-0004](0004-serve-mcp-with-rmcp-and-authorize-agents-with-own-oauth-server.md)
- [ADR-0006](0006-core-authorization-and-audit-gate.md)
- [ADR-0008](0008-package-and-toggle-modules-in-core.md)
- [ADR-0009](0009-flat-spaces-and-space-scoped-grants.md)
- [ADR-0011](0011-edit-notes-with-lazy-loaded-tiptap-markdown-editor.md)
- [Issue #44](https://github.com/taecontrol/os/issues/44)
