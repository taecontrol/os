import { expect, it } from "vite-plus/test";
import { advance, click, until } from "./app-fixture.tsx";
import {
  buttons,
  checked,
  deviceFixture,
  disabled,
  hidden,
  notice,
  offline,
  retry,
  signedOut,
  switchControl,
  wall,
} from "./device-fixture.ts";

const start = async (...options: Parameters<typeof deviceFixture>) => {
  const device = deviceFixture(...options);
  await device.boot();
  await device.drain();
  return device;
};

it("queues a fresh foreground observation behind a failed launch read", async () => {
  const device = deviceFixture(true);
  await device.boot();
  expect(document.body.textContent).toContain("Waiting for this device's notification status.");
  device.foreground();
  device.foreground();
  await device.through("read", "reject");
  await device.drain();

  expect(checked()).toBe(true);
  expect(device.core).toEqual(new Set([device.phone]));
  expect(device.calls).toEqual(["read", "read", "PUT"]);
  expect(device.overlaps).toEqual([]);
});

it("keeps the last native observation and refreshes permission after rejected reads", async () => {
  const device = deviceFixture(true);
  await device.boot();
  await device.drain({ read: "reject" });
  expect(document.body.textContent).toContain("Waiting for this device's notification status.");
  expect(disabled(switchControl()!)).toBe(true);

  device.foreground();
  await device.drain();
  expect(checked()).toBe(true);
  device.foreground();
  await device.drain({ read: "reject" });
  expect(checked()).toBe(true);
  device.setPermission("denied");
  device.foreground();
  await device.drain({ read: "reject" });
  expect(document.body.textContent).toContain(
    "Blocked. Allow notifications for OS in iOS Settings.",
  );
  expect(disabled(switchControl()!)).toBe(true);
  expect(device.calls.filter((kind) => kind === "DELETE")).toHaveLength(0);
});

it("shows the revoked permission after a pending activation save", async () => {
  const device = await start();
  device.toggle();
  await device.hold("PUT");
  device.setPermission("denied");
  device.foreground();
  await device.drain();

  expect(document.body.textContent).toContain(
    "Blocked. Allow notifications for OS in iOS Settings.",
  );
  expect(disabled(switchControl()!)).toBe(true);
});

it.each(["retain", "drop"] as const)(
  "turns off only on native confirmation (false removal with %s)",
  async (outcome) => {
    const device = await start(true);
    const endpoint = device.phone;
    device.toggle();
    await device.drain({ remove: outcome });

    if (outcome === "retain") {
      expect(checked()).toBe(true);
      expect(notice("Couldn't turn off.")).toBeDefined();
      expect(device.core).toEqual(new Set([endpoint]));
      device.drop();
      device.foreground();
      await device.drain();
    }
    expect(checked()).toBe(false);
    expect(device.core.size).toBe(0);
    expect(device.latestWrite).toMatchObject({ kind: "DELETE", endpoint });
    expect(notice("Couldn't turn off.")).toBeUndefined();
  },
);

it("keeps a Turn off action when an activation save committed but its reply and rollback failed", async () => {
  const device = await start();
  device.toggle();
  await device.through("PUT", "lost");
  await device.through("remove", "reject");
  await device.drain({ read: "reject" });

  expect(checked()).toBe(true);
  expect(device.core).toEqual(new Set([device.phone]));
  await advance(7_500);
  const action = buttons("Turn off")[0];
  expect(action).toBeDefined();
  click(action!);
  await device.drain();
  expect(checked()).toBe(false);
  expect(device.core.size).toBe(0);
});

it("writes the subscription again on explicit retry after Core loses a remembered row", async () => {
  const device = await start(true);
  const before = device.calls.filter((kind) => kind === "PUT").length;
  device.core.clear();
  device.readConnectionsWith(offline);
  device.foreground();
  await device.drain();
  expect(wall()).toBe("OS can't be reached");
  expect(device.core.size).toBe(0);

  device.readConnectionsWith();
  await retry();
  await device.drain();
  expect(hidden()).toBe(false);
  expect(device.core).toEqual(new Set([device.phone]));
  expect(device.calls.filter((kind) => kind === "PUT")).toHaveLength(before + 1);
});

