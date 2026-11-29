import { useInfiniteQuery, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link, useNavigate, useParams, useSearch } from "@tanstack/react-router";
import { Button } from "@ui-sdk/react/button";
import {
  Drawer,
  DrawerBackdrop,
  DrawerClose,
  DrawerContent,
  DrawerDescription,
  DrawerTitle,
} from "@ui-sdk/react/drawer";
import {
  Menu,
  MenuContent,
  MenuItemIndicator,
  MenuRadioGroup,
  MenuRadioItem,
  MenuTrigger,
} from "@ui-sdk/react/menu";
import * as React from "react";
import { notificationsSend } from "../core/capabilities.ts";
import { refusedWith } from "./api.ts";
import {
  dayLabel,
  exact,
  isToday,
  outcomeLabel,
  reasonSentence,
  reasonShort,
  relative,
  timeOfDay,
} from "./format.ts";
import {
  CheckIcon,
  ChevronDownIcon,
  CloseIcon,
  FilterIcon,
  OutcomeMark,
  Spinner,
} from "./icons.tsx";
import {
  type AuditEntry,
  auditEntryQuery,
  auditQuery,
  connectionsQuery,
  useCapabilityTitle,
} from "./queries.ts";
import { useBlocking } from "./failures.ts";
import { NotificationContent } from "./notification-content.tsx";
import { useWide } from "./shell.tsx";
import { coldOpenEnded, coldOpenRendered, destinationRendered, tapped } from "./timing.ts";

const everyone = "all";

const Row = ({ entry, open }: { entry: AuditEntry; open: boolean }) => {
  const title = useCapabilityTitle();
  const why = reasonShort(entry.reason);
  const capability = title(entry.capability);
  return (
    <Link
      className="row"
      to="/inbox/$entryId"
      params={{ entryId: entry.id }}
      search={(previous) => previous}
      data-outcome={entry.outcome}
      aria-current={open ? "true" : undefined}
      onClick={open ? undefined : (event) => tapped(event, `/inbox/${entry.id}`)}
    >
      <OutcomeMark outcome={entry.outcome} />
      <span className="row-name">{entry.connection.name}</span>
      <span className="row-what">
        <span className="row-outcome">{outcomeLabel[entry.outcome]}</span>
        {capability !== null && <span className="row-cap">{capability}</span>}
        {why !== null && <span className="row-why">{why}</span>}
      </span>
      <time
        className="row-time"
        dateTime={new Date(entry.occurredAt).toISOString()}
        title={exact(entry.occurredAt)}
      >
        {isToday(entry.occurredAt) ? relative(entry.occurredAt) : timeOfDay(entry.occurredAt)}
      </time>
    </Link>
  );
};

const Fact = ({ label, children }: { label: string; children: React.ReactNode }) => (
  <div className="fact">
    <dt>{label}</dt>
    <dd>{children}</dd>
  </div>
);

const EntryBody = ({ entry }: { entry: AuditEntry }) => {
  const search = useSearch({ from: "/app/inbox" });
  const sentence = reasonSentence(entry.reason);
  const note = entry.annotation;
  React.useEffect(() => destinationRendered(`/inbox/${entry.id}`), [entry.id]);
  return (
    <>
      {sentence !== null && (
        <p className="reason">
          {sentence} {entry.reason !== null && <code>{entry.reason}</code>}
        </p>
      )}

      {entry.capability === notificationsSend.id && <NotificationContent entry={entry} />}

      {(note.purpose !== null || note.session !== null) && (
        <figure className="note">
          <figcaption>Note from {entry.connection.name}</figcaption>
          {note.purpose !== null && <blockquote>{note.purpose}</blockquote>}
          {note.session !== null && (
            <p className="note-session">
              Session <code>{note.session}</code>
            </p>
          )}
        </figure>
      )}

      <dl className="facts">
        <Fact label="Connection">
          <Link
            to="/connections/$id"
            params={{ id: entry.connection.id }}
            state={{ back: { entryId: entry.id, search } }}
          >
            {entry.connection.name}
          </Link>
        </Fact>
        {entry.capability !== null && (
          <Fact label="Capability">
            <code>{entry.capability}</code>
          </Fact>
        )}
        <Fact label="Started">{exact(entry.occurredAt)}</Fact>
        <Fact label="Finished">
          {entry.finishedAt === null ? "Not yet" : exact(entry.finishedAt)}
        </Fact>
      </dl>
    </>
  );
};

type Shown =
  | { readonly kind: "entry"; readonly entry: AuditEntry }
  | { readonly kind: "loading" }
  | { readonly kind: "gone" };

