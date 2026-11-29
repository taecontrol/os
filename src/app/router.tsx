import type { QueryClient } from "@tanstack/react-query";
import {
  createRootRouteWithContext,
  createRoute,
  createRouter,
  type ParsedLocation,
} from "@tanstack/react-router";
import { ConnectionScreen, ConnectionsScreen } from "./connections.tsx";
import { ConsentRefusedScreen, ConsentScreen, refusalReasons } from "./consent.tsx";
import { InboxScreen } from "./inbox.tsx";
import {
  auditEntryQuery,
  auditQuery,
  capabilitiesQuery,
  connectionsQuery,
  listedEntry,
} from "./queries.ts";
import { AppShell, NotFoundScreen, Root, tabOf } from "./shell.tsx";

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

const inboxListRoute = createRoute({ getParentRoute: () => inboxRoute, path: "/" });

const inboxEntryRoute = createRoute({
  getParentRoute: () => inboxRoute,
  path: "/inbox/$entryId",
  loaderDeps: ({ search }) => ({ connection: search.connection }),
  loader: ({ context: { queryClient }, params, deps }) => {
    if (listedEntry(queryClient, deps.connection, params.entryId) !== undefined) return;
    preload(queryClient.ensureQueryData(auditEntryQuery(params.entryId)));
  },
});

const connectionsRoute = createRoute({
  getParentRoute: () => appRoute,
  path: "/connections",
  component: ConnectionsScreen,
});

const connectionRoute = createRoute({
  getParentRoute: () => appRoute,
  path: "/connections/$id",
  component: ConnectionScreen,
  remountDeps: ({ params }) => params,
  loader: ({ context: { queryClient }, params }) => {
    const listed = queryClient.getQueryData(connectionsQuery.queryKey);
    if (listed?.some((connection) => connection.id === params.id) === true) return;
    preload(queryClient.refetchQueries({ queryKey: connectionsQuery.queryKey, exact: true }));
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
  ]),
  consentRefusedRoute,
  consentRoute,
]);

const depthOf = (pathname: string) => (pathname.startsWith("/connections/") ? 1 : 0);

const motionBetween = (from: ParsedLocation | undefined, to: ParsedLocation) => {
  if (from === undefined) return false;
  const [fromTab, toTab] = [tabOf(from.pathname), tabOf(to.pathname)];
  if (fromTab === null || toTab === null) return false;
  if (fromTab !== toTab) return ["tab"];
  const [fromDepth, toDepth] = [depthOf(from.pathname), depthOf(to.pathname)];
  if (toDepth > fromDepth) return ["forward"];
  if (toDepth < fromDepth) return ["back"];
  if (toDepth === 1 && from.pathname !== to.pathname) return ["tab"];
  return false;
};

export const makeRouter = (queryClient: QueryClient) =>
  createRouter({
    routeTree,
    context: { queryClient },
    defaultPreload: "intent",
    defaultPreloadStaleTime: 0,
    defaultViewTransition: {
      types: ({ fromLocation, toLocation }) => motionBetween(fromLocation, toLocation),
    },
  });

declare module "@tanstack/react-router" {
  interface Register {
    router: ReturnType<typeof makeRouter>;
  }
}