it("hides cached owner data as soon as activation encounters an owner lock", async () => {
  const device = await start();
  expect(document.body.textContent).toContain("Laptop agent");
  device.toggle();
  await device.through("PUT", "locked");
  expect(device.pending.map(({ kind }) => kind)).toContain("remove");
  expect(hidden()).toBe(true);
  expect(wall()).toBe("OS is locked");
  await device.drain();
  expect(hidden()).toBe(true);
});

it("keeps a DELETE 503 on the shared failure screen after the phone is off", async () => {
  const device = await start(true);
  device.toggle();
  await device.drain({ DELETE: "503" });
  expect(device.phone).toBeNull();
  expect(checked()).toBe(false);
  expect(hidden()).toBe(true);
  expect(wall()).toBe("OS did not answer");
});

it.each(["ok", "retain"] as const)(
  "waits for cleanup and queued reads before reloading for sign-in (%s)",
  async (removal) => {
    const device = await start();
    device.toggle();
    await device.through("PUT", "401");
    expect(hidden()).toBe(true);
    expect(wall()).toBe("Signing you in");
    expect(device.reload).not.toHaveBeenCalled();
    device.foreground();
    await device.through("remove", removal);
    if (removal === "retain") await device.through("read");
    expect(device.pending.map(({ kind }) => kind)).toContain("read");
    expect(device.reload).not.toHaveBeenCalled();
    await device.drain({ read: removal === "retain" ? "reject" : "ok" });
    expect(device.reload).toHaveBeenCalledTimes(1);
    expect(device.reloadsWithPending).toEqual([]);

    await device.boot();
    const removed = removal === "ok";
    expect(notice(removed ? "Couldn't turn on." : "Notifications may still be on.")).toBeDefined();
    expect(buttons(removed ? "Try again" : "Turn off")).toHaveLength(1);
    await device.drain();
    expect(checked()).toBe(!removed);
  },
);

it("restores a launch save rejected by 401 before the first native read", async () => {
  const device = deviceFixture(true);
  await device.boot();
  await device.drain({ PUT: "401" });
  expect(device.reload).toHaveBeenCalledTimes(1);
  expect(device.core.size).toBe(0);

  await device.boot();
  expect(buttons("Try again", notice("Couldn't save.") ?? document)).toHaveLength(1);
  await device.drain({ read: "reject" });
  expect(notice("Couldn't save.")).toBeDefined();
});

it.each(["save", "rollback"] as const)(
  "carries the unresolved %s action through automatic and manual sign-in",
  async (recovery) => {
    const launch = recovery === "save";
    const device = deviceFixture(launch);
    await device.boot();
    if (launch) {
      await device.drain({ PUT: "reject" });
    } else {
      await device.drain();
      device.toggle();
      await device.drain({ PUT: "lost", remove: "retain" });
    }
    const title = launch ? "Couldn't save." : "Notifications may still be on.";
    const label = launch ? "Try again" : "Turn off";
    expect(buttons(label, notice(title) ?? document)).toHaveLength(1);

    device.foreground();
    await device.drain({ read: "reject" });
    device.readConnectionsWith(signedOut);
    device.foreground();
    await device.drain({ read: "reject" });
    expect(device.reload).toHaveBeenCalledTimes(1);

    device.expireSession(true);
    await device.boot();
    expect(wall()).toBe("Couldn't sign you in");
    expect(notice(title)).toBeDefined();
    await retry(await until(() => document.querySelector(".wall")));
    await device.drain({ read: "reject" });
    expect(device.reload).toHaveBeenCalledTimes(2);
    device.readConnectionsWith();
    device.expireSession(false);
    await device.boot();
    expect(notice(title)).toBeDefined();
    expect(buttons(label, notice(title)!)).toHaveLength(1);
    await device.drain({ read: "reject" });
    expect(notice(title)).toBeDefined();

    device.foreground();
    await device.hold("PUT");
    await advance(7_500);
    expect(buttons(label, notice(title) ?? document)).toHaveLength(1);
    await device.drain();
    expect(notice(title)).toBeUndefined();
  },
);

