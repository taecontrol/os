# Map

Where each area lives and how the areas connect. Decisions are in `docs/adr/`, terms in `docs/glossary.md`.

## Server

OS is a single Laravel for Rust application configured in `src/app.rs` and launched from `src/main.rs`.

- Routing: `src/routes/web.rs` registers Inertia web routes, `src/routes/api.rs` registers JSON API routes, and `src/routes/channels.rs` registers broadcast channels. Health checks answer at `/up`.
- HTTP layer: `src/http/handlers/` holds resource handlers, starting with `src/http/handlers/home.rs`. `src/http/middleware/handle_inertia_requests.rs` shares app props and renders the Inertia `Error` page.
- Models and database: `src/models/user.rs` defines the `User` model and its factory. `src/config/database.rs` registers the `postgres` and `sqlite` connections, and `src/config/cors.rs` configures CORS for `/api/*`. Forward-only Rust migrations live in `database/migrations/` and compile into the binary via `build.rs`; seeders live in `database/seeders/`.
- Tests: `src/testing.rs` configures isolated test applications with `refresh_database()` (using `DATABASE_URL` when set, such as PostgreSQL in CI, or SQLite locally). Feature tests live in `tests/home.rs` and `tests/api.rs`; `tests/no_comments.rs` enforces the no-comments rule across Rust sources.

## Web app

The owner's installable PWA is built with Inertia v3, React 19, `@ui-sdk/react`, Tailwind CSS v4, and Vite+, and served by Laravel for Rust.

- Root HTML template: `resources/views/app.html` loads the PWA manifest, icons, and Vite assets.
- Client entry and styles: `resources/js/app.tsx` boots Inertia; `resources/css/app.css` imports Tailwind CSS v4.
- Pages: `resources/js/pages/Home.tsx` and `resources/js/pages/Error.tsx`.
- Static PWA assets: `public/manifest.webmanifest`, `public/favicon.ico`, and `public/icons/`.

## Tooling

Vite+ and the TypeScript no-comments plugin (`lint/no-comments.ts`) are configured in `vite.config.ts`. Rust formatting uses `rustfmt.toml`, Cargo build cache sharing lives in `.cargo/config.toml`, CI runs in `.github/workflows/ci.yml`, and version-matched Laravel for Rust agent skills live in `.agents/skills/`.
