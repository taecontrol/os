# Glossary

**Core**: the shared part of OS that owns user identity, agent connections, capability grants, the audit log, approvals, and notifications. Every external request enters OS through Core.

**Module**: one capability area, such as Notes, Secrets, or Google accounts. The operator turns an installed module on or off for every user inside OS without losing stored data.

**Installed module**: a module this OS binary ships and the installation lists in `MODULES`. Installing or removing one takes a deploy; turning an installed module on or off doesn't. A module starts off until the operator turns it on.

**User**: a person an installation serves. They sign in to OS with email and password and own their records; no user sees another user's data. Deleting a user deletes everything they own.

**Operator**: whoever runs an installation and its console commands. The operator creates and deletes users, gets their set-password links, and installs modules and turns them on or off for every user.

**Set-password link**: a signed link the operator hands to a user so they can choose a password. It works for 60 minutes and only until the user's password changes.

**User route**: a browser route under Laravel's `web` session guard and CSRF protection. It acts only for the signed-in user and refuses agent credentials.

**Machine route**: a non-browser route for agents and OAuth clients, such as `/mcp` or OAuth token endpoints. Agents authenticate with their own credentials and cannot use user session cookies.

**Connection**: a user-approved identity an agent uses to act in OS. It has a name, a client, an end the user chose at consent (7, 30, or 90 days), a revocation state, and grants. A connection is active while it is not revoked, its end has not passed, and its client is allowed; blocked while its client is not allowed; and ended once it is revoked or expired. An ended connection never works again. Each request on a machine route carries its verified identity, the **authenticated connection**: one active connection of one user, never a user and never able to use a user's session.

**Agent**: a named bot inside one user's account, such as "Maxwell", whatever connection it arrives through. One connection can carry many agents. The user creates, renames, and deletes agents in OS; a connection granted `agents.create` can also create them, and any connection with a reaching grant can list their names. The name is unique to that user regardless of case. Renaming keeps the agent's id, so every byline shows the current name; deleting it frees the name and leaves "(deleted)" on past activity.

**Signature**: the agent a tool call says is acting, passed as the optional `agent` argument every tool accepts. OS checks only that the name belongs to one of the user's live agents and refuses the call with `unknown_agent` and the valid names when it doesn't. It is an unverified claim: any agent on a connection can sign as any agent of its user, and the connection's grants decide what the call may do. The Inbox shows it as "Maxwell · via Cursor".

**Client catalog**: the MCP clients OS knows (claude.ai, Claude Code, Codex, and Cursor), each pinned in code with its client ID and the callbacks it may return to.

**Allowed clients**: the catalog clients the operator lets connect to an installation, set in `ALLOWED_CLIENTS`. The default is none. Removing a client blocks its existing connections until it is allowed again.

**Consent page**: the page where a signed-in user approves or denies a client's request to connect, and names the connection and chooses how long it lasts.

**Space**: a flat compartment one user owns, such as `Personal` or `Mamasan`, with a stable id and a name unique to that user regardless of case. A new Space starts closed: no connection reaches it until the user grants one. Renaming keeps its id and grants; deleting it removes everything stored in it and every grant on it, while the Inbox keeps its history.

**Grant**: the user's choice of `allow`, `ask`, or `deny` for one connection, capability, and scope. An installation grant covers the whole OS; a Space grant covers one Space. Without a grant, the gate denies the attempt.

**Capability**: a grantable permission in Core's catalog, owned by Core or an installed module, with an installation, Space, or discovery scope. Each capability owns one or more tools; a module's tools work only while that module is on.

**Tool**: one concrete MCP action belonging to a capability, such as reading or deleting inside a Space. For a Space-scoped capability, each tool declares whether the `space` argument is required or optional.

**Gate**: the Core code that checks a connection and its grant before running a tool. It records the attempt before the action starts and the outcome after the action returns. For a quiet tool it records only a refusal or failure.

**Quiet tool**: a tool that changes nothing and only answers the agent that called it, such as `search_notes`. The gate authorizes every call to it, but a successful call leaves no audit entry and never reaches the Inbox. Tools are audited unless they declare themselves quiet.

**Audit entry**: the record of one attempt. It includes the verified connection, the capability and tool when known, timestamps, the outcome, a reason when applicable, and any unverified annotations from the client, including its signature. Inbox retention deletes it once its user has read it long enough.

**Attempt**: an agent call that names a catalog capability, or an authentication check that finds a revoked, expired, or blocked connection.

