import assert from 'node:assert/strict';
import { after, before, test } from 'node:test';
import { type Browser, chromium } from 'playwright';
import { Installation, password } from './installation.ts';

let browser: Browser;
let installation: Installation;

before(async () => {
    installation = new Installation(Number(process.env.OS_BROWSER_INBOX_PORT ?? 8691));
    await installation.start();
    browser = await chromium.launch();
});

after(async () => {
    await browser?.close();
    await installation?.stop();
});

void test('home previews inbox, renders safe markdown and claims, and uses a flat desktop side panel', async () => {
    const email = 'inbox-view@example.com';
    const { context, page } = await installation.signedInPage(browser, email, 'Ana Ruiz', { width: 1280, height: 800 });

    const claude = installation.seedConnection(email, { client: 'claude-ai', name: 'Claude on iPhone' });
    const now = Math.floor(Date.now() / 1000);

    const entryId = installation.seedEntry(email, {
        connectionId: claude,
        outcome: 'succeeded',
        purpose: 'Weekly deploy digest',
        session: 'deploy-19',
        startedAt: now - 60,
        message: 'Release 4.2 shipped cleanly',
        details: [
            '## Summary',
            '- All checks green',
            '- [Safe link](https://example.com/release)',
            '- [Bad link](javascript:alert(1))',
            '![Remote tracker](https://evil.example/pixel.png)',
            '<script>window.__xss = true;</script>',
        ].join('\n'),
    });

    await page.reload();
    await page.waitForSelector('main[data-screen=home]');

    await page.getByText('Release 4.2 shipped cleanly').waitFor();
    await page.getByRole('link', { name: /Open Inbox/ }).click();
    await page.waitForSelector('main[data-screen=inbox]');

    await page.getByRole('button', { name: /Release 4\.2 shipped cleanly/ }).click();
    await page.waitForURL(new RegExp(`/inbox/${entryId}$`));

    const panel = page.locator('aside');
    await panel.getByText('Verified by OS', { exact: true }).waitFor();
    await panel.getByText('Not verified by OS', { exact: true }).waitFor();
    await panel.getByText('Weekly deploy digest').waitFor();
    await panel.getByText('deploy-19').waitFor();
    await panel.getByText('Remote tracker').waitFor();

    const safeHref = await panel.getByRole('link', { name: 'Safe link' }).getAttribute('href');
    assert.equal(safeHref, 'https://example.com/release');
    assert.equal(await panel.locator('a[href^="javascript:"]').count(), 0);
    assert.equal(await panel.locator('img').count(), 0);
    assert.equal(await panel.locator('script').count(), 0);
    assert.equal(await page.evaluate(() => (window as { __xss?: boolean }).__xss ?? false), false);

    const panelShadow = await panel.evaluate((element) => getComputedStyle(element).boxShadow);
    const hasDropShadow = panelShadow
        .split(/,(?![^(]*\))/)
        .some((layer) => !layer.includes('0px 0px 0px 0px') && !layer.includes('0px 0px 0px 1px'));
    assert.equal(hasDropShadow, false);

    await context.close();
});

void test('users can allow notifications from a refused inbox entry and manage permissions in connections', async () => {
    const email = 'grants-ui@example.com';
    const { context, page } = await installation.signedInPage(browser, email, 'Luis Gomez');

    const active = installation.seedConnection(email, { client: 'codex', name: 'Codex CLI' });
    const ended = installation.seedConnection(email, {
        client: 'claude-ai',
        name: 'Old Claude',
        revoked: true,
    });
    const refusedId = installation.seedEntry(email, {
        connectionId: active,
        outcome: 'refused',
        reason: 'not_granted',
        message: 'Tests finished on feature branch',
    });

    await page.goto(`/inbox/${refusedId}`);
    await page.waitForSelector('main[data-screen=inbox]');

    const dialog = page.getByRole('dialog');
    const inlineSwitch = dialog.getByRole('switch', { name: 'Send you notifications' });
    assert.equal(await inlineSwitch.getAttribute('aria-checked'), 'false');

    await page.route(
        `**/connections/${active}/grants/notifications.send`,
        (route) => route.fulfill({ status: 500, body: 'Server error' }),
        { times: 1 },
    );
    await inlineSwitch.click();
    await dialog.getByRole('alert').waitFor();
    assert.equal(await inlineSwitch.getAttribute('aria-checked'), 'false');
    assert.equal(installation.grantMode(active, 'notifications.send'), null);

    await inlineSwitch.click();
    await page.waitForFunction(
        () => document.querySelector('[role=dialog] [role=switch]')?.getAttribute('aria-checked') === 'true',
    );
    assert.equal(installation.grantMode(active, 'notifications.send'), 'allow');

    await page.goto(`/connections/${active}`);
    await page.waitForSelector('main[data-screen=connections]');
    const connDialog = page.getByRole('dialog');
    const connSwitch = connDialog.getByRole('switch', { name: 'Send you notifications' });
    assert.equal(await connSwitch.getAttribute('aria-checked'), 'true');
    await connSwitch.click();
    await page.waitForFunction(
        () => document.querySelector('[role=dialog] [role=switch]')?.getAttribute('aria-checked') === 'false',
    );
    assert.equal(installation.grantMode(active, 'notifications.send'), null);

    await page.goto(`/connections/${ended}`);
    await page.waitForSelector('main[data-screen=connections]');
    const endedDialog = page.getByRole('dialog');
    await endedDialog.getByText('Ended connections can’t be given permissions.').waitFor();
    assert.equal(await endedDialog.getByRole('switch').count(), 0);

    await context.close();
});

