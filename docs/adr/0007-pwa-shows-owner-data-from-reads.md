# ADR-0007: Show the owner's connections and Inbox entries only from reads

Date: 2026-11-28
Status: Accepted

## Context

The PWA must never show a permission or a connection status that Core does not enforce, unless it is visibly pending or failed. A connection as Core returns it carries more than the owner's last change: its status, which expires with time, its last use, which every agent call moves, and grants another device may change. A grant or revoke response describes the connection when Core handled the write. A read that started later can already know more, and the browser cannot tell which of the two answers is newer from the order they arrive in.

The first design kept the screen up to date from write responses: it queued writes per connection, tagged each with an ordering ticket, dropped stale ones after a lost response, and patched the cached list with each confirmed row. Three review rounds of #17 each found another ordering in which that patch showed something Core did not enforce, such as a revoked connection turning active again or a newer last use disappearing. The Inbox had the same kind of problem: a listed entry and a separate read of the same entry were two copies, and keeping them in agreement across Close, filters, and paging did not converge.

`AGENTS.md` asks the PWA to apply predictable writes optimistically. A grant or revoke is not predictable in that sense, because its result depends on facts the PWA does not hold.

## Decision

Every connection fact on screen comes from one read: the list of connections. Nothing writes connection data into the client cache by hand, and a write's response never reaches the screen.

A connection has at most one write at a time. A write sends its request, then reads the list again, starting that read after Core answers, and the connection unlocks only when such a read succeeds. If the answer is lost, the connection stays locked until a read started after the loss succeeds; a failed read shows the blocking failure screen and keeps the lock. While a write runs, the switch shows the tapped value as pending. Each new read of the list replaces any read still running, so the newest read is the one whose result shows. The exception is the first read, before any list has loaded: a new read joins it instead.

An Inbox entry opened from a list has one copy on screen: the detail shows that list's row. A deep link to an entry the list does not hold shows the entry read by its id. The detail keeps its source while it stays open, so a deep-linked entry that a list loads later appears twice, from two independent reads. Being absent from a refreshed list does not mean the entry was deleted: the detail then reads the entry by id, and only that read's not-found says it is gone.

The owner chose this on 2026-11-28, after the third review round of #17.

## Consequences

- What the owner sees on a connection is always a state Core held at a moment after the owner's last write.
- A write takes about one extra round trip before its pending state clears, about 300 to 600 ms on 4G, and the owner cannot tap the same connection again until then. Other connections stay usable.
- A lost response or a failed read locks only the affected connection, but it stays locked until a read succeeds, including through the failure screen.
- Opening an unfinished Inbox entry refreshes its list, and a different filter's cached list can briefly show an older copy of the same entry until it revalidates.
- A request still running inside Core after the read that unlocked its connection can still land late. Closing that would need ordering in Core, which #16 does not have.

## Alternatives considered

- **Ordering tickets on a per-connection write queue.** Faster when nothing goes wrong. Each review round found an ordering that showed something Core did not enforce.
- **Applying only the grant named in the write response.** Leaves expiry and changes from other devices out of order.
- **A revision number on each connection row.** Would order every answer, but changes #16's owner API and requires Core to order changes made by agent calls and by time.
- **Reading each connection directly and writing the result into the cache.** Reads for two connections can land out of order.
- **Keeping a separate read of an open Inbox entry and merging it into every loaded list.** Needs a merge across lists that is protected against paging and running reads; this is the design that did not converge.

## References

- [ADR-0005: Build the PWA with React, ui-sdk, TanStack Router, and TanStack Query](0005-pwa-stack.md)
- [Issue #17](https://github.com/taecontrol/os/issues/17)
