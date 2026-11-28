import { MutationObserver, type QueryClient, useMutationState } from "@tanstack/react-query";
import { toast } from "@ui-sdk/react/toast";
import { useSyncExternalStore } from "react";
import { call, failureOf } from "./api.ts";
import { type Connection, connectionKey, connectionsKey, connectionsQuery } from "./queries.ts";

class Dropped extends Error {}

type Ticket = { readonly id: string; readonly order: number; readonly epoch: number };

let lastOrder = 0;
const latestOrder = new Map<string, number>();
const epochs = new Map<string, number>();
const reloading = new Set<string>();
const listeners = new Set<() => void>();

const notify = () => {
  for (const listener of listeners) listener();
};

const issue = (id: string): Ticket => {
  lastOrder += 1;
  latestOrder.set(id, lastOrder);
  return { id, order: lastOrder, epoch: epochs.get(id) ?? 0 };
};

const isLatest = (ticket: Ticket) => latestOrder.get(ticket.id) === ticket.order;

const guard = (ticket: Ticket) => {
  if ((epochs.get(ticket.id) ?? 0) !== ticket.epoch) throw new Dropped();
};

const scopeOf = (id: string) => ({ id: `connection:${id}` });

const settle = async (client: QueryClient, id: string) => {
  await client.cancelQueries({ queryKey: connectionKey(id) });
  await client.cancelQueries({ queryKey: connectionsKey });
};

const show = (client: QueryClient, connection: Connection) => {
  client.setQueryData(connectionKey(connection.id), connection);
  client.setQueryData(connectionsQuery.queryKey, (list) =>
    list?.map((item) => (item.id === connection.id ? connection : item)),
  );
};

const outcomeUnknown = (error: unknown) => {
  const { kind } = failureOf(error);
  return kind === "unanswered" || kind === "unexpected";
};

const reload = async (client: QueryClient, id: string) => {
  epochs.set(id, (epochs.get(id) ?? 0) + 1);
  reloading.add(id);
  notify();
  toast.error("Couldn't confirm the change.", { duration: 6000 });
  try {
    await Promise.all([
      client.refetchQueries({ queryKey: connectionKey(id) }),
      client.refetchQueries({ queryKey: connectionsKey }),
    ]);
  } finally {
    reloading.delete(id);
    notify();
  }
};

const failed = async (
  client: QueryClient,
  ticket: Ticket,
  error: unknown,
  rollback: Connection | undefined,
  message: string,
  retry: () => void,
) => {
  if (error instanceof Dropped) return;
  if (outcomeUnknown(error)) return reload(client, ticket.id);
  if (!isLatest(ticket)) return;
  if (rollback !== undefined) show(client, rollback);
  if (failureOf(error).kind === "refused") {
    toast.error(message, { duration: 6000, action: { label: "Try again", onAction: retry } });
  }
  await client.invalidateQueries({ queryKey: connectionKey(ticket.id) });
};

const withGrant = (connection: Connection, capability: string, allowed: boolean): Connection => ({
  ...connection,
  grants: [
    ...connection.grants.filter((grant) => grant.capability !== capability),
    ...(allowed ? [{ capability, mode: "allow" as const }] : []),
  ],
});

export const isAllowed = (connection: Connection, capability: string) =>
  connection.grants.some((grant) => grant.capability === capability && grant.mode === "allow");

export const setGrant = (client: QueryClient, id: string, capability: string, allowed: boolean) => {
  const ticket = issue(id);
  void new MutationObserver<Connection, unknown, Ticket, Connection | undefined>(client, {
    mutationKey: ["grant", id],
    scope: scopeOf(id),
    mutationFn: async () => {
      guard(ticket);
      return call((owner) =>
        allowed
          ? owner.putGrant({ params: { id, capability }, payload: { mode: "allow" } })
          : owner.deleteGrant({ params: { id, capability } }),
      );
    },
    onMutate: async () => {
      await settle(client, id);
      const before = client.getQueryData<Connection>(connectionKey(id));
      if (before !== undefined) show(client, withGrant(before, capability, allowed));
      return before;
    },
    onSuccess: async (connection) => {
      if (!isLatest(ticket)) return;
      await settle(client, id);
      show(client, connection);
    },
    onError: (error, _ticket, before) =>
      failed(client, ticket, error, before, "Couldn't save.", () =>
        setGrant(client, id, capability, allowed),
      ),
  })
    .mutate(ticket)
    .catch(() => undefined);
};

export const revoke = (client: QueryClient, id: string) => {
  const ticket = issue(id);
  void new MutationObserver<Connection, unknown, Ticket>(client, {
    mutationKey: ["revoke", id],
    scope: scopeOf(id),
    mutationFn: async () => {
      guard(ticket);
      return call((owner) => owner.revoke({ params: { id } }));
    },
    onSuccess: async (connection) => {
      if (!isLatest(ticket)) return;
      await settle(client, id);
      show(client, connection);
    },
    onError: (error) =>
      failed(client, ticket, error, undefined, "Couldn't revoke.", () => revoke(client, id)),
  })
    .mutate(ticket)
    .catch(() => undefined);
};

const subscribe = (listener: () => void) => {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
};

export const useWrites = (id: string) => {
  const granting = useMutationState({
    filters: { mutationKey: ["grant", id], status: "pending" },
  }).length;
  const revoking = useMutationState({
    filters: { mutationKey: ["revoke", id], status: "pending" },
  }).length;
  const locked = useSyncExternalStore(subscribe, () => reloading.has(id));
  return { granting: granting > 0, revoking: revoking > 0, locked };
};
