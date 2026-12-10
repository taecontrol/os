# OS

OS is a Laravel for Rust application that gives its users' AI agents tools to act on what each user cares about, such as memory, secrets, and Google accounts, while keeping each user in control from a mobile-first Inertia and React PWA. An installation serves several users, and each user sees only their own data.

## Prerequisites

- Rust 1.99 or later (`rustup update`)
- Node.js 26, pnpm, and [Vite+](https://viteplus.dev/) (`vp`)
- [Laravel CLI](https://laravel.com/rust/docs/installation#installing-the-laravel-cli) (`curl -fsSL https://laravel.com/install.sh | sh`)
- PostgreSQL for production (SQLite is configured as the default for local development)

## Run locally

```sh
git clone https://github.com/taecontrol/os.git
cd os
cp .env.example .env
pnpm install
laravel key:generate
laravel migrate
laravel dev
```

Open `http://localhost:8000` in your browser. `laravel dev` starts the Rust web server, queue worker, and Vite+ asset server together.

No agent can connect until you allow its app. To connect Claude Code or Codex to your local installation, set `ALLOWED_CLIENTS=claude-code,codex` in `.env`, then add `http://localhost:8000/mcp` as an MCP server in the app. Each user finds the steps under Connect an agent in OS.

## See changes live

Open screens refresh when a user comes back to them. To also update them the moment an agent acts, run a local Reverb server: set `BROADCAST_CONNECTION=reverb` and choose your own `REVERB_APP_ID`, `REVERB_APP_KEY`, and `REVERB_APP_SECRET` in `.env`, then run `laravel reverb:start` next to `laravel dev`. Browsers receive only `REVERB_APP_KEY`, and the updates carry no data: each open screen fetches its own changes.

## Turn on notifications

Users turn notifications on for each iPhone from Home, in OS opened from the Home Screen on iOS 18.4 or later. The installation needs a push key first. Write one to a new file, put its contents in `VAPID_PRIVATE_KEY`, then delete the file:

```sh
laravel push:key storage/app/vapid.key
```

Replacing the key later leaves every phone unreachable until its user turns notifications off and on again.

## Manage users

OS sends no email. Create each user from the console, then hand them the link the command prints. The link lets them choose a password and works for 60 minutes:

```sh
laravel user:create ana@example.com "Ana Morales"
```

When a user loses their password, or their link expires, print a new link. Their data and current password stay as they were until they use it:

```sh
laravel user:password-link ana@example.com
```

To delete a user and everything they own, run `laravel user:delete ana@example.com`. It asks for confirmation; `--force` skips it.

In production, run the same commands with the release binary, such as `os user:create ana@example.com "Ana Morales"`. Anyone who can run console commands in production can sign in as any user.

To use PostgreSQL locally instead of SQLite, set `DB_CONNECTION=postgres` and `DATABASE_URL=postgres://postgres@127.0.0.1/os` in `.env` before running `laravel migrate`.

## Turn modules on or off

Modules add areas such as memory or secrets. List the modules to install in `MODULES`, comma-separated, and deploy; left empty, none are installed. An installed module starts off. Turn it on or off for every user without redeploying:

```sh
laravel module:list
laravel module:on <key>
laravel module:off <key>
```

Turning a module off refuses its agent tools from that moment and stops its background work. Users keep their grants and stored data, and can still read that data in OS.

## Verification

```sh
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test
pnpm run types:check
pnpm run check
pnpm run build:ssr
pnpm run test:browser
```

## Deploy to Laravel Cloud

Create an application on [Laravel Cloud](https://laravel.com/cloud) pointing at this repository, attach a PostgreSQL database and a private Object Storage bucket (set as the default disk for file attachments), and configure the environment commands:

- Build commands:

```sh
cargo build --release
pnpm install --frozen-lockfile && pnpm run build
```

- Deploy commands:

```sh
os migrate --force
```

Laravel Cloud sets `APP_KEY`, `DATABASE_URL`, and the listening host and port automatically for each environment. Set these environment variables yourself:

```sh
APP_URL=https://your-installation.example.com
ALLOWED_CLIENTS=claude-ai,claude-code,codex,cursor
MODULES=
VAPID_PRIVATE_KEY=<the contents of the file os push:key wrote>
SESSION_DRIVER=database
CACHE_STORE=database
```

`APP_URL` makes set-password links point at your installation, and agents connect to `<APP_URL>/mcp`, so it must be the exact public URL they reach. `ALLOWED_CLIENTS` lists the agent clients this installation accepts, from `claude-ai`, `claude-code`, `codex`, and `cursor`; left empty, no agent can connect. Database sessions make signing out end the session on the server, and the database cache shares the login throttle across instances and restarts.

Turn on the scheduler for the application so OS runs its daily maintenance. Among other work, it permanently deletes Inbox entries read more than `INBOX_RETENTION_DAYS` days ago (30 if unset).

Each user can keep up to `AGENTS_MAX_PER_USER` named agents (50 if unset).
