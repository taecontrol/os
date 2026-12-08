import assert from 'node:assert/strict';
import { after, before, test } from 'node:test';
import { type Browser, type Page, chromium } from 'playwright';
import { Installation } from './installation.ts';

let browser: Browser;
let installation: Installation;

before(async () => {
    installation = new Installation(Number(process.env.OS_BROWSER_READS_PORT ?? 8697));
    await installation.start();
    browser = await chromium.launch();
});

after(async () => {
    await browser?.close();
    await installation?.stop();
});

function row(page: Page, id: number) {
    return page.locator(`[data-entry="${id}"]`);
}

async function isUnread(page: Page, id: number) {
    return (await row(page, id).getAttribute('data-unread')) !== null;
}

async function waitUntilRead(id: number) {
    const deadline = Date.now() + 10_000;
    while (Date.now() < deadline) {
        if (installation.entryReadAt(id)) return;
        await new Promise((resolve) => setTimeout(resolve, 50));
    }
    assert.fail(`entry ${id} was never marked read`);
}

void test('prefetching never marks an entry read, and opening one marks it read at once', async () => {
    const email = 'reads-open@example.com';
    const { context, page } = await installation.signedInPage(browser, email, 'Ana Ruiz');
    const claude = installation.seedConnection(email, { client: 'claude-ai', name: 'Claude on iPhone' });
    const now = Math.floor(Date.now() / 1000);
    const hovered = installation.seedEntry(email, {
        connectionId: claude,
        startedAt: now - 120,
        message: 'Dentist moved to Thursday',
    });
    const opened = installation.seedEntry(email, {
        connectionId: claude,
        startedAt: now - 60,
        message: 'Invoice 2041 is ready',
    });

    await page.goto('/inbox');
    await page.waitForSelector('main[data-screen=inbox]');
    assert.equal(await isUnread(page, hovered), true);
    assert.equal(await isUnread(page, opened), true);
    await page.getByRole('button', { name: /Unread\. .*Invoice 2041 is ready/ }).waitFor();

    await row(page, hovered).hover();
    await row(page, hovered).dispatchEvent('pointerdown');
    await page.waitForTimeout(1_000);
    assert.equal(installation.entryReadAt(hovered), null);

    await row(page, opened).click();
    await page.getByRole('dialog').waitFor();
    await waitUntilRead(opened);
    assert.equal(installation.entryReadAt(hovered), null);

    await page.getByRole('dialog').getByRole('button', { name: 'Done' }).click();
    await page.getByRole('dialog').waitFor({ state: 'detached' });
    assert.equal(await isUnread(page, opened), false);
    assert.equal(await isUnread(page, hovered), true);

    await page.reload();
    await page.waitForSelector('main[data-screen=inbox]');
    assert.equal(await isUnread(page, opened), false);

    await context.close();
});

void test('a push deep link marks its entry read after sign-in', async () => {
    const email = 'reads-push@example.com';
    const { context, page } = await installation.signedInPage(browser, email, 'Luis Gomez');
    const codex = installation.seedConnection(email, { client: 'codex', name: 'Codex CLI' });
    const entryId = installation.seedEntry(email, { connectionId: codex, message: 'Tests finished on main' });

    await page.goto(`/inbox/${entryId}`);
    await page.getByRole('dialog').getByText('Tests finished on main').first().waitFor();
    await waitUntilRead(entryId);

    await context.close();
});

void test('mark all as read covers older pages but leaves an entry that arrived after the list was shown', async () => {
    const email = 'reads-all@example.com';
    const { context, page } = await installation.signedInPage(browser, email, 'Mara Diaz');
    const claude = installation.seedConnection(email, { client: 'claude-ai', name: 'Claude on iPhone' });
    const now = Math.floor(Date.now() / 1000);
    const seeded = Array.from({ length: 45 }, (_, index) =>
        installation.seedEntry(email, {
            connectionId: claude,
            startedAt: now - 3_600 + index,
            message: `Synthetic alert ${index + 1}`,
        }),
    );
    const oldest = seeded[0];

    await page.goto('/inbox');
    await page.waitForSelector('main[data-screen=inbox]');
    assert.equal(await row(page, oldest).count(), 0);

    const arrived = installation.seedEntry(email, { connectionId: claude, message: 'Arrived after the list' });

    await page.getByRole('button', { name: 'Mark all as read' }).click();
    await row(page, arrived).waitFor();
    for (const id of seeded) assert.ok(installation.entryReadAt(id), `entry ${id} stayed unread`);
    assert.equal(installation.entryReadAt(arrived), null);
    assert.equal(await isUnread(page, arrived), true);
    assert.equal(await isUnread(page, seeded.at(-1)!), false);
    await page.getByRole('button', { name: 'Mark all as read' }).waitFor();

    await page.getByRole('button', { name: 'Mark all as read' }).click();
    await page.getByRole('button', { name: 'Mark all as read' }).waitFor({ state: 'detached' });
    assert.ok(installation.entryReadAt(arrived));

    await context.close();
});