**Inbox**: the PWA screen that lists audit entries, newest first, including attempts Core refused. Successful calls to quiet tools leave no entry, so they never appear. Pending `ask` approvals will also land here once approvals are built (#20).

**Read**: an Inbox entry its user has opened in OS or covered with "Mark all as read". Only the user marks entries read; agents can't, and loading or prefetching a page never does. The first read sets the time.

**Inbox retention**: OS permanently deletes an Inbox entry, its audit entry, and its notification once the entry has been read for `INBOX_RETENTION_DAYS` days, 30 by default. Unread entries stay.

**Live update**: a change event, such as `InboxUpdated` or `SpacesUpdated`, that OS broadcasts with an empty payload on the private channel of the user whose data changed. A screen open in that user's browser reloads the props that listen for it; the event itself never carries their data.

**Note**: a titled Markdown text with up to 16 tags that one user owns inside one Space. Agents granted `notes.read` search and read the notes in their admitted Spaces, and agents granted `notes.write` create, update, and delete them, naming the version they last read. The user reads every note in OS, even while the `notes` module is off, and creates, edits, and permanently deletes notes there while it is on.

**Note attachment**: one immutable file owned by one user and attached to one note, stored as a single object on the installation's private disk. Attaching or removing a file never changes the note's text version or note meanings. The owner downloads attachments even while `notes` is off; agents read, upload, and remove attachments within their Space grants while `notes` is on.

**Private storage claim**: a Core database record authorizing OS to retain one private object under `os-managed/v1/<uuid>`. Deleting the owning attachment, note, Space, or user removes the claim immediately in SQL, and Core's daily `storage:reap` pass removes unreferenced objects even when a module is paused or uninstalled.

**Transfer ticket**: a short-lived opaque token minted by a gated agent tool for streaming bytes over HTTP. Core stores only its SHA-256 hash so filenames and IDs never appear in URLs, and every redemption re-enters the gate so revocation, grant changes, and module pauses apply live.

**Note meaning**: the embedding of one note's title and body under one embedding profile, split into overlapping passages. It is derived data: editing the title or body drops it at once, and installation maintenance builds it again.

**Embedding profile**: the identity of one way of embedding notes: provider, endpoint, model, dimensions, and passage recipe. Note meanings are compared only within one profile, so changing the model or dimensions in configuration starts a new index.

**Installation maintenance**: background work OS does for the whole installation rather than for any connection, such as building note meanings. It runs only while its module is on, and it isn't an attempt, so it leaves no audit entry.

**Hybrid search**: how `search_notes` ranks notes when the query has words: notes that match any word and notes close in meaning, fused into one best-first order. When meaning isn't available, it ranks by words alone and tells the agent so. The user's Notes screen matches words only and lists newest first.

**Task**: a piece of work one user's agents keep inside one Space, with a one-line title, a one-line outcome, an owner (one of the user's agents, or the user), a status (to do, in progress, waiting on you, done, or dropped), an optional due date, links to the external items it refers to, and a timeline. Agents granted `tasks.read` list, read, and search tasks in their admitted Spaces; agents granted `tasks.write` create and change them, naming the version they last read. The user reads every task in OS, even while the `tasks` module is off. While the module is on, the user also answers, comments on, closes, and moves tasks in OS, but doesn't create them or edit their fields.

**Subtask**: a task that belongs to another task in the same Space, one level deep, with its own owner, outcome, and status. It lives in its parent's cycle and moves with it. The parent shows how many of its subtasks are done and can't be marked done or dropped while one is open. The user can mark any subtask done in OS, including an agent's.

**Outcome**: the line that says when a task is done, shown as "Done when" in OS.

**Cycle**: the stretch of days every task belongs to, `TASKS_CYCLE_DAYS` long (7 by default) in the installation's `TASKS_CYCLE_TIMEZONE`. Agents plan into this cycle or the next one; there is no backlog.

**Waiting on you**: the status of a task whose agent asked the user a question. The agent sends the question with the status; OS adds it to the Inbox and pushes it to the user's phones. The user's answer lands in the timeline and puts the task back in progress.

**From last cycle**: an open task whose cycle has ended. It doesn't roll over: an agent or the user moves it into this cycle with a reason, an agent may move it to the next one, or either drops it. A waiting task from last cycle is answered only after it moves.

**Timeline**: a task's history of creation, comments, status changes, moves, edits, and new links, each with the agent and connection that made it, or the user. Comments land on closed tasks too.

**History**: the OS screen that lists closed tasks by cycle, newest first, and searches them by title, outcome, owner, and Space.

**Push subscription**: the push address and encryption keys a phone's browser issues for OS, held under the user who turned notifications on for that phone. Only that user's tap creates one; turning off, signing out on that phone, a new password, and deleting the user remove it. The address and its keys are secrets.

**Push key**: the installation's VAPID key pair, whose private half signs the token that identifies OS to the push service when it sends to a push subscription. It is configured as its private half in `VAPID_PRIVATE_KEY` and generated by `push:key`.

**Notification**: a message and optional details an agent sends to the user's phone via Declarative Web Push, tied to the call's audit entry.
