import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Link, useLocation, useParams } from "@tanstack/react-router";
import {
  AlertDialog,
  AlertDialogBackdrop,
  AlertDialogClose,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogTitle,
  AlertDialogTrigger,
} from "@ui-sdk/react/alert-dialog";
import { Button } from "@ui-sdk/react/button";
import { Switch, SwitchThumb } from "@ui-sdk/react/switch";
import * as React from "react";
import { useBlocking } from "./failures.ts";
import { calendarDay, exact, relative, statusLine } from "./format.ts";
import { ArrowLeftIcon, ChevronIcon, Spinner, StatusMark } from "./icons.tsx";
import {
  type Capability,
  capabilitiesQuery,
  type Connection,
  useCapabilityTitle,
  useConnectionsReadOnView,
} from "./queries.ts";
import { tapped, destinationRendered } from "./timing.ts";
import { isAllowed, revoke, setGrant, useWrite } from "./writes.ts";

declare module "@tanstack/react-router" {
  interface HistoryState {
    back?: { readonly entryId: string; readonly search: { readonly connection?: string } };
  }
}

const statusWord = { active: "Active", expired: "Expired", revoked: "Revoked" } as const;

const usePermissionLine = (connection: Connection) => {
  const title = useCapabilityTitle();
  const allowed = connection.grants.filter((grant) => grant.mode === "allow");
  if (allowed.length === 0) return null;
  const titles = allowed.map((grant) => title(grant.capability)).join(", ");
  return connection.status === "active" ? titles : `${titles}, not in effect`;
};

const ConnectionRow = ({ connection }: { connection: Connection }) => {
  const permissions = usePermissionLine(connection);
  return (
    <Link
      className="row crow"
      to="/connections/$id"
      params={{ id: connection.id }}
      data-status={connection.status}
      onClick={(event) => tapped(event, `/connections/${connection.id}`)}
    >
      <StatusMark status={connection.status} />
      <span className="row-name">{connection.name}</span>
      <span className="row-what">
        <span className="crow-status">{statusLine(connection)}</span>
        <span className="crow-grant" data-none={permissions === null ? "" : undefined}>
          {permissions ?? "No permissions"}
        </span>
      </span>
      <span className="row-go">
        <ChevronIcon size={16} />
      </span>
    </Link>
  );
};

export const ConnectionsScreen = () => {
  const connections = useConnectionsReadOnView().data;
  const listed = connections?.filter((connection) => connection.status !== "revoked");
  return (
    <div className="scroll">
      <div className="page">
        <header className="head">
          <h1>Connections</h1>
        </header>
        {listed === undefined ? (
          <div className="panel rows loading" aria-busy="true" />
        ) : listed.length === 0 ? (
          <div className="panel empty">
            <p className="empty-title">No connections yet</p>
            <p className="muted">One appears here when an agent's app connects to OS.</p>
          </div>
        ) : (
          <div className="panel rows">
            {listed.map((connection) => (
              <ConnectionRow key={connection.id} connection={connection} />
            ))}
          </div>
        )}
      </div>
    </div>
  );
};

const permissionNote = (connection: Connection) => {
  if (connection.status === "revoked") return "Revoked, so this can't change.";
  if (connection.status === "expired") return "Not in effect while the connection is expired.";
  return null;
};

const PermissionRow = ({
  connection,
  capability,
}: {
  connection: Connection;
  capability: Capability;
}) => {
  const client = useQueryClient();
  const { locked, pending } = useWrite(connection.id);
  const granting = pending?.kind === "grant" && pending.capability === capability.id;
  const allowed = granting ? pending.allowed : isAllowed(connection, capability.id);
  const note = permissionNote(connection);
  return (
    <div className="setting">
      <label className="setting-main">
        <span className="setting-text">
          <span className="setting-title">{capability.title}</span>
          <span className="muted">{capability.description}</span>
        </span>
        <Switch
          checked={allowed}
          disabled={connection.status === "revoked" || locked}
          aria-busy={granting}
          onCheckedChange={(next) => setGrant(client, connection.id, capability.id, next)}
        >
          <SwitchThumb>{granting && <Spinner />}</SwitchThumb>
        </Switch>
      </label>
      <span className="sr-only" role="status">
        {granting ? "Saving" : ""}
      </span>
      {note !== null && <p className="setting-note">{note}</p>}
    </div>
  );
};

const When = ({ ms }: { ms: number }) => {
  const [precise, setPrecise] = React.useState(false);
  return (
    <Button
      className="when"
      aria-label="Switch between relative and exact time"
      onClick={() => setPrecise(!precise)}
    >
      {precise ? exact(ms) : relative(ms)}
    </Button>
  );
};

const Detail = ({ label, children }: { label: string; children: React.ReactNode }) => (
  <div className="fact">
    <dt>{label}</dt>
    <dd>{children}</dd>
  </div>
);

