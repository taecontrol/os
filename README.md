# Evidence: connect and revoke agents (issue #31)

Selected proof for the pull request that closes #31. Every user and connection is synthetic, except the claude.ai capture, which comes from a disposable Laravel Cloud test environment. Captured codes and tokens appear only as `os_ac_<redacted>` and `os_at_<redacted>`.

- `screens/`: consent, connections, Home, empty state, guide, refusal, the claude.ai connection, and before and after captures of two screen fixes.
- `videos/`: GIFs converted from browser recordings.
- `logs/`: protocol checks on SQLite and PostgreSQL, the claude.ai access-log notes, replay and deletion races, database outage timings, the secret scan, and the screen-flow logs.
