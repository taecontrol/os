# OS

OS is a single-owner Laravel for Rust application that gives the owner's AI agents tools to act on what the owner cares about, such as memory, secrets, and Google accounts, while keeping the owner in control from a mobile-first Inertia and React PWA.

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

Open `http://127.0.0.1:8000` in your browser. `laravel dev` starts the Rust web server, queue worker, and Vite+ asset server together.

To use PostgreSQL locally instead of SQLite, set `DB_CONNECTION=postgres` and `DATABASE_URL=postgres://postgres@127.0.0.1/os` in `.env` before running `laravel migrate`.

## Verification

```sh
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test
pnpm run types:check
pnpm run check
pnpm run build
```

## Deploy to Laravel Cloud

Create an application on [Laravel Cloud](https://laravel.com/cloud) pointing at this repository, attach a PostgreSQL database, and configure the environment commands:

- Build commands:

```sh
cargo build --release
pnpm install --frozen-lockfile && pnpm run build
```

- Deploy commands:

```sh
os migrate --force
```

Laravel Cloud sets `APP_KEY`, `DATABASE_URL`, and the listening host and port automatically for each environment.