void test('a failed mark all shows a notice and leaves entries unread', async () => {
    const email = 'reads-failed@example.com';
    const { context, page } = await installation.signedInPage(browser, email, 'Ines Mora');
    const codex = installation.seedConnection(email, { client: 'codex', name: 'Codex CLI' });
    const entryId = installation.seedEntry(email, { connectionId: codex, message: 'Backup finished' });

    await page.goto('/inbox');
    await page.waitForSelector('main[data-screen=inbox]');
    await page.route('**/inbox/read', (route) => route.fulfill({ status: 500, body: 'Server error' }), { times: 1 });
    await page.getByRole('button', { name: 'Mark all as read' }).click();
    await page.getByText('Couldn’t mark as read. Try again.').waitFor();
    await page.waitForFunction(
        (id) => document.querySelector(`[data-entry="${id}"]`)?.hasAttribute('data-unread'),
        entryId,
    );
    assert.equal(installation.entryReadAt(entryId), null);

    await context.close();
});

void test('an entry read longer ago than the retention disappears and its old link leads back to the Inbox', async () => {
    const email = 'reads-reaped@example.com';
    const { context, page } = await installation.signedInPage(browser, email, 'Pablo Soto');
    const claude = installation.seedConnection(email, { client: 'claude-ai', name: 'Claude on iPhone' });
    const now = Math.floor(Date.now() / 1000);
    const expired = installation.seedEntry(email, {
        connectionId: claude,
        startedAt: now - 40 * 86_400,
        message: 'Old parcel notice',
        readAt: now - 31 * 86_400,
    });
    const recent = installation.seedEntry(email, {
        connectionId: claude,
        startedAt: now - 10 * 86_400,
        message: 'Recent parcel notice',
        readAt: now - 29 * 86_400,
    });

    assert.match(installation.reapInbox(), /Deleted 1 Inbox entry read more than 30 day\(s\) ago\./);
    assert.equal(installation.entryReadAt(expired), undefined);
    assert.ok(installation.entryReadAt(recent));

    await page.goto('/');
    await page.waitForSelector('main[data-screen=home]');
    assert.equal(await page.getByText('Old parcel notice').count(), 0);
    await page.getByText('Recent parcel notice').waitFor();

    const response = await page.goto(`/inbox/${expired}`);
    assert.equal(response?.status(), 404);
    await page.getByRole('link', { name: 'Go to Inbox' }).click();
    await page.waitForSelector('main[data-screen=inbox]');
    assert.equal(await row(page, expired).count(), 0);
    await row(page, recent).waitFor();

    await context.close();
});

void test('a push link does not mark its entry read until the entry can be shown', async () => {
    const email = 'reads-slow@example.com';
    const { context, page } = await installation.signedInPage(browser, email, 'Rosa Vega');
    const codex = installation.seedConnection(email, { client: 'codex', name: 'Codex CLI' });
    const entryId = installation.seedEntry(email, { connectionId: codex, message: 'Payroll export is ready' });

    let release: () => void = () => undefined;
    const held = new Promise<void>((resolve) => (release = resolve));
    await page.route('**/inbox-detail-*.js', async (route) => {
        await held;
        await route.continue();
    });
    await page.goto(`/inbox/${entryId}`);
    await page.waitForSelector('main[data-screen=inbox]');
    await page.waitForTimeout(1_000);
    assert.equal(installation.entryReadAt(entryId), null);

    release();
    await page.getByRole('dialog').getByText('Payroll export is ready').first().waitFor();
    await waitUntilRead(entryId);

    await context.close();
});

void test('mark all as read from an older window also covers the newer entries already shown', async () => {
    const email = 'reads-window@example.com';
    const { context, page } = await installation.signedInPage(browser, email, 'Hugo Leon');
    const claude = installation.seedConnection(email, { client: 'claude-ai', name: 'Claude on iPhone' });
    const now = Math.floor(Date.now() / 1000);
    const seeded = Array.from({ length: 1_005 }, (_, index) =>
        installation.seedEntry(email, {
            connectionId: claude,
            startedAt: now - 7_200 + index,
            message: `Bulk alert ${index + 1}`,
        }),
    );

    await page.goto('/inbox?limit=1000');
    await page.waitForSelector('main[data-screen=inbox]');
    await page.getByRole('button', { name: 'Older page' }).click();
    await row(page, seeded[0]).waitFor();
    assert.equal(await row(page, seeded.at(-1)!).count(), 0);

    await page.getByRole('button', { name: 'Mark all as read' }).click();
    await page.getByRole('button', { name: 'Mark all as read' }).waitFor({ state: 'detached' });
    for (const id of [seeded[0], seeded[500], seeded.at(-1)!]) {
        assert.ok(installation.entryReadAt(id), `entry ${id} stayed unread`);
    }

    await context.close();
});

