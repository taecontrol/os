import { QueryClientProvider } from "@tanstack/react-query";
import { RouterProvider } from "@tanstack/react-router";
import { toast } from "@ui-sdk/react/toast";
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, vi } from "vite-plus/test";
import type { AuditEntry, Connection } from "../../src/app/queries.ts";

export const connection: Connection = {
  id: "conn-1",
  name: "Laptop agent",
  status: "active",
  expiresAt: Date.now() + 86_400_000,
  revokedAt: null,
  lastUsedAt: null,
  grants: [],
};

export const entry = (id: string, purpose: string): AuditEntry => ({
  id,
  occurredAt: Date.now() - 60_000,
  finishedAt: Date.now() - 59_000,
  connection: { id: connection.id, name: connection.name },
  capability: null,
  outcome: "succeeded",
  reason: null,
  annotation: { session: null, purpose },
});

export const advance = async (ms = 0) => {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(ms);
  });
};

export const until = async <T,>(found: () => T | false | null | undefined): Promise<T> => {
  for (let tries = 0; tries < 100; tries++) {
    const value = found();
    if (value) return value;
    await advance(10);
  }
  throw new Error(`Expected state did not appear. Page shows: ${document.body.textContent}`);
};

export const click = (element: Element) =>
  act(() => {
    element.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, button: 0 }));
  });

export const hover = (element: Element) =>
  act(() => {
    element.dispatchEvent(new MouseEvent("mouseover", { bubbles: true }));
  });

export const foreground = () =>
  act(() => {
    document.dispatchEvent(new Event("visibilitychange"));
  });

type Reply = (request: Request) => Response | Promise<Response> | undefined;

let unmount: (() => void) | undefined;

afterEach(() => {
  unmount?.();
  unmount = undefined;
  vi.useRealTimers();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  sessionStorage.clear();
});

export const appFixture = (reply?: Reply) => {
  vi.useFakeTimers();
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const reload = vi.spyOn(window.location, "reload").mockImplementation(() => undefined);
  const matchMedia = window.matchMedia.bind(window);
  vi.spyOn(window, "matchMedia").mockImplementation((query) => {
    const media = matchMedia(query);
    if (query === "(prefers-reduced-motion: reduce)") {
      Object.defineProperty(media, "matches", { value: true });
    }
    return media;
  });
  const requests: Array<Request> = [];
  let entries: ReadonlyArray<AuditEntry> = [
    entry("entry-1", "Summarize the week"),
    entry("entry-2", "Check the calendar"),
  ];
  const page = () => ({ entries, nextCursor: null });
  vi.stubGlobal("fetch", async (input: RequestInfo | URL, init?: RequestInit) => {
    const request = new Request(
      input instanceof Request ? input : new URL(String(input), window.location.href),
      init,
    );
    requests.push(request);
    const answer = reply?.(request);
    if (answer !== undefined) return answer;
    switch (new URL(request.url).pathname) {
      case "/api/connections":
        return Response.json([connection]);
      case "/api/capabilities":
        return Response.json([]);
      case "/api/audit":
        return Response.json(page());
      default:
        return Response.json({ error: "not_found" }, { status: 404 });
    }
  });

  const mount = async (path = "/", seed = false) => {
    unmount?.();
    vi.resetModules();
    window.history.replaceState(null, "", path);
    const documentListeners = vi.spyOn(document, "addEventListener");
    const windowListeners = vi.spyOn(window, "addEventListener");
    const queries = await import("../../src/app/queries.ts");
    const { makeRouter } = await import("../../src/app/router.tsx");
    const queryClient = queries.makeQueryClient();
    queries.readAgainOnReturn(queryClient);
    const listeners = [...documentListeners.mock.calls];
    const events = [...windowListeners.mock.calls];
    documentListeners.mockRestore();
    windowListeners.mockRestore();
    if (seed) {
      queryClient.setQueryData(queries.connectionsQuery.queryKey, [connection]);
      queryClient.setQueryData(queries.capabilitiesQuery.queryKey, []);
      queryClient.setQueryData(queries.auditQuery(undefined).queryKey, {
        pages: [page()],
        pageParams: [null],
      });
    }
    const router = makeRouter(queryClient);
    const container = document.body.appendChild(document.createElement("div"));
    const root = createRoot(container);
    act(() => {
      root.render(
        <QueryClientProvider client={queryClient}>
          <RouterProvider router={router} />
        </QueryClientProvider>,
      );
    });
    unmount = () => {
      act(() => {
        toast.dismiss();
        root.unmount();
      });
      queryClient.clear();
      container.remove();
      for (const args of listeners) document.removeEventListener(...args);
      for (const args of events) window.removeEventListener(...args);
    };
    return container;
  };

  return {
    mount,
    reload,
    requests,
    setEntries: (next: ReadonlyArray<AuditEntry>) => {
      entries = next;
    },
  };
};