const randomOf = (seed: number) => (limit: number) => {
  seed ^= seed << 13;
  seed ^= seed >>> 17;
  seed ^= seed << 5;
  return (seed >>> 0) % limit;
};

const outcomes = {
  read: ["ok", "ok", "reject"],
  permission: ["ok", "ok", "denied", "reject"],
  subscribe: ["ok", "ok", "reject"],
  remove: ["ok", "retain", "drop", "reject"],
  PUT: ["ok", "ok", "reject", "lost", "503", "locked", "401"],
  DELETE: ["ok", "ok", "reject", "503", "locked", "401"],
} as const;

it.each([13, 708, 9, 50, 75, 519])(
  "serializes device events and keeps native evidence (seed %i)",
  async (seed) => {
    const random = randomOf(seed);
    const subscribed = random(2) === 0;
    const device = deviceFixture(subscribed, subscribed ? "granted" : "default");
    const choose = <T,>(items: ReadonlyArray<T>) => items[random(items.length)]!;
    let reloaded = 0;
    await device.boot();
    try {
      for (let step = 0; step < 80; step++) {
        const event = random(12);
        if (event <= 5 && device.pending.length > 0) {
          const next = choose(device.pending);
          await device.complete(next, choose(outcomes[next.kind]));
        } else if (event <= 7) {
          device.foreground();
        } else if (event === 8) {
          device.setPermission(choose(["default", "granted", "denied"] as const));
          if (random(2) === 0) device.drop();
        } else if (event === 9 && !hidden() && !disabled(switchControl()!)) {
          device.toggle();
        } else if (event === 10) {
          const action = buttons("Turn off")[0] ?? buttons("Try again")[0];
          if (action !== undefined && !disabled(action)) click(action);
        } else if (event === 11 && random(4) === 0) {
          device.core.clear();
          device.trace.push("Core lost its rows");
        }
        await advance(30);
        if (device.reload.mock.calls.length > reloaded) {
          reloaded += 1;
          await device.boot();
        }
        expect(device.overlaps).toEqual([]);
        expect(device.reloadsWithPending).toEqual([]);
        if (checked()) expect(typeof device.observation).toBe("string");
        if (!checked() && !disabled(switchControl()!)) expect(device.observation).toBeNull();
        const latest = device.latestWrite;
        if (
          device.pending.length === 0 &&
          latest?.kind === "PUT" &&
          latest.outcome !== "ok" &&
          latest.endpoint === device.phone
        ) {
          expect(buttons("Turn off").length + buttons("Try again").length).toBeGreaterThan(0);
        }
      }

      await device.drain();
      if (device.reload.mock.calls.length > reloaded) {
        await device.boot();
        await device.drain();
      }
      device.readConnectionsWith(offline);
      if (device.phone !== null) device.core.delete(device.phone);
      device.foreground();
      const known = device.lastKnownEndpoint;
      await device.drain();
      device.readConnectionsWith();
      await retry(await until(() => document.querySelector(".wall")));
      await device.drain();
      expect(hidden()).toBe(false);
      if (device.phone !== null) expect(device.core.has(device.phone)).toBe(true);
      else if (known !== undefined) expect(device.core.has(known)).toBe(false);

      if (device.phone !== null) device.core.delete(device.phone);
      await device.boot();
      await device.drain();
      if (device.phone !== null) expect(device.core.has(device.phone)).toBe(true);
    } catch (error) {
      throw new Error(`Seed ${seed}: ${device.trace.join(" → ")}`, { cause: error });
    }
  },
);
