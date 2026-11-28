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
import { calendarDay, exact, relative } from "./format.ts";
import { ArrowLeftIcon, ChevronIcon, Spinner, StatusMark } from "./icons.tsx";
import {
  type Capability,
  capabilitiesQuery,
  type Connection,
  connectionsQuery,
} from "./queries.ts";
import { tapped, destinationRendered } from "./timing.ts";
import { isAllowed, revoke, setGrant, useGrantChoice, useWrites } from "./writes.ts";

declare module "@tanstack/react-router" {
  interface HistoryState {
    back?: string;
  }
}

const statusWord = { active: "Active", expired: "Expired", revoked: "Revoked" } as const;

const statusLine = (connection: Connection) => {
  if (connection.status === "expired") return `Expired ${calendarDay(connection.expiresAt)}`;
  return connection.lastUsedAt === null
    ? "Active · never used"
    : `Active · used ${relative(connection.lastUsedAt).replace("Yesterday", "yesterday")}`;
};

const permissionLine = (connection: Connection, catalog: ReadonlyArray<Capability>) => {
  const allowed = catalog.filter((capability) => isAllowed(connection, capability.id));
  if (allowed.length === 0) return null;
  const titles = allowed.map((capability) => capability.title).join(", ");
  return connection.status === "active" ? titles : `${titles}, not in effect`;
};

const ConnectionRow = ({
  connection,
  catalog,
}: {
  connection: Connection;
  catalog: ReadonlyArray<Capability>;
}) => {
  const permissions = permissionLine(connection, catalog);
  return (
    <Link
      className="row crow"
      to="/connections/$id"
      params={{ id: connection.id }}
      data-status={connection.status}
      onClick={tapped}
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
  const connections = useQuery(connectionsQuery).data;
  const catalog = useQuery(capabilitiesQuery).data ?? [];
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
              <ConnectionRow key={connection.id} connection={connection} catalog={catalog} />
            ))}
          </div>
        )}
      </div>
    </div>
  );
};

const permissionNote = (connection: Connection, allowed: boolean) => {
  if (connection.status === "revoked") return "Revoked, so this can't change.";
  if (connection.status === "expired" && allowed)
    return "Not in effect while the connection is expired.";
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
  const { locked } = useWrites(connection.id);
  const choice = useGrantChoice(connection.id, capability.id);
  const granting = choice !== undefined;
  const allowed = choice ?? isAllowed(connection, capability.id);
  const note = permissionNote(connection, allowed);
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
  const { revoking, locked } = useWrites(connection.id);
  return (
    <AlertDialog>
      <AlertDialogTrigger
        className="btn danger"
        disabled={revoking || locked}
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
            onClick={() => revoke(client, connection.id)}
          >
            Revoke
          </AlertDialogClose>
        </div>
      </AlertDialogContent>
    </AlertDialog>
  );
};

const backTarget = (state: { back?: string }, connection: Connection | undefined) => {
  if (state.back !== undefined) return { label: "Inbox", to: state.back };
  if (connection?.status === "revoked") return { label: "Inbox", to: "/" };
  return { label: "Connections", to: "/connections" };
};

const Back = ({ target }: { target: { label: string; to: string } }) => (
  <Button className="btn ghost back" render={<Link to={target.to} />}>
    <ArrowLeftIcon size={16} />
    {target.label}
  </Button>
);

const ConnectionPage = ({ connection }: { connection: Connection }) => {
  const catalog = useQuery(capabilitiesQuery).data ?? [];
  const revoked = connection.status === "revoked";
  React.useEffect(destinationRendered, []);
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
            {catalog.map((capability) => (
              <PermissionRow key={capability.id} connection={connection} capability={capability} />
            ))}
          </section>

          {!revoked && (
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

export const ConnectionScreen = () => {
  const { id } = useParams({ from: "/app/connections/$id" });
  const state = useLocation({ select: (location) => location.state });
  const connections = useQuery(connectionsQuery).data;
  const connection = connections?.find((item) => item.id === id);
  const gone = connections !== undefined && connection === undefined;
  return (
    <div className="scroll">
      <div className="page">
        <Back target={backTarget(state, connection)} />
        {gone ? (
          <div className="panel empty">
            <p className="empty-title">This connection no longer exists</p>
            <p className="muted">It may have been removed when OS was reset.</p>
          </div>
        ) : connection !== undefined ? (
          <ConnectionPage key={connection.id} connection={connection} />
        ) : (
          <div className="panel loading" aria-busy="true" />
        )}
      </div>
    </div>
  );
};