type Source = { readonly entryId: string; readonly byId: boolean };

const useShown = (
  connection: string | undefined,
  entryId: string | undefined,
  listed: AuditEntry | undefined,
): Shown | null => {
  const client = useQueryClient();
  const [source, setSource] = React.useState<Source | null>(null);
  const lastRow = React.useRef<AuditEntry | undefined>(undefined);
  let current = source;
  if (entryId !== source?.entryId) {
    current = entryId === undefined ? null : { entryId, byId: listed === undefined };
    lastRow.current = undefined;
    setSource(current);
  } else if (current !== null && !current.byId && listed === undefined) {
    current = { entryId: current.entryId, byId: true };
    setSource(current);
  }
  if (current !== null && !current.byId) lastRow.current = listed;

  const openedUnfinished =
    current !== null && !current.byId && listed?.outcome === "unfinished" ? current.entryId : null;
  React.useEffect(() => {
    if (openedUnfinished === null) return;
    void client.refetchQueries({ queryKey: auditQuery(connection).queryKey, exact: true });
  }, [client, connection, openedUnfinished]);

  const read = useQuery({
    ...auditEntryQuery(current?.entryId ?? ""),
    enabled: current?.byId === true,
  });
  if (current === null) return null;
  if (!current.byId && listed !== undefined) return { kind: "entry", entry: listed };
  if (refusedWith(read.error, "audit_entry_not_found")) return { kind: "gone" };
  const entry = read.isFetchedAfterMount ? read.data : (lastRow.current ?? read.data);
  return entry === undefined ? { kind: "loading" } : { kind: "entry", entry };
};

const Subtitle = ({ entry }: { entry: AuditEntry }) => {
  const title = useCapabilityTitle();
  return [title(entry.capability), entry.connection.name, relative(entry.occurredAt)]
    .filter((part) => part !== null)
    .join(" · ");
};

const Gone = () => (
  <div className="gone">
    <p className="muted">This entry no longer exists.</p>
    <Button className="btn" render={<Link to="/" />}>
      Go to Inbox
    </Button>
  </div>
);

const CloseEntry = () => {
  const navigate = useNavigate();
  return (
    <Button
      className="btn icon ghost"
      aria-label="Close"
      onClick={() => navigate({ to: "/", search: (previous) => previous })}
    >
      <CloseIcon size={18} />
    </Button>
  );
};

const EntryPane = ({ shown }: { shown: Shown }) => (
  <aside className="detail" aria-label="Inbox entry">
    {shown.kind === "entry" ? (
      <>
        <header className="detail-head">
          <OutcomeMark outcome={shown.entry.outcome} size={24} />
          <div className="detail-title">
            <h2>{outcomeLabel[shown.entry.outcome]}</h2>
            <p className="muted">
              <Subtitle entry={shown.entry} />
            </p>
          </div>
          <CloseEntry />
        </header>
        <EntryBody key={shown.entry.id} entry={shown.entry} />
      </>
    ) : (
      <>
        <header className="detail-head">
          <div className="detail-title" />
          <CloseEntry />
        </header>
        {shown.kind === "gone" && <Gone />}
      </>
    )}
  </aside>
);

const EntrySheet = ({ shown }: { shown: Shown | null }) => {
  const navigate = useNavigate();
  const last = React.useRef<Shown | null>(shown);
  if (shown !== null) last.current = shown;
  const kept = last.current;
  return (
    <Drawer
      driver="pointer"
      open={shown !== null}
      onOpenChange={(open) => {
        if (!open) void navigate({ to: "/", search: (previous) => previous });
      }}
    >
      <DrawerBackdrop />
      <DrawerContent className="sheet" initialFocus="content">
        <span className="grip" aria-hidden="true" />
        {kept !== null && (
          <>
            <header className="detail-head">
              {kept.kind === "entry" && <OutcomeMark outcome={kept.entry.outcome} size={24} />}
              <div className="detail-title">
                <DrawerTitle>
                  {kept.kind === "entry" ? outcomeLabel[kept.entry.outcome] : "Inbox entry"}
                </DrawerTitle>
                {kept.kind === "entry" && (
                  <DrawerDescription>
                    <Subtitle entry={kept.entry} />
                  </DrawerDescription>
                )}
              </div>
              <DrawerClose className="btn icon ghost" aria-label="Close">
                <CloseIcon size={18} />
              </DrawerClose>
            </header>
            <div className="sheet-scroll">
              {kept.kind === "entry" && <EntryBody key={kept.entry.id} entry={kept.entry} />}
              {kept.kind === "gone" && <Gone />}
            </div>
          </>
        )}
      </DrawerContent>
    </Drawer>
  );
};

