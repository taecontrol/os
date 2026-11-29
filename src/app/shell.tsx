import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Link, Outlet, useLocation } from "@tanstack/react-router";
import { Button } from "@ui-sdk/react/button";
import { Toast, ToastAction, ToastClose, ToastRegion, ToastTitle } from "@ui-sdk/react/toast";
import * as React from "react";
import { type Blocking, retryBlocked, useBlocking } from "./failures.ts";
import { statusLine } from "./format.ts";
import { CloseIcon, InboxIcon, LinkIcon, SlidersIcon, Spinner } from "./icons.tsx";
import {
  pushSyncRetry,
  pushToggleRetry,
  syncPush,
  usePushAtStart,
  usePushTogglePending,
} from "./push-settings.tsx";
import { connectionsQuery } from "./queries.ts";
import { retriedConnection, useWrite } from "./writes.ts";

type Tab = "inbox" | "connections" | "settings";

const tabOf = (pathname: string): Tab | null => {
  if (pathname === "/" || pathname.startsWith("/inbox/")) return "inbox";
  if (pathname === "/connections" || pathname.startsWith("/connections/")) return "connections";
  if (pathname === "/settings") return "settings";
  return null;
};

const depthOf = (pathname: string) => (pathname.startsWith("/connections/") ? 1 : 0);

type Motion = "tab" | "forward" | "back";

const motionBetween = (from: string, to: string): Motion | null => {
  const [fromTab, toTab] = [tabOf(from), tabOf(to)];
  if (fromTab === null || toTab === null) return null;
  if (fromTab !== toTab) return "tab";
  const [fromDepth, toDepth] = [depthOf(from), depthOf(to)];
  if (toDepth > fromDepth) return "forward";
  if (toDepth < fromDepth) return "back";
  if (toDepth === 1 && from !== to) return "tab";
  return null;
};

const entrance = (motion: Motion, shift: string): Keyframe => {
  switch (motion) {
    case "tab":
      return { transform: "translateY(6px)" };
    case "forward":
      return { transform: `translateX(${shift})` };
    case "back":
      return { transform: `translateX(calc(${shift} * -1))` };
  }
};

const usePageMotion = () => {
  const page = React.useRef<HTMLElement>(null);
  const pathname = useLocation({ select: (location) => location.pathname });
  const previous = React.useRef(pathname);
  React.useLayoutEffect(() => {
    const motion = motionBetween(previous.current, pathname);
    previous.current = pathname;
    const element = page.current;
    if (motion === null || element === null) return;
    if (window.matchMedia("(prefers-reduced-motion: reduce)").matches) return;
    const style = getComputedStyle(element);
    const animation = element.animate(
      [entrance(motion, style.getPropertyValue("--shift").trim()), {}],
      {
        duration: 340,
        easing: style.getPropertyValue("--ease").trim(),
      },
    );
    return () => animation.cancel();
  }, [pathname]);
  return page;
};

const wideQuery = "(min-width: 900px)";

export const useWide = () =>
  React.useSyncExternalStore(
    (listener) => {
      const media = window.matchMedia(wideQuery);
      media.addEventListener("change", listener);
      return () => media.removeEventListener("change", listener);
    },
    () => window.matchMedia(wideQuery).matches,
  );

export const Brand = () => (
  <span className="brand" aria-hidden="true">
    OS
  </span>
);

const ownerCopy: Record<string, { readonly title: string; readonly body: string }> = {
  not_owner: {
    title: "This account isn't the owner",
    body: "You signed in with an email that isn't this installation's owner.",
  },
  owner_locked: {
    title: "OS is locked",
    body: "The owner email changed. Restore OWNER_EMAIL or reset the owner to open OS again.",
  },
  unavailable: {
    title: "OS did not answer",
    body: "OS couldn't reach its storage. Try again in a moment.",
  },
};

const blockingCopy = (blocking: Blocking): { readonly title: string; readonly body: string } => {
  switch (blocking.kind) {
    case "signing-in":
      return {
        title: "Signing you in",
        body: "OS will reload after the notification setting finishes updating.",
      };
    case "sign-in-failed":
      return {
        title: "Couldn't sign you in",
        body: "OS reloaded once to sign you in, and the sign-in still failed.",
      };
    case "unanswered":
      return {
        title: "OS can't be reached",
        body: "Check your connection to the internet.",
      };
    case "unexpected":
      return {
        title: "Something went wrong",
        body:
          blocking.status === 0
            ? "OS answered in a way this app doesn't understand."
            : `OS answered with status ${blocking.status}.`,
      };
    case "refused":
      if (blocking.code === "setup_incomplete") {
        return {
          title: "OS isn't set up",
          body: `These settings are missing or invalid: ${blocking.missing.join(", ")}.`,
        };
      }
      return (
        ownerCopy[blocking.code] ?? {
          title: "Something went wrong",
          body: `OS refused the request (${blocking.code}).`,
        }
      );
  }
};

