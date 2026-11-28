import {
  infiniteQueryOptions,
  MutationCache,
  QueryCache,
  QueryClient,
  queryOptions,
  useQuery,
} from "@tanstack/react-query";
import type * as contract from "../core/owner-contract.ts";
import { call, failureOf } from "./api.ts";
import { reportFailure, reportSuccess } from "./failures.ts";

export type Connection = typeof contract.Connection.Type;
export type AuditEntry = typeof contract.AuditEntry.Type;
export type AuditPage = typeof contract.AuditPage.Type;
export type Capability = typeof contract.Capability.Type;
export type ConsentRequest = typeof contract.ConsentRequest.Type;

declare module "@tanstack/react-query" {
  interface Register {
    queryMeta: { readonly handles?: ReadonlyArray<string> };
    mutationMeta: { readonly handlesRefusals?: boolean };
  }
}

const ownerRefusals = new Set(["not_owner", "owner_locked", "setup_incomplete", "unavailable"]);

export const makeQueryClient = () =>
  new QueryClient({
    defaultOptions: {
      queries: { retry: false, staleTime: 0, networkMode: "always" },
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
      onError: (error, _variables, _context, mutation) => {
        const failure = failureOf(error);
        const blocks =
          !mutation.meta?.handlesRefusals &&
          failure.kind === "refused" &&
          ownerRefusals.has(failure.code);
        reportFailure(failure, blocks ? "everything" : "session-only");
      },
    }),
  });

export const capabilitiesQuery = queryOptions({
  queryKey: ["capabilities"],
  queryFn: ({ signal }) => call((owner) => owner.capabilities(), { signal }),
  staleTime: Number.POSITIVE_INFINITY,
  refetchOnWindowFocus: "always",
});

export const useCapabilityTitle = () => {
  const catalog = useQuery(capabilitiesQuery).data;
  return (id: string | null) =>
    id === null ? null : (catalog?.find((capability) => capability.id === id)?.title ?? id);
};

export const connectionsKey = ["connections"] as const;

export const connectionsQuery = queryOptions({
  queryKey: connectionsKey,
  queryFn: ({ signal }) => call((owner) => owner.connections(), { signal }),
});

export const connectionKey = (id: string) => ["connection", id] as const;

export const connectionQuery = (client: QueryClient, id: string) =>
  queryOptions({
    queryKey: connectionKey(id),
    queryFn: ({ signal }) => call((owner) => owner.connection({ params: { id } }), { signal }),
    initialData: () =>
      client.getQueryData(connectionsQuery.queryKey)?.find((item) => item.id === id),
    initialDataUpdatedAt: () => client.getQueryState(connectionsQuery.queryKey)?.dataUpdatedAt,
    meta: { handles: ["connection_not_found"] },
  });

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

const loadedEntry = (client: QueryClient, id: string) => {
  for (const [, data] of client.getQueriesData<{ pages: ReadonlyArray<AuditPage> }>({
    queryKey: ["audit"],
  })) {
    for (const page of data?.pages ?? []) {
      const entry = page.entries.find((item) => item.id === id);
      if (entry !== undefined) return entry;
    }
  }
  return undefined;
};

export const auditEntryQuery = (client: QueryClient, id: string) =>
  queryOptions({
    queryKey: ["auditEntry", id],
    queryFn: ({ signal }) => call((owner) => owner.auditEntry({ params: { id } }), { signal }),
    initialData: () => loadedEntry(client, id),
    meta: { handles: ["audit_entry_not_found"] },
  });

export const consentQuery = (requestId: string) =>
  queryOptions({
    queryKey: ["consent", requestId],
    queryFn: ({ signal }) =>
      call((owner) => owner.consent({ params: { id: requestId } }), { signal }),
    gcTime: 0,
    refetchOnWindowFocus: false,
    meta: { handles: ["consent_not_found"] },
  });
