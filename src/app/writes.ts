import { MutationObserver, type QueryClient, useMutationState } from "@tanstack/react-query";
import { toast } from "@ui-sdk/react/toast";
import { useSyncExternalStore } from "react";
import { call, failureOf } from "./api.ts";
import { type Connection, connectionsQuery } from "./queries.ts";

class Dropped extends Error {}

type Ticket = { readonly id: string; readonly order: number; readonly epoch: number };

type GrantChoice = {
  readonly ticket: Ticket;
  readonly capability: string;
  readonly allowed: boolean;
};

let lastOrder = 0;
const latestOrder = new Map<string, number>();
const epochs = new Map<string, number>();
const reloading = new Set<string>();
const listeners = new Set<() => void>();

const refusalsRetryCannotFix = new Set(["connection_revoked", "connection_not_found"]);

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

const grantKey = (id: string) => ["grant", id] as const;

const confirm = (client: QueryClient, ticket: Ticket, connection: Connection) => {
  if (!isLatest(ticket)) return;
  client.setQueryData(connectionsQuery.queryKey, (list) =>
    list?.map((item) => (item.id === connection.id ? connection : item)),
  );
  void client.refetchQueries({ queryKey: connectionsQuery.queryKey, fetchStatus: "fetching" });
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
    await client.refetchQueries({ queryKey: connectionsQuery.queryKey });
  } finally {
    reloading.delete(id);
    notify();
  }
};

const failed = async (
  client: QueryClient,
  ticket: Ticket,
  error: unknown,
  message: string,
  retry: () => void,
) => {
  if (error instanceof Dropped) return;
  if (outcomeUnknown(error)) return reload(client, ticket.id);
  if (!isLatest(ticket)) return;
  const failure = failureOf(error);
  if (failure.kind === "refused") {
    toast.error(message, {
      duration: 6000,
      ...(refusalsRetryCannotFix.has(failure.code)
        ? {}
        : { action: { label: "Try again", onAction: retry } }),
    });
  }
  await client.invalidateQueries({ queryKey: connectionsQuery.queryKey });
};

export const isAllowed = (connection: Connection, capability: string) =>
  connection.grants.some((grant) => grant.capability === capability && grant.mode === "allow");

export const setGrant = (client: QueryClient, id: string, capability: string, allowed: boolean) => {
  void new MutationObserver<Connection, unknown, GrantChoice>(client, {
    mutationKey: grantKey(id),
    scope: scopeOf(id),
    mutationFn: async (choice) => {
      guard(choice.ticket);
      return call((owner) =>
        choice.allowed
          ? owner.putGrant({
              params: { id, capability: choice.capability },
              payload: { mode: "allow" },
            })
          : owner.deleteGrant({ params: { id, capability: choice.capability } }),
      );
    },
    onSuccess: (connection, choice) => confirm(client, choice.ticket, connection),
    onError: (error, choice) =>
      failed(client, choice.ticket, error, "Couldn't save.", () =>
        setGrant(client, id, capability, allowed),
      ),
  })
    .mutate({ ticket: issue(id), capability, allowed })
    .catch(() => undefined);
};

export const revoke = (client: QueryClient, id: string) => {
  void new MutationObserver<Connection, unknown, Ticket>(client, {
    mutationKey: ["revoke", id],
    scope: scopeOf(id),
    mutationFn: async (ticket) => {
      guard(ticket);
      return call((owner) => owner.revoke({ params: { id } }));
    },
    onSuccess: (connection, ticket) => confirm(client, ticket, connection),
    onError: (error, ticket) =>
      failed(client, ticket, error, "Couldn't revoke.", () => revoke(client, id)),
  })
    .mutate(issue(id))
    .catch(() => undefined);
};

const subscribe = (listener: () => void) => {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
};

export const useGrantChoice = (id: string, capability: string) =>
  useMutationState({
    filters: { mutationKey: grantKey(id), status: "pending" },
    select: (mutation) => mutation.state.variables as GrantChoice,
  }).findLast((choice) => choice.capability === capability)?.allowed;

export const useWrites = (id: string) => {
  const revoking = useMutationState({
    filters: { mutationKey: ["revoke", id], status: "pending" },
  }).length;
  const locked = useSyncExternalStore(subscribe, () => reloading.has(id));
  return { revoking: revoking > 0, locked };
};
