import { expect, it } from "vite-plus/test";
import { advance, click, until } from "./app-fixture.tsx";
import {
  buttons,
  checked,
  deviceFixture,
  disabled,
  hidden,
  lock,
  notice,
  offline,
  retry,
  signedOut,
  switchControl,
  wall,
} from "./device-fixture.ts";

const saveNotice = () => notice("Couldn't save.");
const activationNotice = () => notice("Couldn't turn on.");
const screen = () => until(() => document.querySelector(".wall"));
const puts = (device: ReturnType<typeof deviceFixture>) =>
  device.calls.filter((kind) => kind === "PUT").length;

it.each(["switch", "activation toast"] as const)(
  "blocks a second activation from the %s during a held read",
  async (secondControl) => {
    const device = deviceFixture(false, secondControl === "switch" ? "default" : "granted");
    await device.boot();
    await device.drain();
    if (secondControl === "activation toast") {
      device.toggle();
      await device.drain({ PUT: "reject" });
      expect(activationNotice()).toBeDefined();
    }
    const before = puts(device);
    const removals = device.calls.filter((kind) => kind === "remove").length;

    device.foreground();
    await until(() => device.pending.find(({ kind }) => kind === "read"));
    device.toggle();
    if (secondControl === "switch") {
      expect(device.pending.map(({ kind }) => kind)).toEqual(["read", "permission"]);
    }
    const action =
      secondControl === "switch" ? switchControl() : buttons("Try again", activationNotice()!)[0];
    expect(action).toBeDefined();
    const busy = action ? disabled(action) : false;
    click(action!);
    await device.through("PUT");
    await device.drain({ PUT: "reject" });

    expect(puts(device) - before).toBe(1);
    expect(device.calls.filter((kind) => kind === "remove")).toHaveLength(removals);
    expect(device.calls.filter((kind) => kind === "permission")).toHaveLength(
      secondControl === "switch" ? 1 : 0,
    );
    expect(checked()).toBe(true);
    expect(device.core).toEqual(new Set([device.phone]));
    expect(busy).toBe(true);
  },
);

it.each(["screen", "visible control", "owner lock"] as const)(
  "recovers a failed launch save and failed reads from the %s",
  async (action) => {
    const device = deviceFixture(true);
    device.readConnectionsWith(offline);
    await device.boot();
    await device.drain({ PUT: "reject" });
    expect(wall()).toBe("OS can't be reached");

    const blocking = await screen();
    if (action === "screen") expect(buttons("Try again")).toHaveLength(1);
    device.readConnectionsWith(action === "owner lock" ? lock : undefined);
    const toastAction = saveNotice() ? buttons("Try again", saveNotice()!)[0] : undefined;
    if (action === "visible control" && toastAction) click(toastAction);
    else await retry(blocking);
    await device.drain();
    expect(device.reload).not.toHaveBeenCalled();
    expect(device.core).toEqual(new Set([device.phone]));
    expect(puts(device)).toBe(2);
    expect(hidden()).toBe(action === "owner lock");
    if (action === "owner lock") expect(wall()).toBe("OS is locked");
  },
);

it.each([false, true])(
  "waits for a toast save when the screen appears later (Off intervenes: %s)",
  async (turnOff) => {
    const device = deviceFixture(true);
    const activeRead = Promise.withResolvers<Response>();
    device.readConnectionsWith(() => activeRead.promise);
    await device.boot();
    await device.drain({ PUT: "reject" });
    const toast = saveNotice();
    expect(toast).toBeDefined();
    await retry(toast);
    await device.hold("PUT");
    if (turnOff) device.toggle();

    activeRead.reject(new TypeError("Synthetic active read lost"));
    await until(wall);
    expect(buttons("Try again")).toHaveLength(1);
    device.readConnectionsWith();
    await retry(await screen());
    await advance(100);
    expect(hidden()).toBe(true);
    const priorReads = device.calls.filter((kind) => kind === "read").length;
    await device.drain();

    expect(hidden()).toBe(false);
    expect(device.reload).not.toHaveBeenCalled();
    expect(puts(device)).toBe(2);
    expect(saveNotice()).toBeUndefined();
    expect(checked()).toBe(!turnOff);
    expect(device.core.size).toBe(turnOff ? 0 : 1);
    expect(device.calls.filter((kind) => kind === "read")).toHaveLength(
      priorReads + (turnOff ? 2 : 0),
    );
    if (turnOff) expect(device.calls.slice(-4)).toEqual(["read", "remove", "DELETE", "read"]);
  },
);

it("retries an isolated save from the toast without refreshing owner reads", async () => {
  const device = deviceFixture(true);
  await device.boot();
  await device.drain({ PUT: "reject" });
  expect(saveNotice()).toBeDefined();
  device.requests.length = 0;
  device.readConnectionsWith(offline);
  await retry(saveNotice());
  await device.drain();

  expect(hidden()).toBe(false);
  expect(device.requests.map(({ method, url }) => `${method} ${new URL(url).pathname}`)).toEqual([
    "PUT /api/push/subscription",
  ]);
});

it.each(["dismissed", "expired"] as const)(
  "restores activation feedback across sign-in only if it was not dismissed (%s)",
  async (scenario) => {
    const device = deviceFixture();
    await device.boot();
    await device.drain();
    device.toggle();
    if (scenario === "dismissed") {
      await device.drain({ PUT: "reject" });
      const dismiss = activationNotice()?.querySelector('[aria-label="Dismiss"]');
      expect(dismiss).toBeDefined();
      click(dismiss!);
      await advance(400);
      expect(activationNotice()).toBeUndefined();
      device.readConnectionsWith(signedOut);
      device.foreground();
      await device.drain();
      device.readConnectionsWith();
    } else {
      await device.through("PUT", "401");
      device.foreground();
      await device.through("remove");
      expect(activationNotice()).toBeDefined();
      await advance(7_000);
      expect(activationNotice()).toBeUndefined();
      expect(device.reload).not.toHaveBeenCalled();
      await device.drain();
    }
    expect(device.reload).toHaveBeenCalledTimes(1);

    await device.boot();
    expect(device.pending.map(({ kind }) => kind)).toContain("read");
    expect(Boolean(activationNotice())).toBe(scenario === "expired");
    await device.drain({ read: "reject" });
    expect(Boolean(activationNotice())).toBe(scenario === "expired");
  },
);
