# ADR-0012: Search notes by meaning through an OpenRouter adapter and portable vectors

Date: 2026-12-06
Status: Accepted

## Context

Agents search notes with `search_notes`, which matched only literal words. Users write in Spanish, English, and Portuguese, so a note about a vet appointment stays hidden from an agent that asks about a "cita del veterinario" or a "canine checkup". Agents need to find notes by meaning, across languages.

Matching by meaning requires embeddings from a model. OS has no model of its own, so note text has to leave the installation for an external provider. That egress, and the provider key that pays for it, are new security surfaces: no secret value may enter a model's context, a log, or an audit entry, and the provider's responses are untrusted input.

OS runs on SQLite and on PostgreSQL, and CI tests both on a vanilla PostgreSQL 17 image. Laravel Cloud's serverless PostgreSQL scales to zero, so periodic background work wakes and bills the database. A note save must stay fast even when the provider is slow or down. Grants admit an agent to some Spaces and tags, so any meaning search must stay exact under those filters.

## Decision

Find notes by meaning with embeddings fetched from OpenRouter through a small internal adapter, stored as portable vectors, and fused with keyword ranking.

- **Adapter seam.** Modules ask `crate::ai` for embeddings and never see the provider. OpenRouter is the only provider behind it today; tests swap in a deterministic fake. OpenRouter gives one key and one wire format over many embedding models, so the operator picks the model in configuration.
- **Egress.** When the operator configures OpenRouter and Notes is on, installation maintenance embeds every note in the installation, including notes in Spaces no agent can reach, so that a later grant finds them at once. Every request asks providers not to retain or train on the data (`data_collection: deny`). A search sends only the query text.
- **Hardening.** The key lives in a type that prints only `[redacted]` and cannot be serialized. The base URL must be an HTTPS origin, optionally with the fixed `/api/v1` path, and redirects are off. Failures are classified from the status code alone, and the response body is never read, logged, or echoed on a failure. Response bytes are capped while streaming, and vectors are checked for count, index, width, finiteness, and norm before use. Because OpenRouter passes through the serving upstream provider's model identifier verbatim (such as `BAAI/bge-m3` or `parasail-bge-m3` when requesting `baai/bge-m3`), OS requires a non-empty `model` field in responses and relies on single-model requests, the embedding profile, and locked vector dimensions rather than matching response model strings. A rate limit or outage opens a short cool-down so OS stops calling a provider that is failing.
- **Portable vectors, exact cosine.** Vectors are unit-normalized, packed little-endian `f32` blobs in an ordinary binary column, scored in the application with an exact cosine over the agent's admitted notes. Each vector belongs to an embedding profile, the digest of provider, endpoint, model, dimensions, and passage recipe, so changing the model starts a new index with no DDL and never compares vectors across models.
- **Indexing off the write path.** A save drops the note's vectors in its own transaction and queues a debounced job that embeds the new text. A daily sweep, and an operator command, fill whatever the jobs missed. A provider failure never fails a save.
- **Ranking.** Unquoted words match any word, quoted phrases stay exact filters, and keyword ranks fuse with meaning ranks by reciprocal rank fusion. When meaning is unavailable, the search returns keyword results and says so. The human Notes screen stays keyword-only and newest first.
- **Ranked pages.** A ranked page's cursor is encrypted and bound to the connection, query, tags, and admitted Spaces, and reuses a cached query vector, so later pages are disjoint and cost no provider call. A changed grant or an expired vector makes the agent restart the search.

## Consequences

- Agents find notes by meaning across languages on both database engines, with the same behavior and tests.
- Note text leaves the installation for OpenRouter and the model provider it routes to. The operator accepts that by configuring the key; the data-collection setting limits retention but is a provider promise, not something OS can verify.
- Meaning lags a save by about the debounce window, and the daily sweep (up to 200 stale notes per run) plus `notes:embed-stale` catch up larger backlogs. Until then, the note is still found by its words.
- Every hybrid search reads the admitted notes' vectors into the application, about 4 KiB per 1024-dimension passage. When measured search time or bytes exceed budget, estimated around 5,000 passages per user, the meaning leg moves to PostgreSQL `pgvector` behind the same `recall` interface, without changing the agent tool, the adapter, or the jobs.
- OS owns a provider wire format and its validation. Adding a provider means adding one adapter.

## Alternatives considered

- **`pgvector` with an approximate index and embedding during the save.** It would diverge between SQLite and PostgreSQL, need a `pgvector` CI image, lose recall when Space and tag filters run after an approximate search, fix the dimension in DDL, and tie every save to the provider's latency and outages.
- **Scheduled indexing only.** A frequent schedule wakes serverless PostgreSQL around the clock; a rare one leaves new notes unfindable by meaning for hours.
- **All words required, and a fresh embedding for every page.** Requiring every word drops relevant notes for natural-language queries, and re-embedding each page costs a provider call per page and can reorder results between pages.
- **Embedding only notes in Spaces some agent can reach.** It sends less text, but each new grant would wait for a backfill before search by meaning works there, and grant changes would drive indexing.

## References

- [ADR-0007](0007-send-web-push-with-private-http-client.md)
- [ADR-0008](0008-package-and-toggle-modules-in-core.md)
- [ADR-0009](0009-flat-spaces-and-space-scoped-grants.md)
- [OpenRouter documentation](https://openrouter.ai/docs)
- [Issue #43](https://github.com/taecontrol/os/issues/43)