const RevokeAction = ({ connection }: { connection: Connection }) => {
  const client = useQueryClient();
  const { locked, pending } = useWrite(connection.id);
  const revoking = pending?.kind === "revoke";
  return (
    <AlertDialog>
      <AlertDialogTrigger
        className="btn danger"
        disabled={locked}
        data-busy={revoking ? "" : undefined}
        aria-busy={revoking}
      >
        <span className="btn-label">Revoke</span>
        <span className="btn-wait">
          <Spinner />
        </span>
      </AlertDialogTrigger>
      <AlertDialogBackdrop />
      <AlertDialogContent className="confirm">
        <AlertDialogTitle>Revoke this connection?</AlertDialogTitle>
        <AlertDialogDescription>
          {connection.name} stops working now. This can't be undone.
        </AlertDialogDescription>
        <div className="confirm-actions">
          <AlertDialogClose className="btn">Keep it</AlertDialogClose>
          <AlertDialogClose
            className="btn danger solid"
            value="confirm"
            disabled={locked}
            onClick={() => revoke(client, connection.id)}
          >
            Revoke
          </AlertDialogClose>
        </div>
      </AlertDialogContent>
    </AlertDialog>
  );
};

const Back = ({ connection }: { connection: Connection | undefined }) => {
  const state = useLocation({ select: (location) => location.state });
  const link =
    state.back !== undefined ? (
      <Link
        to="/inbox/$entryId"
        params={{ entryId: state.back.entryId }}
        search={state.back.search}
      />
    ) : (
      <Link to={connection?.status === "revoked" ? "/" : "/connections"} />
    );
  const label =
    state.back !== undefined || connection?.status === "revoked" ? "Inbox" : "Connections";
  return (
    <Button className="btn ghost back" render={link}>
      <ArrowLeftIcon size={16} />
      {label}
    </Button>
  );
};

const ConnectionPage = ({ connection }: { connection: Connection }) => {
  const catalog = useQuery(capabilitiesQuery).data;
  const revoked = connection.status === "revoked";
  const blocked = useBlocking() !== null;
  React.useEffect(() => destinationRendered(`/connections/${connection.id}`), [connection.id]);
  return (
    <>
      <header className="head tall">
        <div className="head-text">
          <h1 className="name">{connection.name}</h1>
          <p className="status" data-status={connection.status}>
            <StatusMark status={connection.status} size={16} />
            {statusWord[connection.status]}
            {connection.status === "expired" && ". The agent must connect again from its app."}
          </p>
        </div>
        <Button className="btn" render={<Link to="/" search={{ connection: connection.id }} />}>
          Activity
        </Button>
      </header>

      <div className="columns">
        <div className="column">
          <section className="panel">
            <h2 className="panel-label">Permissions</h2>
            {catalog === undefined ? (
              <div className="setting" aria-busy="true">
                <div className="setting-main" />
              </div>
            ) : (
              catalog.map((capability) => (
                <PermissionRow
                  key={capability.id}
                  connection={connection}
                  capability={capability}
                />
              ))
            )}
          </section>

          {!revoked && !blocked && (
            <section className="panel">
              <div className="action">
                <span className="setting-text">
                  <span className="setting-title">Revoke connection</span>
                  <span className="muted">It stops for good.</span>
                </span>
                <RevokeAction connection={connection} />
              </div>
            </section>
          )}
        </div>

        <dl className="panel facts">
          <Detail label={connection.status === "expired" ? "Expired" : "Expires"}>
            {calendarDay(connection.expiresAt)}
          </Detail>
          <Detail label="Last used">
            {connection.lastUsedAt === null ? "Never" : <When ms={connection.lastUsedAt} />}
          </Detail>
          {connection.revokedAt !== null && (
            <Detail label="Revoked">{calendarDay(connection.revokedAt)}</Detail>
          )}
        </dl>
      </div>
    </>
  );
};

const ConnectionFrame = ({
  connection,
  children,
}: {
  connection: Connection | undefined;
  children: React.ReactNode;
}) => (
  <div className="scroll">
    <div className="page">
      <Back connection={connection} />
      {children}
    </div>
  </div>
);

const loadingPanel = <div className="panel loading" aria-busy="true" />;

export const ConnectionPending = () => (
  <ConnectionFrame connection={undefined}>{loadingPanel}</ConnectionFrame>
);

export const ConnectionScreen = () => {
  const { id } = useParams({ from: "/app/connections/$id" });
  const query = useConnectionsReadOnView(id);
  const connection = query.data?.find((item) => item.id === id);
  const gone = connection === undefined && query.isSuccess && !query.isFetching;
  return (
    <ConnectionFrame connection={connection}>
      {gone ? (
        <div className="panel empty">
          <p className="empty-title">This connection no longer exists</p>
          <p className="muted">It may have been removed when OS was reset.</p>
        </div>
      ) : connection !== undefined ? (
        <ConnectionPage key={connection.id} connection={connection} />
      ) : (
        loadingPanel
      )}
    </ConnectionFrame>
  );
};
