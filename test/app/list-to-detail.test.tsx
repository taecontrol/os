import { afterAll, expect, it, vi } from "vite-plus/test";
import type { AuditEntry, AuditPage, Connection } from "../../src/app/queries.ts";

const connection: Connection = {
  id: "conn-1",
  name: "Laptop agent",
  status: "active",
  expiresAt: Date.now() + 86_400_000,
  revokedAt: null,
  lastUsedAt: null,
  grants: [],
};

const entry = (id: string, purpose: string): AuditEntry => ({
  id,
  occurredAt: Date.now() - 60_000,
  finishedAt: Date.now() - 59_000,
  connection: { id: connection.id, name: connection.name },
  capability: null,
  outcome: "succeeded",
  reason: null,
  annotation: { session: null, purpose },
});

const page: AuditPage = {
  entries: [entry("entry-1", "Summarize the week"), entry("entry-2", "Check the calendar")],
  nextCursor: null,
};

const answers: Record<string, unknown> = {
  "/api/connections": [connection],
  "/api/capabilities": [],
  "/api/audit": page,
};

const requests: Array<string> = [];
vi.stubGlobal("fetch", async (input: RequestInfo | URL) => {
  const url = new URL(input instanceof Request ? input.url : String(input), window.location.href);
  requests.push(url.pathname);
  return Response.json(answers[url.pathname] ?? { error: "not_found" }, {
    status: url.pathname in answers ? 200 : 404,
  });
});

const until = async (found: () => Element | null | undefined) => {
  for (let tries = 0; tries < 200; tries++) {
    const element = found();
    if (element) return element;
    await new Promise((resolve) => setTimeout(resolve, 10));
  }
  throw new Error(`gave up waiting; page shows: ${document.body.textContent}`);
};

const settled = () => new Promise((resolve) => setTimeout(resolve, 100));

const { QueryClientProvider } = await import("@tanstack/react-query");
const { RouterProvider } = await import("@tanstack/react-router");
const { createRoot } = await import("react-dom/client");
const { act } = await import("react");
const { auditQuery, capabilitiesQuery, connectionsQuery, makeQueryClient } =
  await import("../../src/app/queries.ts");
const { makeRouter } = await import("../../src/app/router.tsx");

const container = document.createElement("div");
document.body.appendChild(container);
const root = createRoot(container);

afterAll(() => {
  act(() => root.unmount());
});

it("opens an Inbox entry from its row without a request", async () => {
  const queryClient = makeQueryClient();
  queryClient.setQueryData(connectionsQuery.queryKey, [connection]);
  queryClient.setQueryData(capabilitiesQuery.queryKey, []);
  queryClient.setQueryData(auditQuery(undefined).queryKey, {
    pages: [page],
    pageParams: [null],
  });
  const router = makeRouter(queryClient);
  act(() =>
    root.render(
      <QueryClientProvider client={queryClient}>
        <RouterProvider router={router} />
      </QueryClientProvider>,
    ),
  );

  const row = await until(() => container.querySelector('a.row[href="/inbox/entry-1"]'));
  await settled();
  requests.length = 0;

  act(() => {
    row.dispatchEvent(new MouseEvent("mouseover", { bubbles: true }));
    row.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, button: 0 }));
  });

  const detail = await until(() => container.querySelector('aside[aria-label="Inbox entry"]'));
  expect(detail.textContent).toContain("Summarize the week");
  await settled();
  expect(requests).toEqual([]);
});
