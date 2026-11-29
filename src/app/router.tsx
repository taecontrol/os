import type { QueryClient } from "@tanstack/react-query";
import { createRootRouteWithContext, createRoute, createRouter } from "@tanstack/react-router";
import { notificationsSend } from "../core/capabilities.ts";
import { ConnectionPending, ConnectionScreen, ConnectionsScreen } from "./connections.tsx";
import { ConsentRefusedScreen, ConsentScreen, refusalReasons } from "./consent.tsx";
import { InboxScreen } from "./inbox.tsx";
import { SettingsScreen, supportsPush } from "./push-settings.tsx";
import {
  auditEntryQuery,
  auditQuery,
  capabilitiesQuery,
  connectionsQuery,
  listedEntry,
  notificationQuery,
  pushKeyQuery,
} from "./queries.ts";
import { AppShell, NotFoundScreen, Root } from "./shell.tsx";
import { coldOpenEnded } from "./timing.ts";

type Context = { readonly queryClient: QueryClient };

const preload = (loading: Promise<unknown>) => {
  loading.catch(() => undefined);
};

const rootRoute = createRootRouteWithContext<Context>()({
  component: Root,
  notFoundComponent: NotFoundScreen,
});

const appRoute = createRoute({
  getParentRoute: () => rootRoute,
  id: "app",
  component: AppShell,
  loader: ({ context: { queryClient } }) => {
    preload(queryClient.ensureQueryData(connectionsQuery));
    preload(queryClient.ensureQueryData(capabilitiesQuery));
  },
});

const inboxRoute = createRoute({
  getParentRoute: () => appRoute,
  id: "inbox",
  component: InboxScreen,
  validateSearch: (search: Record<string, unknown>): { connection?: string } =>
    typeof search.connection === "string" ? { connection: search.connection } : {},
  loaderDeps: ({ search }) => ({ connection: search.connection }),
  loader: ({ context: { queryClient }, deps }) => {
    preload(queryClient.ensureInfiniteQueryData(auditQuery(deps.connection)));
  },
});

const inboxListRoute = createRoute({
  getParentRoute: () => inboxRoute,
  path: "/",
  onLeave: coldOpenEnded,
});

const inboxEntryRoute = createRoute({
  getParentRoute: () => inboxRoute,
  path: "/inbox/$entryId",
  loaderDeps: ({ search }) => ({ connection: search.connection }),
  loader: ({ context: { queryClient }, params, deps }) => {
    const entry = listedEntry(queryClient, deps.connection, params.entryId);
    if (entry === undefined) preload(queryClient.ensureQueryData(auditEntryQuery(params.entryId)));
    if (entry?.capability === notificationsSend.id) {
      preload(queryClient.ensureQueryData(notificationQuery(params.entryId)));
    }
  },
});

const connectionsRoute = createRoute({
  getParentRoute: () => appRoute,
  path: "/connections",
  component: ConnectionsScreen,
});

const settingsRoute = createRoute({
  getParentRoute: () => appRoute,
  path: "/settings",
  component: SettingsScreen,
  preload: false,
  loader: ({ context: { queryClient } }) => {
    if (supportsPush()) preload(queryClient.ensureQueryData(pushKeyQuery));
  },
});

const connectionRoute = createRoute({
  getParentRoute: () => appRoute,
  path: "/connections/$id",
  component: ConnectionScreen,
  pendingComponent: ConnectionPending,
  pendingMs: 0,
  pendingMinMs: 0,
  remountDeps: ({ params }) => params,
  loader: ({ context: { queryClient }, params }) => {
    const listed = queryClient.getQueryData(connectionsQuery.queryKey);
    if (listed?.some((connection) => connection.id === params.id) === true) return;
    return queryClient.refetchQueries({ queryKey: connectionsQuery.queryKey, exact: true });
  },
});

const consentRefusedRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/consent/refused",
  component: ConsentRefusedScreen,
  validateSearch: (search: Record<string, unknown>) => ({
    reason: refusalReasons.find((reason) => reason === search.reason) ?? "invalid_request",
  }),
});

const consentRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/consent/$requestId",
  component: ConsentScreen,
});

const routeTree = rootRoute.addChildren([
  appRoute.addChildren([
    inboxRoute.addChildren([inboxListRoute, inboxEntryRoute]),
    connectionsRoute,
    connectionRoute,
    settingsRoute,
  ]),
  consentRefusedRoute,
  consentRoute,
]);

export const makeRouter = (queryClient: QueryClient) =>
  createRouter({
    routeTree,
    context: { queryClient },
    defaultPreload: "intent",
    defaultPreloadStaleTime: 0,
  });

declare module "@tanstack/react-router" {
  interface Register {
    router: ReturnType<typeof makeRouter>;
  }
}
