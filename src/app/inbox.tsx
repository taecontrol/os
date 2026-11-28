import { useInfiniteQuery, useQuery } from "@tanstack/react-query";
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
import { useWide } from "./shell.tsx";
import { coldOpenRendered, destinationRendered, tapped } from "./timing.ts";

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
      onClick={tapped}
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
  React.useEffect(destinationRendered, []);
  return (
    <>
      {sentence !== null && (
        <p className="reason">
          {sentence} {entry.reason !== null && <code>{entry.reason}</code>}
        </p>
      )}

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

const knownOutcome = (listed: AuditEntry | undefined, read: AuditEntry | undefined) => {
  if (listed === undefined || read === undefined) return listed ?? read;
  return listed.outcome === "unfinished" ? read : listed;
};

const useShown = (entryId: string | undefined, listed: AuditEntry | undefined): Shown | null => {
  const query = useQuery({ ...auditEntryQuery(entryId ?? ""), enabled: entryId !== undefined });
  if (entryId === undefined) return null;
  if (refusedWith(query.error, "audit_entry_not_found")) return { kind: "gone" };
  const entry = knownOutcome(listed, query.data);
  if (entry !== undefined) return { kind: "entry", entry };
  return { kind: "loading" };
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

const Rows = ({
  list,
  opened,
  openId,
}: {
  list: ReadonlyArray<AuditEntry>;
  opened: AuditEntry | undefined;
  openId: string | null;
}) => (
  <div className="panel rows">
    {groupByDay(list).map((group) => (
      <React.Fragment key={group.label}>
        <h2 className="day">{group.label}</h2>
        {group.items.map((entry) => (
          <Row
            key={entry.id}
            entry={entry.id === opened?.id ? opened : entry}
            open={entry.id === openId}
          />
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
  const shown = useShown(entryId, listed);
  const filtered = connection !== undefined;

  React.useEffect(() => {
    if (entries !== undefined && entries.length > 0) coldOpenRendered();
  }, [entries]);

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
            <div className="swap-in" key={connection ?? everyone}>
              <Rows
                list={entries}
                opened={shown?.kind === "entry" ? shown.entry : undefined}
                openId={wide ? (entryId ?? null) : null}
              />
              {audit.hasNextPage && (
                <footer className="more">
                  <Button
                    className="btn"
                    pendingAnnouncement="Loading"
                    onClick={() => audit.fetchNextPage()}
                  >
                    <span className="btn-label">Load more</span>
                    <span className="btn-wait">
                      <Spinner />
                    </span>
                  </Button>
                </footer>
              )}
            </div>
          )}
        </div>
      </div>
      {wide ? shown !== null && <EntryPane shown={shown} /> : <EntrySheet shown={shown} />}
    </div>
  );
};
