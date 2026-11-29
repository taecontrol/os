import { type QueryClient, useIsMutating, useMutationState } from "@tanstack/react-query";
import { toast } from "@ui-sdk/react/toast";
import { call, type Failure, failureOf } from "./api.ts";
import { reportFailure } from "./failures.ts";
import { type Connection, connectionsQuery, ownerRefusals } from "./queries.ts";

type Write =
  | { readonly kind: "grant"; readonly capability: string; readonly allowed: boolean }
  | { readonly kind: "revoke" };

const writeKey = (id: string) => ["connection-write", id] as const;

const refusalsRetryCannotFix = new Set(["connection_revoked", "connection_not_found"]);

const outcomeUnknown = (failure: Failure) =>
  failure.kind === "unanswered" ||
  failure.kind === "unexpected" ||
  (failure.kind === "refused" && failure.code === "unavailable");

const readStartedNow = (client: QueryClient) =>
  new Promise<void>((resolve) => {
    const cache = client.getQueryCache();
    const find = () => cache.find({ queryKey: connectionsQuery.queryKey, exact: true });
    const before = find();
    const updatesBefore = before?.state.dataUpdateCount ?? 0;
    const landed = () => {
      const query = find();
      if (query === undefined) return false;
      return query.state.dataUpdateCount > (query === before ? updatesBefore : 0);
    };
    const unsubscribe = cache.subscribe(() => {
      if (!landed()) return;
      unsubscribe();
      resolve();
    });
    void client.refetchQueries({ queryKey: connectionsQuery.queryKey, exact: true });
  });

export const retriedConnection = (data: unknown): string | null =>
  typeof data === "object" && data !== null && "retries" in data && typeof data.retries === "string"
    ? data.retries
    : null;

const tell = (failure: Failure, message: string, id: string, retry: () => void) => {
  if (failure.kind === "signed-out") return reportFailure(failure, "everything");
  if (outcomeUnknown(failure)) {
    return toast.error("Couldn't confirm the change.", { duration: 6000 });
  }
  if (failure.kind !== "refused") return;
  if (ownerRefusals.has(failure.code)) return reportFailure(failure, "everything");
  toast.error(message, {
    duration: 6000,
    ...(refusalsRetryCannotFix.has(failure.code)
      ? {}
      : { action: { label: "Try again", onAction: retry }, data: { retries: id } }),
  });
};

const writing = (client: QueryClient, id: string) =>
  client.isMutating({ mutationKey: writeKey(id) }) > 0;

const send = (client: QueryClient, id: string, write: Write) => {
  if (writing(client, id)) return;
  const retry = () => send(client, id, write);
  const mutation = client.getMutationCache().build<void, never, Write, unknown>(client, {
    mutationKey: writeKey(id),
    mutationFn: async () => {
      try {
        await call((owner) => {
          if (write.kind === "revoke") return owner.revoke({ params: { id } });
          const params = { id, capability: write.capability };
          return write.allowed
            ? owner.putGrant({ params, payload: { mode: "allow" } })
            : owner.deleteGrant({ params });
        });
      } catch (error) {
        tell(
          failureOf(error),
          write.kind === "revoke" ? "Couldn't revoke." : "Couldn't save.",
          id,
          retry,
        );
      }
      await readStartedNow(client);
    },
  });
  void mutation.execute(write);
};

export const isAllowed = (connection: Connection, capability: string) =>
  connection.grants.some((grant) => grant.capability === capability && grant.mode === "allow");

export const setGrant = (client: QueryClient, id: string, capability: string, allowed: boolean) =>
  send(client, id, { kind: "grant", capability, allowed });

export const revoke = (client: QueryClient, id: string) => send(client, id, { kind: "revoke" });

export const useWrite = (id: string) => {
  const locked = useIsMutating({ mutationKey: writeKey(id) }) > 0;
  const pending = useMutationState({
    filters: { mutationKey: writeKey(id), status: "pending" },
    select: (mutation) => mutation.state.variables as Write,
  }).at(-1);
  return { locked, pending };
};
