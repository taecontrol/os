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

async function signedInPage(
    email: string,
    name: string,
    viewport: { width: number; height: number } = { width: 390, height: 844 },
) {
    await installation.createUser(browser, email, name);
    const context = await browser.newContext({
        baseURL: installation.url,
        viewport,
    });
    const page = await context.newPage();
    page.setDefaultTimeout(20_000);
    await page.goto('/login');
    await page.fill('input[name=email]', email);
    await page.fill('input[name=password]', password);
    await page.press('input[name=password]', 'Enter');
    await page.waitForSelector('main[data-screen=home]');
    return { context, page };
}

void test('home previews inbox, renders safe markdown and claims, and uses a flat desktop side panel', async () => {
    const email = 'inbox-view@example.com';
    const { context, page } = await signedInPage(email, 'Ana Ruiz', { width: 1280, height: 800 });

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
    const { context, page } = await signedInPage(email, 'Luis Gomez', { width: 390, height: 844 });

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
