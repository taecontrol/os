# ADR-0011: Edit notes with a lazy-loaded Tiptap Markdown editor

Date: 2026-12-06
Status: Accepted

## Context

Notes stores Markdown, and agents read and write that Markdown through the Notes tools. Users now create and edit notes in OS, mostly on phones. Phone users expect to see formatting while they type rather than Markdown syntax, so OS needs a rich-text editor whose output is the same Markdown that agents read.

[ADR-0003](0003-build-web-app-with-inertia-react-and-ui-sdk.md) builds interface controls from ui-sdk and keeps the first screen within 1 s on a 4G phone. ui-sdk has no rich-text surface. A rich-text editor is large, and most visits to OS only read.

Editing an agent's note in place must not corrupt Markdown the editor cannot represent, such as tables, images, deep headings, or raw HTML. A note's body comes from agents and may be hostile, so the editor must never run HTML from it or follow script links.

## Decision

Edit note bodies with Tiptap (MIT) and its Markdown extension, which parses with Marked. Keep every surrounding control in ui-sdk: the toolbar, menus, link popover, dialogs, and form fields. Tiptap supplies only the editable surface.

- **Lazy loading.** Tiptap loads in its own chunk, only when the user opens the new-note screen or starts editing a note; pressing, hovering, or focusing Edit preloads it. Read screens and every other screen never download it. Until it arrives, the body shows the note through the read-only Markdown view.
- **Markdown in, Markdown out.** The editor receives and returns Markdown. The server keeps storing and validating Markdown text, so agents and humans share one format.
- **Round-trip safety.** Markdown that the editor cannot edit stays in the note unchanged: tables and images become uneditable nodes that keep their Markdown (reference-style images resolve to inline syntax so their URL and title survive), fenced code blocks size their fence above any inner backtick run, all six heading levels survive, and Marked's HTML and bare-URL rules are turned off so that raw HTML and plain addresses stay literal text. Output escapes only the characters that would otherwise change the document. A small set of normalizations is accepted, such as `*` bullets becoming `-`, loose lists becoming tight, and reference-style images becoming inline.
- **No raw HTML, safe links.** The editor never parses HTML from a note body. Links are kept only for `http`, `https`, and `mailto` addresses.
- **Exact pins.** Tiptap, its extensions, and Marked are pinned to exact versions. Minimal escaping relies on a private Tiptap serializer method, so each upgrade must re-prove the round trip.

## Consequences

- Phone users edit formatted text, and agents keep reading and writing plain Markdown.
- The editor chunk weighs about 156 kB gzipped and costs nothing on read-only visits. On a cold cache, the first edit or new note waits for it unless intent preloaded it.
- OS depends on a second UI library for one surface. Its styling lives in OS's CSS, and its controls stay ui-sdk, so the product still looks like one system.
- Some Markdown changes form after a human save even when the content does not, so a diff of an edited note can show list markers or spacing that changed.
- A Tiptap upgrade can silently change serialization. The private method and the round-trip browser test are where that shows up.

## Alternatives considered

- **Plain textarea with Markdown syntax.** Smallest and fully faithful, but phone users would type and read raw syntax, and formatting would not show until they save.
- **Custom contenteditable editor.** Selection, IME, undo, paste, and mobile keyboards are a large surface to own, and bugs there lose user text.
- **Other editors.** Lexical and Slate have no first-party Markdown round trip and would need a custom serializer. Milkdown is built on the same ProseMirror core as Tiptap but brings its own theming and plugin model, which would compete with ui-sdk. CodeMirror edits source text rather than formatted text.

## References

- [ADR-0003](0003-build-web-app-with-inertia-react-and-ui-sdk.md)
- [Tiptap Markdown](https://tiptap.dev/docs/editor/markdown)
- [Issue #61](https://github.com/taecontrol/os/issues/61)
