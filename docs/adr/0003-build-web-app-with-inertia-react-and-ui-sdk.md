# ADR-0003: Build the web app with Inertia, React, ui-sdk, Tailwind CSS, and Vite+

Date: 2026-12-01
Status: Accepted

## Context

OS needs a mobile-first, installable PWA whose cold open shows its first screen within 1 s on a 4G phone network and whose navigation after intent takes under 100 ms.

Running on Laravel for Rust ([ADR-0001](0001-run-on-laravel-rust-and-laravel-cloud.md)) provides first-party Inertia v3 integration with React, TypeScript, Tailwind CSS v4, and Vite+. Inertia delivers initial page props in the first HTML response without an extra JSON round trip, supports client-side prefetching, deferred props, and Live Props over Reverb WebSockets, and detects asset version changes on navigation after a deploy.

On 2026-12-01, the owner chose to adopt Inertia with React while continuing to build interface controls from `@ui-sdk/react` and `@ui-sdk/core`.

## Decision

Build the OS web app with Inertia v3, React 19, `@ui-sdk/react` and `@ui-sdk/core`, Tailwind CSS v4, and Vite+, managed with pnpm and served by Laravel for Rust.

Use Inertia's router, server-provided page props, prefetching, and asset versioning instead of maintaining a separate client router, client query cache, and standalone owner JSON API. Pin `@ui-sdk/react` and `@ui-sdk/core` to exact versions while pre-1.0.

## Consequences

- Rust handlers return typed Inertia pages directly without maintaining a separate owner JSON API client or client-side query cache.
- Initial renders include the page's data in the first HTML response, and Inertia handles post-deploy asset changes by triggering a clean reload when the asset version mismatches.
- Navigation speed after intent relies on Inertia prefetching and partial reloads, and live Inbox updates can use Inertia Live Props over Reverb.
- Permission and connection screens naturally reflect server reads after each redirect rather than hand-patched client cache writes.
- Because `@ui-sdk/*` is pre-1.0, OS pins exact versions and absorbs breaking changes on upgrade.

## Alternatives considered

- **Standalone SPA with TanStack Router and TanStack Query.** Duplicates routing and data fetching against Laravel for Rust's built-in Inertia stack and requires maintaining a separate owner JSON API.
- **Switch UI primitives to shadcn/ui.** Fits Tailwind conventions directly, but the owner chose to continue using `@ui-sdk/react` and `@ui-sdk/core`.

## References

- [ADR-0001: Run OS on Laravel for Rust and Laravel Cloud](0001-run-on-laravel-rust-and-laravel-cloud.md)
- [Laravel for Rust Inertia documentation](https://laravel.com/rust/docs/inertia)
- [ui-sdk](https://ui-sdk.dev)