void test('a logged-out deep link to an inbox entry returns to that entry after sign-in', async () => {
    const email = 'deeplink-ui@example.com';
    await installation.createUser(browser, email, 'Nora Diaz');
    const conn = installation.seedConnection(email, { client: 'claude-ai', name: 'Claude Desktop' });
    const entryId = installation.seedEntry(email, {
        connectionId: conn,
        outcome: 'succeeded',
        message: 'PR #34 checks are green',
    });

    const context = await browser.newContext({
        baseURL: installation.url,
        viewport: { width: 390, height: 844 },
    });
    const page = await context.newPage();
    page.setDefaultTimeout(20_000);

    await page.goto(`/inbox/${entryId}`);
    await page.waitForSelector('main[data-screen=login]');
    await page.fill('input[name=email]', email);
    await page.fill('input[name=password]', password);
    await page.press('input[name=password]', 'Enter');

    await page.waitForURL(new RegExp(`/inbox/${entryId}$`));
    await page.waitForSelector('main[data-screen=inbox]');
    const dialog = page.getByRole('dialog');
    await dialog.getByText('PR #34 checks are green').waitFor();

    await dialog.getByRole('button', { name: 'Done' }).click();
    await page.waitForURL(/\/inbox$/);
    await page.getByRole('dialog').waitFor({ state: 'hidden' });

    await context.close();
});

void test('permission switch reconciles lost responses after commit, handles offline unknown state, and preserves keyboard focus', async () => {
    const email = 'grant-recovery@example.com';
    const { context, page } = await installation.signedInPage(browser, email, 'Diego Sol');

    const conn = installation.seedConnection(email, { client: 'codex', name: 'Codex CLI' });
    const entryId = installation.seedEntry(email, {
        connectionId: conn,
        outcome: 'refused',
        reason: 'not_granted',
        message: 'Build ready',
    });

    await page.goto(`/inbox/${entryId}`);
    await page.waitForSelector('[role=dialog]');
    const dialog = page.getByRole('dialog');
    const toggle = dialog.getByRole('switch');

    await page.route(
        `**/connections/${conn}/grants/notifications.send`,
        async (route) => {
            await route.fetch({ maxRedirects: 0 });
            await route.abort('connectionreset');
        },
        { times: 1 },
    );

    await toggle.focus();
    await page.keyboard.press('Space');
    await page.waitForFunction(
        () => document.querySelector('[role=dialog] [role=switch]')?.getAttribute('aria-checked') === 'true',
    );
    assert.equal(installation.grantMode(conn, 'notifications.send'), 'allow');
    assert.equal(await dialog.getByRole('alert').count(), 0);
    assert.equal(await page.evaluate(() => document.activeElement?.getAttribute('role')), 'switch');

    await page.keyboard.press('Space');
    await page.waitForFunction(
        () => document.querySelector('[role=dialog] [role=switch]')?.getAttribute('aria-checked') === 'false',
    );
    assert.equal(installation.grantMode(conn, 'notifications.send'), null);

    await context.setOffline(true);
    await toggle.click();
    await dialog.getByRole('status').filter({ hasText: 'Status unknown' }).waitFor();
    assert.equal(await dialog.getByRole('switch').count(), 0);
    assert.equal(await dialog.getByText(/can notify you/).count(), 0);

    await context.setOffline(false);
    await dialog.getByRole('button', { name: 'Check again' }).click();
    await dialog.getByRole('switch').waitFor();
    assert.equal(await dialog.getByRole('switch').getAttribute('aria-checked'), 'false');

    const secondConn = installation.seedConnection(email, { client: 'claude-ai', name: 'Claude Desktop' });
    const now = Math.floor(Date.now() / 1000);
    const secondEntryId = installation.seedEntry(email, {
        connectionId: secondConn,
        outcome: 'refused',
        reason: 'not_granted',
        startedAt: now + 5,
        message: 'Second refused entry',
    });

    await page.goto(`/inbox/${entryId}`);
    await page.waitForSelector('[role=dialog]');
    let releaseHeld = () => {};
    const held = new Promise<void>((resolve) => {
        releaseHeld = resolve;
    });
    await page.route(
        `**/connections/${conn}/grants/notifications.send`,
        async (route) => {
            await held;
            await route.continue();
        },
        { times: 1 },
    );
    await dialog.getByRole('switch').click();
    await dialog.getByRole('status').filter({ hasText: 'Allowing…' }).waitFor();
    await dialog.getByRole('button', { name: 'Newer entry' }).click();
    await page.waitForURL(new RegExp(`/inbox/${secondEntryId}$`));
    releaseHeld();

    const secondSwitch = dialog.getByRole('switch', { name: /Claude Desktop/ });
    assert.equal(await secondSwitch.getAttribute('aria-disabled'), null);
    await secondSwitch.click();
    await page.waitForFunction(
        () => document.querySelector('[role=dialog] [role=switch]')?.getAttribute('aria-checked') === 'true',
    );
    assert.equal(installation.grantMode(secondConn, 'notifications.send'), 'allow');

    await context.close();
});