void test('a read whose response is lost after the server saved it still shows as read', async () => {
    const email = 'reads-lost@example.com';
    const { context, page } = await installation.signedInPage(browser, email, 'Clara Ibanez');
    const claude = installation.seedConnection(email, { client: 'claude-ai', name: 'Claude on iPhone' });
    const bulk = installation.seedEntry(email, { connectionId: claude, message: 'Flight check-in is open' });

    await page.goto('/inbox');
    await page.waitForSelector('main[data-screen=inbox]');
    await page.route(
        '**/inbox/read',
        async (route) => {
            await route.fetch();
            await route.abort('failed');
        },
        { times: 1 },
    );
    await page.getByRole('button', { name: 'Mark all as read' }).click();
    await page.getByRole('button', { name: 'Mark all as read' }).waitFor({ state: 'detached' });
    assert.ok(installation.entryReadAt(bulk));
    assert.equal(await isUnread(page, bulk), false);
    assert.equal(await page.getByRole('alert').count(), 0);

    const single = installation.seedEntry(email, { connectionId: claude, message: 'Rent reminder for Friday' });
    await page.reload();
    await page.waitForSelector('main[data-screen=inbox]');
    await page.route(
        `**/inbox/${single}/read`,
        async (route) => {
            await route.fetch();
            await route.abort('failed');
        },
        { times: 1 },
    );
    await page.route(
        (url) => url.pathname.startsWith('/inbox') && !url.pathname.endsWith('/read'),
        (route) =>
            route.request().headers()['x-inertia-partial-data'] === 'entries'
                ? route.abort('failed')
                : route.continue(),
    );
    await row(page, single).click();
    await page.getByRole('dialog').waitFor();
    await waitUntilRead(single);
    await page.getByRole('dialog').getByRole('button', { name: 'Done' }).click();
    await page.getByRole('dialog').waitFor({ state: 'detached' });
    await page
        .getByText('Couldn’t confirm whether OS saved what you read. Check your connection and try again.')
        .waitFor();
    assert.equal(await isUnread(page, single), false);

    await context.close();
});

void test('reading the last unread entry removes mark all as read', async () => {
    const email = 'reads-last@example.com';
    const { context, page } = await installation.signedInPage(browser, email, 'Diego Paz');
    const codex = installation.seedConnection(email, { client: 'codex', name: 'Codex CLI' });
    const only = installation.seedEntry(email, { connectionId: codex, message: 'Disk usage at 81%' });

    await page.goto('/inbox');
    await page.waitForSelector('main[data-screen=inbox]');
    await page.getByRole('button', { name: 'Mark all as read' }).waitFor();
    await row(page, only).click();
    await page.getByRole('dialog').waitFor();
    await waitUntilRead(only);
    await page.getByRole('dialog').getByRole('button', { name: 'Done' }).click();
    await page.getByRole('button', { name: 'Mark all as read' }).waitFor({ state: 'detached' });

    await context.close();
});

void test('a failed mark all warns even when the only unread entry is on an older page', async () => {
    const email = 'reads-older-failed@example.com';
    const { context, page } = await installation.signedInPage(browser, email, 'Elena Ruiz');
    const codex = installation.seedConnection(email, { client: 'codex', name: 'Codex CLI' });
    const now = Math.floor(Date.now() / 1000);
    const older = installation.seedEntry(email, {
        connectionId: codex,
        startedAt: now - 7_200,
        message: 'Certificate renews next week',
    });
    for (let index = 0; index < 40; index++) {
        installation.seedEntry(email, {
            connectionId: codex,
            startedAt: now - 3_600 + index,
            message: `Read alert ${index + 1}`,
            readAt: now,
        });
    }

    await page.goto('/inbox');
    await page.waitForSelector('main[data-screen=inbox]');
    assert.equal(await row(page, older).count(), 0);
    await page.route('**/inbox/read', (route) => route.abort('failed'), { times: 1 });
    await page.getByRole('button', { name: 'Mark all as read' }).click();
    await page.getByText('Couldn’t mark as read. Try again.').waitFor();
    assert.equal(installation.entryReadAt(older), null);
    await page.getByRole('button', { name: 'Mark all as read' }).waitFor();

    await context.close();
});
