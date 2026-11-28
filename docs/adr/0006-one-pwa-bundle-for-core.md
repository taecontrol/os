# ADR-0006: Ship Core's PWA screens as one bundle with no lazy chunks

Date: 2026-11-28
Status: Accepted

## Context

ADR-0002 serves one PWA build from `os-core`, with lazy-loaded chunks for each module. Core's own screens (Inbox, Connections, a connection's page, and consent) come first, before any module exists.

The owner keeps the PWA installed on the Home Screen and opens it again hours or days later, often after a deploy. The PWA has no service worker, so nothing keeps the files of the build it started with. A deploy replaces the hashed assets the open app still refers to. If a screen lived in a lazy chunk, opening it after a deploy would request a file that no longer exists and fail.

Every byte in the first load also counts against the 1 s cold open on a 4G phone network. Lazy chunks would trim the first load; one bundle makes every Core screen pay for all of them.

ui-sdk loads some of its own parts with dynamic imports, such as the sheet presentation the Drawer uses, so the bundler splits chunks even when the app has no lazy routes.

## Decision

Build Core's screens into one JavaScript bundle and one stylesheet, with code splitting turned off for the client build so that dependencies' dynamic imports are inlined too. A deploy then cannot break a screen in an app that is already open, because the app never asks for another chunk.

The first load stays within budget: Core's screens, React, the router, the query cache, the ui-sdk components, and the Effect API client weigh about 273 KB gzip, under the 300 KB limit, and opened in about 0.6 s on an emulated 4G profile.

The owner accepted this as part of the #17 spec on 2026-11-27, following Despensa's ADR-0009, which made the same choice for the same reason.

## Consequences

- An app left open across a deploy keeps working until it reloads, and it runs the old build until then.
- Every Core screen and every dependency it reaches is in the first load, including code a session may never use. New Core screens and #18's Markdown renderer have to fit in the remaining budget.
- When the first module adds a lazy chunk under ADR-0002, that chunk has the same deploy problem, and the module's design has to handle it, for example by reloading the app when a chunk is missing.

## Alternatives considered

- **Lazy routes for Core screens.** Smaller first load, but a screen first opened after a deploy fails to load.
- **A service worker that caches the build.** Keeps old chunks available, but #17 and #18 deliberately have no service worker and no offline mode.

## References

- [ADR-0002: Run each module as a private Cloudflare Worker behind OS Core](0002-module-architecture.md)
- [ADR-0005: Build the PWA with React, ui-sdk, TanStack Router, and TanStack Query](0005-pwa-stack.md)
- [Issue #17](https://github.com/taecontrol/os/issues/17)