void test('load older appends entries, keeps them when opening and stepping older entries, and reports offline failures', async () => {
    const email = 'inbox-paging@example.com';
    const { context, page } = await installation.signedInPage(browser, email, 'Mara Cruz');
    const pageErrors: string[] = [];
    page.on('pageerror', (err) => pageErrors.push(err.message));

    const conn = installation.seedConnection(email, { client: 'claude-ai', name: 'Claude Desktop' });
    const baseTime = Math.floor(Date.now() / 1000) - 3600;
    let olderEntryId = 0;
    for (let index = 1; index <= 50; index += 1) {
        const id = installation.seedEntry(email, {
            connectionId: conn,
            outcome: 'succeeded',
            startedAt: baseTime + index,
            message: `Alert number ${index}`,
        });
        if (index === 5) olderEntryId = id;
    }

    await page.goto('/inbox');
    await page.waitForSelector('main[data-screen=inbox]');
    assert.equal(await page.locator('[data-entry]').count(), 40);
    await page.getByText('Alert number 50').waitFor();

    await context.setOffline(true);
    await page.getByRole('button', { name: 'Load older' }).click();
    await page.getByText('Couldn’t load older entries. Try again.').waitFor();
    assert.deepEqual(pageErrors, []);
    await context.setOffline(false);

    await page.getByRole('button', { name: 'Load older' }).click();
    await page.waitForFunction(() => document.querySelectorAll('[data-entry]').length === 50);
    await page.getByText('Alert number 50').waitFor();
    await page.getByText('Alert number 1', { exact: true }).waitFor();

    await page.locator(`[data-entry="${olderEntryId}"]`).click();
    await page.waitForSelector('[role=dialog]');
    const dialog = page.getByRole('dialog');
    await dialog.getByText('Alert number 5').waitFor();
    await dialog.getByRole('button', { name: 'Newer entry' }).click();
    await dialog.getByText('Alert number 6').waitFor();

    await dialog.getByRole('button', { name: 'Done' }).click();
    await dialog.waitFor({ state: 'hidden' });
    assert.equal(await page.locator('[data-entry]').count(), 50);

    await context.close();
});

