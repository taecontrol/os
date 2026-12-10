# Map

Where each area lives and how the areas connect. Decisions are in `docs/adr/`, terms in `docs/glossary.md`.

## Server

OS is a single Laravel for Rust application configured in `src/app.rs` and launched from `src/main.rs`.

- Routing: `src/routes/`, for web, API, machine, and broadcast routes. Health checks answer at `/up`.
- HTTP layer: handlers in `src/http/handlers/`, middleware in `src/http/middleware/`.
- Users and sign-in: `src/app.rs` registers the session guard and the password rule; the operator's user commands live in `src/console/`.
- Agent access: connections, tokens, and the authenticated connection each machine request carries in `src/connections.rs`; the liveness rule on the connection model in `src/models/connection.rs`; the OAuth authorization server in `src/oauth/`; the client catalog in `src/clients.rs`; `/mcp` served by rmcp in `src/mcp.rs`, behind the machine routes in `src/routes/machine.rs`.
- Authorization, audit, and Inbox: the capability and tool catalog of Core and installed modules in `src/capabilities.rs`, connection grants in `src/grants.rs`, the two-transaction authorization and audit gate in `src/gate.rs`, opaque agent transfer tickets in `src/transfers.rs`, private storage claims and daily reaping (`storage:reap`) in `src/storage_claims.rs`, Inbox queries, read state, and daily Inbox retention (`inbox:reap`) in `src/inbox.rs` with `INBOX_RETENTION_DAYS` in `src/config/inbox.rs`, and the Inbox screen in `resources/js/pages/Inbox.tsx`.
- Agents: the agent directory, signature resolution, and the `list_agents` and `create_agent` tools in `src/agents.rs`; the name rules agents share with Spaces in `src/names.rs`; the Agents screen in `resources/js/pages/Agents.tsx`, built from the sheet steps in `resources/js/components/sheet-steps.tsx` that the Space sheets also use.
- Spaces: Space names, CRUD, and the `list_spaces` tool in `src/spaces.rs`; Space-scoped grants in `src/grants.rs`; the Spaces screens in `resources/js/pages/Spaces.tsx`, the grant index in `resources/js/components/space-grants.ts`, and the lazy-loaded Space sheets in `resources/js/components/spaces.tsx`, which also hold each connection's Space access.
- Modules: the `Module` and `Mount` contracts, the provider that mounts the modules `MODULES` installs, and the `modules` table in `src/modules.rs`; the `MODULES` setting in `src/config/modules.rs`; the operator's `module:list`, `module:on`, and `module:off` commands in `src/console/modules.rs`. Each module's code lives under `src/modules/<key>/`, and `shipped()` in `src/app.rs` lists the modules this binary ships. The probe module in `tests/support/probe.rs` exercises the contract in tests and runs live through `examples/probe_installation.rs`.
- Notes: the `notes` module in `src/modules/notes/`, with its migrations, text rules, store, attachments (`src/modules/notes/attachments.rs`), gated transfer handlers (`src/modules/notes/transfers.rs`), eleven agent tools, `NOTES_ATTACHMENT_MAX_MIB` config in `src/config/notes.rs`, and the Notes screens in `resources/js/pages/Notes/`. Hybrid search and note meanings, with their indexing job, daily sweep, and the operator's `notes:embed-stale` command, live in `src/modules/notes/recall.rs`. The lazy-loaded Markdown editor lives in `resources/js/components/note-editor.tsx`, behind the form pieces in `note-form.tsx`; a note's lazy-loaded edit mode lives in `note-editing.tsx`. Home links to the screens while `notes` is installed.
- Tasks: the `tasks` module in `src/modules/tasks/`, with its migrations, cycle calendar (`cycles.rs`), text rules, store, six agent tools, the push when an agent waits on the user (`waiting.rs`), the Tasks screens' props (`pages.rs`), and the user's answers, comments, closes, and moves (`actions.rs`); `TASKS_CYCLE_DAYS` and `TASKS_CYCLE_TIMEZONE` in `src/config/tasks.rs`; the screens in `resources/js/pages/Tasks/`, built from the pieces in `resources/js/components/tasks.tsx` and the action forms in `resources/js/components/task-actions.tsx`. Home shows this cycle's open and waiting counts while `tasks` is installed.
- AI providers: the embeddings facade and its gateway seam in `src/ai.rs`, the OpenRouter adapter in `src/ai/openrouter.rs`, the test fake in `src/ai/testing.rs`, and the `OPENROUTER_*` and `AI_*` settings in `src/config/ai.rs`.
- Live updates: the zero-payload change events each user's write paths publish on their private `users.{id}` channel, and the `Changes` listeners that make screen props live, in `src/events.rs`; the channel's authorization in `src/routes/channels.rs`; the browser's Echo transport, loaded only when `VITE_REVERB_APP_KEY` is set, in `resources/js/live.ts`.
- Push notifications: notification validation and attempts in `src/notifications.rs`, push subscriptions, encryption, VAPID signing, and delivery in `src/push/`, the operator's `push:key` command in `src/console/`, and each phone's notifications card in `resources/js/components/this-device.tsx`.
- Models and database: models in `src/models/`, connections in `src/config/`, and forward-only migrations in `database/migrations/`, compiled into the binary via `build.rs`.
- Tests: `src/testing.rs` builds isolated test applications; feature tests live in `tests/`.

## Web app

The installable PWA is built with Inertia v3, React 19, `@ui-sdk/react`, Tailwind CSS v4, and Vite+, and served by Laravel for Rust.

- Root HTML template: `resources/views/app.html`. Client entry, which `@inertiajs/vite` also turns into the SSR entry at `bootstrap/ssr/app.js`: `resources/js/app.tsx`. Styles: `resources/css/app.css`.
- Server rendering and hydration: the hydrated flag in `resources/js/components/hydration.ts`, and the clock that renders dates in UTC on the server and in the browser's zone after hydration in `resources/js/components/clock.ts`.
- Pages in `resources/js/pages/`, with the sign-in screens under `auth/` and the consent screens under `oauth/`. Shared components in `resources/js/components/`.
- Static PWA assets in `public/`.

## Tooling

Vite+ and the TypeScript no-comments plugin (`lint/no-comments.ts`) are configured in `vite.config.ts`. Rust formatting uses `rustfmt.toml`, Cargo build cache sharing lives in `.cargo/config.toml`, CI runs in `.github/workflows/ci.yml`, and version-matched Laravel for Rust agent skills live in `.agents/skills/`.
