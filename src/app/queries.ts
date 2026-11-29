import {
  infiniteQueryOptions,
  MutationCache,
  QueryCache,
  QueryClient,
  queryOptions,
  useQuery,
  useQueryClient,
} from "@tanstack/react-query";
import * as React from "react";
import type * as contract from "../core/owner-contract.ts";
import { call, failureOf, refusedWith } from "./api.ts";
import { reportFailure, reportSuccess } from "./failures.ts";

export type Connection = typeof contract.Connection.Type;
export type AuditEntry = typeof contract.AuditEntry.Type;
export type AuditPage = typeof contract.AuditPage.Type;
export type Capability = typeof contract.Capability.Type;
export type ConsentRequest = typeof contract.ConsentRequest.Type;

declare module "@tanstack/react-query" {
  interface Register {
    queryMeta: { readonly handles?: ReadonlyArray<string> };
    mutationMeta: { handlesRefusal?(code: string, variables: unknown): boolean };
  }
}

export const ownerRefusals: ReadonlySet<string> = new Set([
  "not_owner",
  "owner_locked",
  "setup_incomplete",
  "unavailable",
]);

export const makeQueryClient = () =>
  new QueryClient({
    defaultOptions: {
      queries: { retry: false, staleTime: 0, networkMode: "always", refetchOnWindowFocus: false },
      mutations: { retry: false, networkMode: "always" },
    },
    queryCache: new QueryCache({
      onSuccess: reportSuccess,
      onError: (error, query) => {
        const failure = failureOf(error);
        if (failure.kind === "refused" && query.meta?.handles?.includes(failure.code)) return;
        reportFailure(failure, "everything");
      },
    }),
    mutationCache: new MutationCache({
      onSuccess: reportSuccess,
      onError: (error, variables, _context, mutation) => {
        const failure = failureOf(error);
        const blocks =
          failure.kind === "refused" &&
          ownerRefusals.has(failure.code) &&
          mutation.meta?.handlesRefusal?.(failure.code, variables) !== true;
        reportFailure(failure, blocks ? "everything" : "session-only");
      },
    }),
  });

export const readAgainOnReturn = (client: QueryClient) =>
  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState === "visible") void client.refetchQueries({ type: "active" });
  });

export const capabilitiesQuery = queryOptions({
  queryKey: ["capabilities"],
  queryFn: ({ signal }) => call((owner) => owner.capabilities(), { signal }),
  staleTime: Number.POSITIVE_INFINITY,
});

export const useCapabilityTitle = () => {
  const catalog = useQuery(capabilitiesQuery).data;
  return (id: string | null) =>
    id === null ? null : (catalog?.find((capability) => capability.id === id)?.title ?? id);
};

export const connectionsQuery = queryOptions({
  queryKey: ["connections"],
  queryFn: ({ signal }) => call((owner) => owner.connections(), { signal }),
});

export const useConnectionsReadOnView = (showing?: string) => {
  const client = useQueryClient();
  const query = useQuery({ ...connectionsQuery, refetchOnMount: false });
  React.useEffect(() => {
    const cached = client.getQueryData(connectionsQuery.queryKey);
    if (cached === undefined) return;
    if (showing !== undefined && !cached.some((connection) => connection.id === showing)) return;
    void client.refetchQueries({ queryKey: connectionsQuery.queryKey, exact: true });
  }, [client, showing]);
  return query;
};

export const auditQuery = (connection: string | undefined) =>
  infiniteQueryOptions({
    queryKey: ["audit", connection ?? null],
    queryFn: ({ pageParam, signal }) =>
      call(
        (owner) =>
          owner.audit({
            query: {
              ...(connection === undefined ? {} : { connection }),
              ...(pageParam === null ? {} : { cursor: pageParam }),
            },
          }),
        { signal },
      ),
    initialPageParam: null as string | null,
    getNextPageParam: (page) => page.nextCursor,
  });

export const listedEntry = (client: QueryClient, connection: string | undefined, id: string) =>
  client
    .getQueryData(auditQuery(connection).queryKey)
    ?.pages.flatMap((page) => page.entries)
    .find((entry) => entry.id === id);

export const auditEntryQuery = (id: string) =>
  queryOptions({
    queryKey: ["auditEntry", id],
    queryFn: ({ signal }) => call((owner) => owner.auditEntry({ params: { id } }), { signal }),
    meta: { handles: ["audit_entry_not_found"] },
  });

export const notificationQuery = (id: string) =>
  queryOptions({
    queryKey: ["notification", id],
    queryFn: ({ signal }) =>
      call((owner) => owner.notification({ params: { id } }), { signal }).catch(
        (error: unknown) => {
          if (refusedWith(error, "notification_not_found")) return null;
          throw error;
        },
      ),
  });

export const pushKeyQuery = queryOptions({
  queryKey: ["pushKey"],
  queryFn: ({ signal }) => call((owner) => owner.pushKey(), { signal }),
  staleTime: Number.POSITIVE_INFINITY,
});

export const consentQuery = (requestId: string) =>
  queryOptions({
    queryKey: ["consent", requestId],
    queryFn: ({ signal }) =>
      call((owner) => owner.consent({ params: { id: requestId } }), { signal }),
    gcTime: 0,
    meta: { handles: ["consent_not_found"] },
  });