void test('non-notification attempts never offer the notification grant switch or notification wording', async () => {
    const email = 'inbox-module-entries@example.com';
    const { context, page } = await installation.signedInPage(browser, email, 'Diego Solis');
    const conn = installation.seedConnection(email, { client: 'claude-ai', name: 'Atlas' });
    const now = Math.floor(Date.now() / 1000);
    const refusedId = installation.seedEntry(email, {
        connectionId: conn,
        capability: 'probe.write',
        outcome: 'refused',
        reason: 'not_granted',
        startedAt: now,
    });
    const succeededId = installation.seedEntry(email, {
        connectionId: conn,
        capability: 'probe.write',
        outcome: 'succeeded',
        startedAt: now - 10,
    });
    const invalidId = installation.seedEntry(email, {
        connectionId: conn,
        capability: 'probe.write',
        outcome: 'failed',
        reason: 'invalid_input',
        startedAt: now - 20,
    });

    await page.goto(`/inbox/${refusedId}`);
    const dialog = page.getByRole('dialog');
    await dialog.waitFor();
    assert.equal(await dialog.getByRole('switch').count(), 0);
    const refusedText = await dialog.innerText();
    assert.ok(!refusedText.includes('notify you'), refusedText);
    assert.ok(!refusedText.includes('send you notifications'), refusedText);
    await dialog.getByText('OS refused this').waitFor();

    await page.goto(`/inbox/${succeededId}`);
    await dialog.waitFor();
    const succeededText = await dialog.innerText();
    assert.ok(!succeededText.includes('Sent'), succeededText);
    await dialog.getByText('Succeeded').waitFor();

    await page.goto(`/inbox/${invalidId}`);
    await dialog.waitFor();
    const invalidText = await dialog.innerText();
    assert.ok(!invalidText.includes('notification parameters'), invalidText);

    await context.close();
});

void test('a connection sheet shows that connection’s own latest entries from Home, Connections, and a direct link', async () => {
    const email = 'connection-latest@example.com';
    const { context, page } = await installation.signedInPage(browser, email, 'Ana Ruiz');
    const quiet = installation.seedConnection(email, { client: 'claude-ai', name: 'Claude Desktop' });
    const busy = installation.seedConnection(email, { client: 'codex', name: 'Codex CLI' });
    const now = Math.floor(Date.now() / 1000);
    const backup = installation.seedEntry(email, {
        connectionId: quiet,
        startedAt: now - 7200,
        message: 'Nightly backup finished',
    });
    const builds = Array.from({ length: 21 }, (_, index) =>
        installation.seedEntry(email, {
            connectionId: busy,
            startedAt: now - 3600 + index,
            message: `Codex build ${index + 1} passed`,
        }),
    );
    const dialog = page.getByRole('dialog');

    async function latestShown(expected: number[]) {
        await dialog.getByText('Latest in Inbox').waitFor();
        const links = dialog.locator('a[href^="/inbox/"]');
        await page.waitForFunction(
            (count) => document.querySelectorAll('[role=dialog] a[href^="/inbox/"]').length === count,
            expected.length,
        );
        const hrefs = await links.evaluateAll((anchors) => anchors.map((anchor) => anchor.getAttribute('href')));
        assert.deepEqual(
            hrefs,
            expected.map((id) => `/inbox/${id}`),
        );
    }

    async function closeSheet() {
        await dialog.getByRole('button', { name: 'Done' }).click();
        await dialog.waitFor({ state: 'hidden' });
    }

    await page.reload();
    await page.waitForSelector('main[data-screen=home]');
    await page.locator(`[data-connection="${quiet}"]`).click();
    await latestShown([backup]);
    await closeSheet();

    await page.goto('/connections');
    await page.waitForSelector('main[data-screen=connections]');
    await page.locator(`[data-connection="${quiet}"]`).click();
    await latestShown([backup]);
    await closeSheet();

    await page.goto(`/connections/${busy}`);
    await page.waitForSelector('main[data-screen=connections]');
    await latestShown([builds[20], builds[19]]);
    await closeSheet();
    await page.locator(`[data-connection="${quiet}"]`).click();
    await latestShown([backup]);

    const newer = installation.seedEntry(email, {
        connectionId: quiet,
        startedAt: now + 60,
        message: 'Morning summary ready',
    });
    const notifySwitch = dialog.getByRole('switch', { name: 'Allow Claude Desktop to send you notifications' });
    await notifySwitch.click();
    await latestShown([newer, backup]);

    await context.close();
});

