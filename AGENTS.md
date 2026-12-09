# OS

OS gives its users' AI agents the tools to act on the things each user cares about: memory, secrets, Google accounts, and more areas to come. It replaces Nook and google-accounts-mcp. Redesign each area for OS rather than porting it; their code and decisions are input, not a template.

Each area is a module the operator installs and turns on or off for every user of the installation. Keep the shared core small: identity, permissions, the audit log, approvals, and notifications. How modules are packaged and enabled is an architecture decision that belongs in an ADR.

OS is public, and anyone should be able to install it. An installation serves several users, and each user owns their records and sees only their own. Every record a user owns references that user with a foreign key that cascades on delete, so deleting the user deletes everything they own. Keep installation-specific values in configuration, never in code.

## How to decide

- Agents do the work; the user keeps control. Every capability starts as an agent tool. The PWA is where each user sees what their agents did, approves what waits on them, and gets notified on their phone.
- OS feels like one product. One permission concept spans every module, and one inbox holds agent activity and pending approvals. The operator's agent handles module installation and asks the operator only for what it cannot obtain alone. Toggling an installed module on or off is instant inside OS.
- Design mobile first. The web app feels instant: preload routes and data on intent with Inertia prefetching, use deferred or live props where appropriate, and keep predictable interactions responsive. A cold open shows its first screen within 1 s on a 4G phone network, and navigation after intent takes under 100 ms.
- When two designs are both valid, choose the one that grants less by default and fails closed.
- Use one stack: Rust with Laravel for Rust on the server, deployed to Laravel Cloud; Inertia with React, TypeScript, Tailwind CSS, and Vite+ on the client. Build interfaces from ui-sdk (`@ui-sdk/react` and `@ui-sdk/core`) components rather than custom controls. Introduce another language, framework, or UI library only for a concrete reason, recorded in an ADR.
- Never guess Laravel for Rust APIs from Laravel PHP or other Rust frameworks. Before writing or changing Rust handlers, models, migrations, Inertia pages, workflows, or tests, read the relevant skill under `.agents/skills/` and consult the version-matched docs bundled with the installed `laravel-rust` crate.

## Obligations on every change

- Secret values never enter a model's context. No agent tool, error, log line, or audit entry returns or records a value.
- Every agent action is authorized against its user's grant and fails closed outside it. Every refusal, failure, and action that changes data or hands it out of OS lands in the audit log. Only a successful read that just answers the calling agent stays out of it, and only from a tool that declares itself quiet (ADR-0015).
- Code carries no comments. `pnpm run check` enforces this in TypeScript and `cargo test` enforces it in Rust. Put a decision in an ADR and every other why in a name, a type, or a test.
- The only documentation is ADRs in `docs/adr/`, the glossary in `docs/glossary.md`, the map in `docs/map.md`, and a short README that says what OS is and how to install it. Update the map when you add, move, or remove an area; it is a light index that says where each area lives, not a copy of the project structure or a list of its files. Update the glossary when you name a domain concept. Leave everything the code already says to the code.

## Development phase

OS has no users besides the owner. Write no backward compatibility, rollback paths, or migrations that preserve old data. Nook and google-accounts-mcp stay in production until the OS module that replaces each is ready; then a one-time script imports the owner's real data.

Work in small pull requests that merge fast. Issues live in this repository's GitHub tracker.

## Proof

Unit tests are not proof. For every change the owner can see, use the product as a real user: run every case you defined as a complete flow, on a local installation seeded with realistic synthetic data, and put a video or screenshots of each case in the pull request description.

Read the owner's real accounts only with their permission for that case, and only to read. Every write, such as sending mail or changing a calendar, goes against test accounts or test events.

## Merging

The most sensitive thing a pull request touches sets its tier. When in doubt, take the higher tier.

1. Merge yourself once checks are green: tests, fixtures, and synthetic data; the glossary, map, and README; UI that does not change which data is read or written; refactors with no behavior change; tooling and CI that add or tighten checks; minor and patch dependency updates.
2. Merge after the owner approves the proof: new or changed behavior in a module, such as flows, screens, agent tools, or CLI commands; schema and data model changes; new dependencies and major updates.
3. Wait for the owner to approve the change itself: authentication, tokens, permissions, and agent grants; secret handling, encryption, and the audit log; writes to real external accounts; importing, migrating, or deleting the owner's real data; deployment configuration and deploys; loosening, skipping, or removing a check; new or changed ADRs.

## Language

Write everything in this repository in English: code, docs, UI text, issues, and pull requests. Talk to the owner in Spanish.
