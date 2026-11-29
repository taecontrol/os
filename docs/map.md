# Map

Where each area lives and how the areas connect. Decisions are in `docs/adr/`, terms in `docs/glossary.md`.

## Core

The `os-core` Worker owns owner sign-in, agent connections, capability grants, the audit log, and notifications.

- Requests enter at `src/core/worker.ts`. `src/core/core.ts` groups owner and machine routes and applies the identity checks in ADR-0003. `src/core/refusal.ts` maps errors to JSON responses.
- Owner identity: the contract in `src/core/identity.ts`; Access verification in `src/core/access.ts`; the local-only synthetic owner in `src/core/synthetic-owner.ts`, which the `SYNTHETIC_OWNER` flag in `vite.config.ts` keeps out of production builds.
- Owner state: `src/core/owner.ts`, `migrations/`, and the `owner:reset` scripts in `package.json`. New owner-bound tables follow ADR-0004.
- Connections and grants: `src/core/connections.ts` accepts a consent request, creates the connection at redemption, and checks whether a connection is live. `src/core/owner-api.ts` serves the owner HTTP API. `src/core/capabilities.ts` declares what agents can be granted.
- Agent calls and audit: `src/core/gate.ts` records the grant decision before running an action. `src/core/audit.ts` reads the audit log for the owner.
- MCP clients over OAuth: `src/core/oauth.ts` runs the authorization server from `@cloudflare/workers-oauth-provider` for the OAuth client allowlist, screens `/oauth/token`, creates the connection when a client redeems its code, and checks every `/mcp` bearer token against a live connection. `src/core/consent.ts` turns `/authorize` into a consent request and serves the owner's consent API. Consent requests and OAuth grants live in the `OAUTH_KV` namespace.
- MCP tools and notifications: `src/core/mcp.ts` serves discovery and gated calls. `src/core/notifications.ts` stores messages and push subscriptions and ties delivery to the call's audit entry. `src/core/push.ts` encrypts and sends each push.
- Configuration: `wrangler.jsonc` declares the Worker, its D1 and KV bindings, and the required secrets; `src/core/config.ts` validates the secrets.
- Speed samples: `POST /api/timings` in `src/core/owner-api.ts` writes one `pwa_timing` log line per sample the PWA reports.
- Tests: `test/core/` runs in workerd; `test/*.test.ts` runs in Node (production build, owner reset, dev server, no-comments rule).

## PWA

The owner's web app, served by `os-core` as static assets behind Access. `index.html` loads `src/app/main.tsx`; `public/` holds the manifest, the icons, and `_headers`. `wrangler.jsonc` sends API, OAuth, and machine paths to the Worker first and every other path to the app.

- Routes and preloading: `src/app/router.tsx`. The shell, navigation, and failure screens: `src/app/shell.tsx`.
- Screens: `src/app/inbox.tsx`, `src/app/connections.tsx`, `src/app/consent.tsx`, and `src/app/push-settings.tsx`. `src/app/notification-content.tsx` renders notification previews and Markdown details in the Inbox.
- Data: `src/app/api.ts` derives the client from `OwnerApi` in `src/core/owner-contract.ts`; `src/app/queries.ts` holds the query cache and its keys; `src/app/writes.ts` runs grant and revoke writes one at a time per connection; `src/app/failures.ts` handles sign-in reloads and the screens that block owner data.
- Speed reporting: `src/app/timing.ts`. Type checking uses `src/app/tsconfig.json`, which adds DOM types for the app only.

## Tooling

Vite+ in `vite.config.ts`, the no-comments rule in `lint/`, CI in `.github/workflows/ci.yml`. `scripts/generate-vapid.ts` creates an installation's Web Push key pair.