const groupByDay = (list: ReadonlyArray<AuditEntry>) => {
  const groups: Array<{ label: string; items: Array<AuditEntry> }> = [];
  for (const entry of list) {
    const label = dayLabel(entry.occurredAt);
    const last = groups.at(-1);
    if (last !== undefined && last.label === label) last.items.push(entry);
    else groups.push({ label, items: [entry] });
  }
  return groups;
};

const Rows = ({ list, openId }: { list: ReadonlyArray<AuditEntry>; openId: string | null }) => (
  <div className="panel rows">
    {groupByDay(list).map((group) => (
      <React.Fragment key={group.label}>
        <h2 className="day">{group.label}</h2>
        {group.items.map((entry) => (
          <Row key={entry.id} entry={entry} open={entry.id === openId} />
        ))}
      </React.Fragment>
    ))}
  </div>
);

const Filter = ({ connection }: { connection: string | undefined }) => {
  const navigate = useNavigate();
  const connections = useQuery({ ...connectionsQuery, refetchOnMount: false }).data ?? [];
  const chosen = connections.find((item) => item.id === connection);
  const choose = (value: string) =>
    navigate({ to: "/", search: value === everyone ? {} : { connection: value } });
  return (
    <Menu modal={false}>
      <MenuTrigger className="btn filter">
        <FilterIcon size={16} />
        <span className="filter-name">
          {connection === undefined ? "All connections" : (chosen?.name ?? "One connection")}
        </span>
        <ChevronDownIcon size={16} />
      </MenuTrigger>
      <MenuContent className="menu" align="end" sideOffset={6} collisionPadding={12}>
        <MenuRadioGroup
          value={connection ?? everyone}
          onValueChange={(value) => void choose(String(value))}
        >
          <MenuRadioItem value={everyone} closeOnSelect>
            <span className="menu-text">All connections</span>
            <MenuItemIndicator>
              <CheckIcon size={16} />
            </MenuItemIndicator>
          </MenuRadioItem>
          {connections.map((item) => (
            <MenuRadioItem key={item.id} value={item.id} closeOnSelect>
              <span className="menu-text">{item.name}</span>
              <MenuItemIndicator>
                <CheckIcon size={16} />
              </MenuItemIndicator>
            </MenuRadioItem>
          ))}
        </MenuRadioGroup>
      </MenuContent>
    </Menu>
  );
};

export const InboxScreen = () => {
  const wide = useWide();
  const { connection } = useSearch({ from: "/app/inbox" });
  const { entryId } = useParams({ strict: false });
  const audit = useInfiniteQuery(auditQuery(connection));
  const entries = audit.data?.pages.flatMap((page) => page.entries);
  const listed = entryId === undefined ? undefined : entries?.find((entry) => entry.id === entryId);
  const shown = useShown(connection, entryId, listed);
  const blocked = useBlocking() !== null;
  const filtered = connection !== undefined;

  React.useEffect(() => {
    if (blocked || entries === undefined) return;
    if (entries.length > 0) coldOpenRendered();
    else coldOpenEnded();
  }, [blocked, entries]);

  return (
    <div className="split">
      <div className="scroll">
        <div className="page">
          <header className="head">
            <h1>Inbox</h1>
            {(filtered || (entries !== undefined && entries.length > 0)) && (
              <Filter connection={connection} />
            )}
          </header>

          {entries === undefined ? (
            <div className="panel rows loading" aria-busy="true" />
          ) : entries.length === 0 ? (
            <div className="panel empty">
              {filtered ? (
                <p className="muted">Nothing from this connection yet.</p>
              ) : (
                <>
                  <p className="empty-title">No activity yet</p>
                  <p className="muted">Activity appears here when an agent's app connects to OS.</p>
                </>
              )}
            </div>
          ) : (
            <>
              <Rows list={entries} openId={wide ? (entryId ?? null) : null} />
              {audit.hasNextPage && (
                <footer className="more">
                  <Button
                    className="btn"
                    disabled={audit.isFetching}
                    data-busy={audit.isFetching ? "" : undefined}
                    aria-busy={audit.isFetching}
                    onClick={() => void audit.fetchNextPage()}
                  >
                    <span className="btn-label">Load more</span>
                    <span className="btn-wait">
                      <Spinner />
                    </span>
                  </Button>
                </footer>
              )}
            </>
          )}
        </div>
      </div>
      {wide
        ? shown !== null && <EntryPane shown={shown} />
        : !blocked && <EntrySheet shown={shown} />}
    </div>
  );
};