const BlockingScreen = ({ blocking }: { blocking: Blocking }) => {
  const queryClient = useQueryClient();
  const { title, body } = blockingCopy(blocking);
  const retry = () =>
    retryBlocked(async () => {
      await Promise.all([queryClient.invalidateQueries(), syncPush(queryClient, "retry")]);
    });
  return (
    <main className="wall">
      <Brand />
      <h1>{title}</h1>
      <p className="muted">{body}</p>
      {blocking.kind !== "signing-in" && (
        <Button className="btn solid" pendingAnnouncement="Trying again" onClick={retry}>
          <span className="btn-label">Try again</span>
          <span className="btn-wait">
            <Spinner />
          </span>
        </Button>
      )}
    </main>
  );
};

const RetryAction = ({ connection }: { connection: string }) => {
  const { locked } = useWrite(connection);
  return (
    <ToastAction
      className="btn ghost toast-action"
      disabled={locked}
      data-disabled={locked ? "" : undefined}
    />
  );
};

const PushToggleAction = () => {
  const pending = usePushTogglePending();
  return (
    <ToastAction
      className="btn ghost toast-action"
      disabled={pending}
      aria-busy={pending || undefined}
      data-disabled={pending ? "" : undefined}
    />
  );
};

export const Root = () => {
  usePushAtStart();
  const blocking = useBlocking();
  const wide = useWide();
  return (
    <div className="frame">
      {blocking !== null && <BlockingScreen blocking={blocking} />}
      <div className="frame-body" hidden={blocking !== null}>
        <Outlet />
      </div>
      <ToastRegion side="bottom" align={wide ? "end" : "center"}>
        {(item) => {
          const retried = retriedConnection(item.data);
          const saveRetriedByScreen = blocking !== null && item.data === pushSyncRetry;
          return (
            <Toast className="toast">
              <span className="toast-mark" aria-hidden="true">
                !
              </span>
              <ToastTitle className="toast-text" />
              {item.data === pushToggleRetry ? (
                <PushToggleAction />
              ) : retried !== null ? (
                <RetryAction connection={retried} />
              ) : (
                !saveRetriedByScreen && <ToastAction className="btn ghost toast-action" />
              )}
              {item.dismissible !== false && (
                <ToastClose className="btn icon ghost" aria-label="Dismiss">
                  <CloseIcon size={16} />
                </ToastClose>
              )}
            </Toast>
          );
        }}
      </ToastRegion>
    </div>
  );
};

const tabs = [
  { tab: "inbox", label: "Inbox", to: "/", icon: <InboxIcon size={20} /> },
  { tab: "connections", label: "Connections", to: "/connections", icon: <LinkIcon size={20} /> },
  { tab: "settings", label: "Settings", to: "/settings", icon: <SlidersIcon size={20} /> },
] as const;

const Nav = () => {
  const pathname = useLocation({ select: (location) => location.pathname });
  const active = tabOf(pathname);
  const connections = useQuery(connectionsQuery).data?.filter((item) => item.status !== "revoked");
  return (
    <nav className="nav" aria-label="Main">
      <Brand />
      {tabs.map((item) => (
        <React.Fragment key={item.tab}>
          <Link
            to={item.to}
            className="nav-item"
            aria-current={item.tab === active ? "page" : undefined}
          >
            <span className="nav-content">
              {item.icon}
              <span className="nav-label">{item.label}</span>
            </span>
          </Link>
          {item.tab === "connections" && connections !== undefined && connections.length > 0 && (
            <ul className="nav-sub">
              {connections.map((connection) => (
                <li key={connection.id}>
                  <Link
                    to="/connections/$id"
                    params={{ id: connection.id }}
                    className="nav-sub-item"
                    data-status={connection.status}
                    aria-current={pathname === `/connections/${connection.id}` ? "true" : undefined}
                  >
                    <span className="nav-sub-name">{connection.name}</span>
                    <span className="nav-sub-status">{statusLine(connection)}</span>
                  </Link>
                </li>
              ))}
            </ul>
          )}
        </React.Fragment>
      ))}
    </nav>
  );
};

export const AppShell = () => {
  const page = usePageMotion();
  return (
    <div className="app">
      <Nav />
      <main className="main" ref={page}>
        <Outlet />
      </main>
    </div>
  );
};

export const NotFoundScreen = () => (
  <main className="wall">
    <Brand />
    <h1>Nothing here</h1>
    <p className="muted">This page doesn't exist.</p>
    <Button className="btn" render={<Link to="/" />}>
      Go to Inbox
    </Button>
  </main>
);