void test('keyboard focus stays on Done in the connection sheet when a revocation answers after its alert closes', async () => {
    const email = 'revoke-focus@example.com';
    const { context, page } = await installation.signedInPage(browser, email, 'Iris Vega', {
        width: 1280,
        height: 800,
    });
    const codex = installation.seedConnection(email, { client: 'codex', name: 'Codex CLI' });
    await page.route(`**/connections/${codex}/revocation`, async (route) => {
        await new Promise((resolve) => setTimeout(resolve, 300));
        await route.continue();
    });
    const focused = () =>
        page.evaluate(() => ({
            text: document.activeElement === document.body ? '<body>' : document.activeElement?.textContent?.trim(),
            inSheet: Boolean(document.activeElement?.closest('[role=dialog]')),
        }));

    await page.goto(`/connections/${codex}`);
    const sheet = page.getByRole('dialog', { name: 'Codex CLI' });
    const alert = page.getByRole('alertdialog');
    const revokeConnection = sheet.getByRole('button', { name: 'Revoke connection' });

    await revokeConnection.focus();
    await page.keyboard.press('Enter');
    await alert.getByRole('button', { name: 'Cancel' }).focus();
    await page.keyboard.press('Enter');
    await alert.waitFor({ state: 'hidden' });
    assert.deepEqual(await focused(), { text: 'Revoke connection', inSheet: true });

    await page.keyboard.press('Enter');
    await alert.getByRole('button', { name: 'Revoke' }).focus();
    const answered = page.waitForResponse(`**/connections/${codex}/revocation`);
    await page.keyboard.press('Enter');
    await alert.waitFor({ state: 'hidden' });
    await answered;
    await revokeConnection.waitFor({ state: 'detached' });
    await sheet.getByText('This connection can’t be used again.', { exact: false }).waitFor();
    assert.deepEqual(await focused(), { text: 'Done', inSheet: true });

    await context.close();
});

void test('short mobile screens size to their content instead of stretching to viewport height', async () => {
    const email = 'short-screens@example.com';
    const { context, page } = await installation.signedInPage(browser, email, 'Sol Navarro', {
        width: 390,
        height: 844,
    });

    async function assertNotScrollable(path: string, screen: string) {
        await page.goto(path);
        await page.waitForSelector(`main[data-screen=${screen}]`);
        const metrics = await page.evaluate(() => {
            window.scrollTo(0, 300);
            const main = document.querySelector('main');
            return {
                bodyHeight: document.body.getBoundingClientRect().height,
                mainHeight: main ? main.getBoundingClientRect().height : 0,
                innerHeight: window.innerHeight,
                scrollHeight: document.documentElement.scrollHeight,
                clientHeight: document.documentElement.clientHeight,
                scrollY: window.scrollY,
            };
        });
        assert.ok(
            metrics.bodyHeight < metrics.innerHeight,
            `${path}: body height ${metrics.bodyHeight} should stay below viewport ${metrics.innerHeight}`,
        );
        assert.ok(
            metrics.mainHeight < metrics.innerHeight,
            `${path}: main height ${metrics.mainHeight} should stay below viewport ${metrics.innerHeight}`,
        );
        assert.equal(metrics.scrollHeight, metrics.clientHeight, `${path}: should not overflow vertically`);
        assert.equal(metrics.scrollY, 0, `${path}: should not scroll`);
    }

    await assertNotScrollable('/inbox', 'inbox');
    await assertNotScrollable('/spaces', 'spaces');
    await assertNotScrollable('/connections', 'connections');

    const conn = installation.seedConnection(email, { client: 'claude-ai', name: 'Claude Desktop' });
    const now = Math.floor(Date.now() / 1000);
    for (let index = 1; index <= 20; index += 1) {
        installation.seedEntry(email, {
            connectionId: conn,
            outcome: 'succeeded',
            startedAt: now - index * 60,
            message: `Scrollable entry ${index}`,
        });
    }

    await page.goto('/inbox');
    await page.waitForSelector('main[data-screen=inbox]');
    const scrollable = await page.evaluate(() => {
        window.scrollTo(0, 200);
        return {
            scrollHeight: document.documentElement.scrollHeight,
            clientHeight: document.documentElement.clientHeight,
            scrollY: window.scrollY,
        };
    });
    assert.ok(scrollable.scrollHeight > scrollable.clientHeight);
    assert.ok(scrollable.scrollY > 0);

    await context.close();

    const guest = await browser.newContext({
        baseURL: installation.url,
        viewport: { width: 390, height: 844 },
    });
    const loginPage = await guest.newPage();
    await loginPage.goto('/login');
    await loginPage.waitForSelector('main[data-screen=login]');
    const loginMetrics = await loginPage.evaluate(() => {
        window.scrollTo(0, 300);
        const main = document.querySelector('main');
        return {
            bodyHeight: document.body.getBoundingClientRect().height,
            mainHeight: main ? main.getBoundingClientRect().height : 0,
            innerHeight: window.innerHeight,
            scrollHeight: document.documentElement.scrollHeight,
            clientHeight: document.documentElement.clientHeight,
            scrollY: window.scrollY,
        };
    });
    assert.ok(loginMetrics.bodyHeight < loginMetrics.innerHeight);
    assert.ok(loginMetrics.mainHeight < loginMetrics.innerHeight);
    assert.equal(loginMetrics.scrollHeight, loginMetrics.clientHeight);
    assert.equal(loginMetrics.scrollY, 0);
    await guest.close();
});
