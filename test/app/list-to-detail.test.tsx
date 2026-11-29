import { expect, it, vi } from "vite-plus/test";
import { advance, appFixture, click, entry, hover, until } from "./app-fixture.tsx";

it("opens an Inbox entry from its row without a request", async () => {
  const app = appFixture();
  const container = await app.mount("/", true);
  const row = await until(() => container.querySelector('a.row[href="/inbox/entry-1"]'));
  await advance(100);
  app.requests.length = 0;

  hover(row);
  click(row);

  const detail = await until(() => container.querySelector('aside[aria-label="Inbox entry"]'));
  expect(detail.textContent).toContain("Summarize the week");
  await advance(100);
  expect(app.requests).toEqual([]);
});

const notification = (id: string) => ({
  ...entry(id, `Audit note for ${id}`),
  capability: "notifications.send",
});

const bodyPath = (id: string) => `/api/notifications/${id}`;
const content = (message: string, details: string | null = null) =>
  Response.json({ message, details });
const missing = () => Response.json({ error: "notification_not_found" }, { status: 404 });
const detail = () => document.querySelector('aside[aria-label="Inbox entry"]');
const message = () => detail()?.querySelector(".push-message")?.textContent;
const concealed = () => document.querySelector(".frame-body")?.hasAttribute("hidden");
const rowFor = (id: string) => until(() => document.querySelector(`a.row[href="/inbox/${id}"]`));
const reads = (app: ReturnType<typeof appFixture>, path: string) =>
  app.requests.filter((request) => new URL(request.url).pathname === path);

it.each(["unopened", "opened", "owner lock"] as const)(
  "limits the effect of a speculative notification read (%s)",
  async (scenario) => {
    vi.stubGlobal("Notification", { permission: "granted" });
    vi.stubGlobal("PushManager", class {});
    vi.stubGlobal("pushManager", { getSubscription: async () => null });
    const target = Promise.withResolvers<Response>();
    const app = appFixture((request) => {
      const path = new URL(request.url).pathname;
      if (path === bodyPath("current")) return content("Message being read");
      if (path === bodyPath("target")) return target.promise;
      if (path === "/api/push/key") return Promise.reject(new TypeError("key response lost"));
    });
    app.setEntries([notification("current"), notification("target")]);
    await app.mount("/inbox/current", true);
    await until(() => message() === "Message being read");
    const settings = await until(() => document.querySelector('a[href="/settings"]'));

    hover(settings);
    await advance(100);
    expect(reads(app, "/api/push/key")).toHaveLength(0);
    expect(concealed()).toBe(false);

    const row = await rowFor("target");
    hover(row);
    await until(() => reads(app, bodyPath("target")).length === 1);
    if (scenario === "opened") {
      click(row);
      await until(() => detail()?.textContent?.includes("Audit note for target"));
    }
    if (scenario === "owner lock") {
      target.resolve(Response.json({ error: "owner_locked" }, { status: 503 }));
    } else {
      target.reject(new TypeError("body response lost"));
    }
    await advance(100);

    if (scenario === "unopened") {
      expect(concealed()).toBe(false);
      expect(message()).toBe("Message being read");
      click(settings);
      await until(() => reads(app, "/api/push/key").length === 1);
      await until(() => concealed());
      expect(document.querySelector(".wall h1")?.textContent).toBe("OS can't be reached");
    } else {
      expect(concealed()).toBe(true);
      expect(document.querySelector(".wall h1")?.textContent).toBe(
        scenario === "opened" ? "OS can't be reached" : "OS is locked",
      );
    }
    expect(reads(app, bodyPath("target"))).toHaveLength(1);
  },
);

it.each(["present", "missing"] as const)(
  "reuses a prefetched body for a final notification (%s)",
  async (body) => {
    const app = appFixture((request) =>
      new URL(request.url).pathname === bodyPath("final")
        ? body === "present"
          ? content("Saved notification")
          : missing()
        : undefined,
    );
    app.setEntries([notification("final")]);
    await app.mount("/", true);
    const row = await rowFor("final");
    hover(row);
    await until(() => reads(app, bodyPath("final")).length === 1);
    await advance(50);

    click(row);
    await until(() => detail()?.textContent?.includes("Audit note for final"));
    await advance(100);
    expect(message()).toBe(body === "present" ? "Saved notification" : undefined);
    expect(detail()?.textContent).not.toContain("This entry no longer exists.");
    expect(reads(app, bodyPath("final"))).toHaveLength(1);
  },
);

it.each(["before", "after"] as const)(
  "shows a completed notification when the old 404 arrives %s completion",
  async (order) => {
    const final = notification("in-flight");
    const first = Promise.withResolvers<Response>();
    const finalAudit = Promise.withResolvers<Response>();
    let opened = false;
    let finished = false;
    const app = appFixture((request) => {
      const path = new URL(request.url).pathname;
      if (path === "/api/audit" && opened) return finalAudit.promise;
      if (path === bodyPath(final.id)) {
        return finished ? content("Message saved on completion") : first.promise;
      }
    });
    app.setEntries([{ ...final, outcome: "unfinished", finishedAt: null }]);
    await app.mount("/", true);
    const row = await rowFor(final.id);
    await advance(100);
    opened = true;
    click(row);
    await until(() => detail()?.textContent?.includes("Not yet"));
    await until(() => reads(app, bodyPath(final.id)).length > 0);

    if (order === "before") {
      first.resolve(missing());
      await advance(100);
    }
    finished = true;
    finalAudit.resolve(Response.json({ entries: [final], nextCursor: null }));
    await advance(100);
    if (order === "after") {
      first.resolve(missing());
      await advance(100);
    }
    expect(message()).toBe("Message saved on completion");
    expect(reads(app, bodyPath(final.id))).toHaveLength(2);
    expect(window.location.pathname).toBe(`/inbox/${final.id}`);
  },
);

it("renders hostile Markdown without active HTML, images or dangerous links", async () => {
  const script = "<script>window.__ran = true</script>";
  const img = "<img src=x onerror=window.__ran=true>";
  const app = appFixture((request) =>
    new URL(request.url).pathname === bodyPath("markdown")
      ? content(
          "Hostile Markdown proof",
          [
            script,
            img,
            "",
            "![pixel](https://pixel-proof.invalid/p.png)",
            "",
            '[click](javascript:alert%281%29) [safe](https://example.invalid "A title")',
          ].join("\n"),
        )
      : undefined,
  );
  app.setEntries([notification("markdown")]);
  await app.mount("/", true);
  click(await rowFor("markdown"));

  const rendered = await until(() => detail()?.querySelector(".prose"));
  expect(rendered.textContent).toContain(script);
  expect(rendered.textContent).toContain(img);
  expect(rendered.querySelector("script, img, [onerror]")).toBeNull();
  const [pixel, dangerous, safe] = rendered.querySelectorAll("a");
  expect(pixel?.parentElement?.textContent).toBe("!pixel");
  expect(pixel?.getAttribute("href")).toBe("https://pixel-proof.invalid/p.png");
  expect(dangerous?.getAttribute("href")).toBe("");
  expect(safe?.getAttribute("href")).toBe("https://example.invalid");
  expect(safe?.getAttribute("title")).toBe("A title");
});
