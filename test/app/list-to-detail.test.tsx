import { expect, it } from "vite-plus/test";
import { advance, appFixture, click, hover, until } from "./app-fixture.tsx";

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
