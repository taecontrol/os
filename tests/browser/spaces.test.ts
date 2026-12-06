import assert from 'node:assert/strict';
import { join } from 'node:path';
import { after, before, test } from 'node:test';
import { type Browser, type Page, chromium } from 'playwright';
import { Installation, password } from './installation.ts';

let browser: Browser;
let installation: Installation;
let plain: Installation;

before(async () => {
    installation = new Installation(Number(process.env.OS_BROWSER_SPACES_PORT ?? 8693), { probe: true });
    plain = new Installation(Number(process.env.OS_BROWSER_PLAIN_PORT ?? 8694));
    await Promise.all([installation.start(), plain.start()]);
    browser = await chromium.launch();
});

after(async () => {
    await browser?.close();
    await installation?.stop();
    await plain?.stop();
});

async function signedInPage(
    on: Installation,
    email: string,
    name: string,
    viewport: { width: number; height: number } = { width: 390, height: 844 },
) {
    await on.createUser(browser, email, name);
    const context = await browser.newContext({ baseURL: on.url, viewport });
    const page = await context.newPage();
    page.setDefaultTimeout(20_000);
    await page.goto('/login');
    await page.fill('input[name=email]', email);
    await page.fill('input[name=password]', password);
    await page.press('input[name=password]', 'Enter');
    await page.waitForSelector('main[data-screen=home]');
    return { context, page };
}

async function shot(page: Page, name: string) {
    const folder = process.env.OS_BROWSER_SHOTS;
    if (folder) {
        await page.waitForTimeout(260);
        await page.screenshot({ path: join(folder, `${name}.png`) });
    }
}

async function until(check: () => boolean) {
    const deadline = Date.now() + 10_000;
    while (!check()) {
        if (Date.now() > deadline) throw new Error('the database never reached the expected state');
        await new Promise((resolve) => setTimeout(resolve, 50));
    }
}

void test('users create, rename, and delete Spaces, and duplicate names are refused', async () => {
    const email = 'spaces-crud@example.com';
    const { context, page } = await signedInPage(installation, email, 'Ana Ruiz');

    await page.getByText('No Spaces yet').waitFor();
    await page.getByText('New Spaces start closed until you grant access.').waitFor();
    await page.getByRole('button', { name: 'New Space' }).click();
    const sheet = page.getByRole('dialog');
    await sheet.getByRole('heading', { name: 'New Space' }).waitFor();
    await sheet.getByPlaceholder('Personal, Work…').fill('  Mamasan ');
    await sheet.getByRole('button', { name: 'Create Space' }).click();
    await page.waitForURL(/\/spaces\/\d+$/);
    await page.getByRole('dialog').getByRole('heading', { name: 'Mamasan' }).waitFor();
    await page.getByRole('dialog').getByText('No connections').waitFor();
    const renameBox = await page.getByRole('dialog').getByRole('button', { name: 'Rename' }).boundingBox();
    assert.ok(renameBox && renameBox.height >= 44, `Rename height was ${renameBox?.height}`);
    await shot(page, 'space-detail-new');
    await page.getByRole('dialog').getByRole('button', { name: 'Done' }).click();
    await page.getByRole('dialog').waitFor({ state: 'hidden' });
    await page.waitForURL(/\/spaces$/);
    await page.getByText('Closed').waitFor();

    await page.getByRole('button', { name: 'New Space' }).click();
    await page.getByRole('dialog').getByPlaceholder('Personal, Work…').fill('MAMASAN');
    await page.getByRole('dialog').getByRole('button', { name: 'Create Space' }).click();
    await page.getByRole('dialog').getByText('You already have a Space named “Mamasan”.').waitFor();
    await shot(page, 'space-duplicate');
    await page.getByRole('dialog').getByRole('button', { name: 'Cancel' }).click();
    await page.getByRole('dialog').waitFor({ state: 'hidden' });
    assert.deepEqual(installation.spaceNames(email), ['Mamasan']);

    await page.getByRole('button', { name: /^Mamasan/ }).click();
    await page.getByRole('dialog').getByRole('button', { name: 'Rename' }).click();
    const rename = page.getByRole('dialog');
    await rename.getByRole('heading', { name: 'Rename Space' }).waitFor();
    await rename.getByText('Existing access stays intact.').waitFor();
    await rename.getByPlaceholder('Personal, Work…').fill('Mamasan Studio');
    await rename.getByRole('button', { name: 'Save' }).click();
    await page.getByRole('dialog').getByRole('heading', { name: 'Mamasan Studio' }).waitFor();
    assert.deepEqual(installation.spaceNames(email), ['Mamasan Studio']);

    await page.getByRole('dialog').getByRole('button', { name: 'Delete Space' }).click();
    const alert = page.getByRole('alertdialog');
    await alert.getByText('Delete “Mamasan Studio”?').waitFor();
    await alert
        .getByText('Permanently deletes everything in this Space and removes agent access. Inbox history is kept.')
        .waitFor();
    await shot(page, 'space-delete-alert');
    await alert.getByRole('button', { name: 'Cancel' }).click();
    await alert.waitFor({ state: 'hidden' });
    assert.deepEqual(installation.spaceNames(email), ['Mamasan Studio']);

    await page.getByRole('dialog').getByRole('button', { name: 'Delete Space' }).click();
    await page.getByRole('alertdialog').getByRole('button', { name: 'Delete' }).click();
    await page.waitForURL(/\/spaces$/);
    await page.getByText('No Spaces yet').waitFor();
    await shot(page, 'spaces-empty');
    assert.deepEqual(installation.spaceNames(email), []);

    await page.goBack();
    await page.waitForTimeout(400);
    assert.equal(await page.getByRole('dialog').count(), 0);

    await context.close();
});

void test('users give a connection access to a Space and remove it from the Space', async () => {
    const email = 'spaces-access@example.com';
    const { context, page } = await signedInPage(installation, email, 'Ana Ruiz');
    const claude = installation.seedConnection(email, { client: 'claude-ai', name: 'Claude on iPhone' });
    installation.seedConnection(email, { client: 'codex', name: 'Old laptop', revoked: true });
    const mamasan = installation.seedSpace(email, 'Mamasan');
    installation.seedSpace(email, 'Personal');

    await page.goto('/spaces');
    await page.getByText('Closed').waitFor();
    await page.getByRole('button', { name: /^Mamasan/ }).click();
    const sheet = page.getByRole('dialog');
    await sheet.getByText('Who has access').waitFor();
    await sheet.getByRole('button', { name: 'Give a connection access' }).click();
    await sheet.getByRole('heading', { name: 'Choose a connection' }).waitFor();
    await sheet.getByText('Ended connections aren’t shown.').waitFor();
    assert.equal(await sheet.getByText('Old laptop').count(), 0);
    await sheet.getByRole('button', { name: /Claude on iPhone/ }).click();

    await sheet.getByRole('heading', { name: 'Claude on iPhone' }).waitFor();
    const write = sheet.getByRole('switch', { name: 'Write notes in Mamasan for Claude on iPhone' });
    assert.equal(await write.getAttribute('aria-checked'), 'false');
    await write.click();
    await until(() => installation.spaceGrants(claude, mamasan).includes('probe.write'));
    await sheet.getByRole('switch', { name: 'Write notes in Mamasan for Claude on iPhone', checked: true }).waitFor();
    await sheet.getByRole('button', { name: 'Remove access' }).waitFor();
    await shot(page, 'pair-editor');

    await sheet.getByRole('button', { name: 'Mamasan' }).click();
    await sheet.getByRole('button', { name: /Claude on iPhone.*Write notes/ }).waitFor();
    await sheet.getByRole('button', { name: 'Done' }).click();
    await sheet.waitFor({ state: 'hidden' });
    await page.getByText('Open to agents').waitFor();
    await page.getByRole('button', { name: /Mamasan.*Claude on iPhone/ }).waitFor();
    await shot(page, 'spaces-open-and-closed');

    await page.getByRole('button', { name: /^Mamasan/ }).click();
    await sheet.getByRole('button', { name: /Claude on iPhone/ }).click();
    await sheet.getByRole('button', { name: 'Remove access' }).click();
    await sheet.getByText('No connections').waitFor();
    assert.deepEqual(installation.spaceGrants(claude, mamasan), []);

    await context.close();
});

void test('the connection sheet lists Space access and grants a Space per capability', async () => {
    const email = 'spaces-connection@example.com';
    const { context, page } = await signedInPage(installation, email, 'Ana Ruiz');
    const claude = installation.seedConnection(email, { client: 'claude-ai', name: 'Claude on iPhone' });
    const ended = installation.seedConnection(email, { client: 'codex', name: 'Old laptop', revoked: true });
    const mamasan = installation.seedSpace(email, 'Mamasan');
    const personal = installation.seedSpace(email, 'Personal');
    installation.seedSpaceGrant(email, { connectionId: claude, spaceId: mamasan, capability: 'probe.write' });

    await page.reload();
    await page.getByText('2 Spaces · 1 open').waitFor();
    await page.locator(`[data-connection="${claude}"]`).click();
    const sheet = page.getByRole('dialog');
    await sheet.getByText('Space access').waitFor();
    await sheet.getByText('1 of 2').waitFor();
    await sheet.getByRole('button', { name: /Mamasan.*Write notes/ }).waitFor();
    await shot(page, 'connection-space-access');

    await sheet.getByRole('button', { name: 'Give access to a Space' }).click();
    await sheet.getByRole('heading', { name: 'Choose a Space' }).waitFor();
    assert.equal(await sheet.getByRole('button', { name: 'Mamasan' }).count(), 0);
    await sheet.getByRole('button', { name: 'Personal' }).click();
    await sheet.getByRole('heading', { name: 'Personal' }).waitFor();
    await sheet.getByRole('switch', { name: 'Read notes in Personal for Claude on iPhone' }).click();
    await until(() => installation.spaceGrants(claude, personal).includes('probe.read'));
    await sheet.getByRole('button', { name: 'Claude on iPhone' }).click();
    await sheet.getByRole('button', { name: /Personal.*Read notes/ }).waitFor();
    await sheet.getByText('2 of 2').waitFor();
    assert.equal(await sheet.getByRole('button', { name: 'Give access to a Space' }).count(), 0);
    await sheet.getByRole('button', { name: 'Done' }).click();

    await page.goto('/connections');
    await page.locator(`[data-connection="${ended}"]`).click();
    await page.getByRole('dialog').getByText('Ended connections can’t access Spaces.').waitFor();

    await context.close();
});

void test('the Inbox names the Space of each verified attempt and marks deleted Spaces', async () => {
    const email = 'spaces-inbox@example.com';
    const { context, page } = await signedInPage(installation, email, 'Ana Ruiz');
    const claude = installation.seedConnection(email, { client: 'claude-ai', name: 'Claude on iPhone' });
    const mamasan = installation.seedSpace(email, 'Mamasan');
    const now = Math.floor(Date.now() / 1000);
    const live = installation.seedEntry(email, {
        connectionId: claude,
        capability: 'probe.write',
        startedAt: now - 60,
        spaceId: mamasan,
        spaceName: 'Mamasan',
    });
    const gone = installation.seedEntry(email, {
        connectionId: claude,
        capability: 'probe.write',
        startedAt: now - 120,
        spaceId: mamasan + 1000,
        spaceName: 'Old Client',
    });
    installation.seedEntry(email, {
        connectionId: claude,
        capability: 'probe.write',
        outcome: 'refused',
        reason: 'not_granted',
        startedAt: now - 180,
    });

    await page.goto('/inbox');
    const liveRow = page.locator(`[data-entry="${live}"]`);
    assert.match((await liveRow.innerText()).replace(/\s+/g, ' '), /Write notes in Mamasan/);
    const goneRow = page.locator(`[data-entry="${gone}"]`);
    assert.match((await goneRow.innerText()).replace(/\s+/g, ' '), /Write notes in Old Client \(deleted\)/);
    await shot(page, 'inbox-spaces');

    await goneRow.click();
    const detail = page.getByRole('dialog');
    await detail.getByText('Old Client (deleted)').waitFor();
    await detail.getByText('Deleted Space. Activity history is kept.').waitFor();
    await detail.getByRole('button', { name: 'Done' }).click();
    await detail.waitFor({ state: 'hidden' });

    await liveRow.click();
    await page
        .getByRole('dialog')
        .getByRole('link', { name: /Space Mamasan/ })
        .click();
    await page.waitForURL(new RegExp(`/spaces/${mamasan}$`));
    await page.getByRole('dialog').getByRole('heading', { name: 'Mamasan' }).waitFor();

    await context.close();
});

void test('an OS without Space modules keeps Space CRUD and hides Space access', async () => {
    const email = 'spaces-plain@example.com';
    const { context, page } = await signedInPage(plain, email, 'Ana Ruiz');
    const claude = plain.seedConnection(email, { client: 'claude-ai', name: 'Claude on iPhone' });

    await page.goto('/spaces');
    await page.getByRole('button', { name: 'New Space' }).click();
    await page.getByRole('dialog').getByPlaceholder('Personal, Work…').fill('Personal');
    await page.getByRole('dialog').getByRole('button', { name: 'Create Space' }).click();
    await page.getByRole('dialog').getByRole('heading', { name: 'Personal' }).waitFor();
    assert.equal(await page.getByRole('dialog').getByText('Who has access').count(), 0);
    await page.getByRole('dialog').getByRole('button', { name: 'Done' }).click();

    await page.goto('/');
    await page.getByText('1 Space · all closed').waitFor();
    await page.locator(`[data-connection="${claude}"]`).click();
    await page.getByRole('dialog').getByText('Send you notifications').waitFor();
    await page.waitForLoadState('networkidle');
    assert.equal(await page.getByRole('dialog').getByText('Space access').count(), 0);

    await context.close();
});

void test('rapid grant toggles, dropped responses, fresh connection reads, inline create, and paused modules recover cleanly', async () => {
    const email = 'spaces-recovery@example.com';
    const { context, page } = await signedInPage(installation, email, 'Ana Ruiz');
    const claude = installation.seedConnection(email, { client: 'claude-ai', name: 'Claude on iPhone' });

    await page.reload();
    await page.locator(`[data-connection="${claude}"]`).click();
    const sheet = page.getByRole('dialog');
    await sheet.getByRole('button', { name: 'Create a Space' }).click();
    await sheet.getByRole('heading', { name: 'New Space' }).waitFor();
    await sheet.getByPlaceholder('Personal, Work…').fill('Mamasan');
    await sheet.getByRole('button', { name: 'Create Space' }).click();
    await sheet.getByRole('heading', { name: 'Mamasan' }).waitFor();

    const writeSwitch = sheet.getByRole('switch', { name: 'Write notes in Mamasan for Claude on iPhone' });
    const readSwitch = sheet.getByRole('switch', { name: 'Read notes in Mamasan for Claude on iPhone' });
    await writeSwitch.click();
    await readSwitch.click();
    const mamasanId = Number(
        installation.spaceNames(email).length > 0
            ? await page.evaluate(async (cid) => {
                  const res = await fetch(`/connections/${cid}/spaces`, { headers: { Accept: 'application/json' } });
                  const data = (await res.json()) as { spaces: { id: number }[] };
                  return data.spaces[0].id;
              }, claude)
            : 0,
    );
    await until(() => {
        const grants = installation.spaceGrants(claude, mamasanId);
        return grants.includes('probe.write') && grants.includes('probe.read');
    });

    await page.route(`**/connections/${claude}/spaces/${mamasanId}/grants/probe.write`, async (route) => {
        if (route.request().method() === 'DELETE') {
            await new Promise((resolve) => setTimeout(resolve, 200));
        }
        await route.continue();
    });
    await writeSwitch.click();
    await readSwitch.click();
    await sheet.getByRole('button', { name: 'Done' }).click();
    await until(() => installation.spaceGrants(claude, mamasanId).length === 0);
    await page.unroute(`**/connections/${claude}/spaces/${mamasanId}/grants/probe.write`);
    await sheet.getByRole('button', { name: 'Give access to a Space' }).click();
    await sheet.getByRole('button', { name: 'Mamasan' }).click();

    let droppedOnce = false;
    await page.route(`**/connections/${claude}/spaces/${mamasanId}/grants/probe.write`, async (route) => {
        if (!droppedOnce && route.request().method() === 'PUT') {
            droppedOnce = true;
            await route.fetch();
            await route.abort('failed');
            return;
        }
        await route.continue();
    });
    await writeSwitch.click();
    await until(() => installation.spaceGrants(claude, mamasanId).includes('probe.write'));
    await sheet.getByRole('switch', { name: 'Write notes in Mamasan for Claude on iPhone', checked: true }).waitFor();
    await page.unroute(`**/connections/${claude}/spaces/${mamasanId}/grants/probe.write`);

    await sheet.getByRole('button', { name: 'Done' }).click();
    await sheet.getByRole('button', { name: /Mamasan.*Write notes/ }).waitFor();
    await sheet.getByRole('button', { name: 'Done' }).click();
    await sheet.waitFor({ state: 'hidden' });

    await page.locator(`[data-connection="${claude}"]`).click();
    await sheet.getByText('1 of 1').waitFor();
    await sheet.getByRole('button', { name: 'Done' }).click();
    await sheet.waitFor({ state: 'hidden' });

    let failOnce = true;
    await page.route(`**/connections/${claude}/spaces`, async (route) => {
        if (failOnce) {
            failOnce = false;
            await route.abort('failed');
            return;
        }
        await route.continue();
    });
    await page.locator(`[data-connection="${claude}"]`).click();
    const tryAgain = sheet.getByRole('button', { name: 'Try again' });
    await tryAgain.waitFor();
    const retryBox = await tryAgain.boundingBox();
    assert.ok(retryBox && retryBox.height >= 44, `Try again height was ${retryBox?.height}`);
    await tryAgain.click();
    await sheet.getByText('1 of 1').waitFor();
    await page.unroute(`**/connections/${claude}/spaces`);
    await sheet.getByRole('button', { name: 'Done' }).click();
    await sheet.waitFor({ state: 'hidden' });

    installation.setModule('probe', false);
    try {
        await page.reload();
        await page.getByText('1 Space · paused').waitFor();
        await page.goto('/spaces');
        await page.getByRole('button', { name: /^Mamasan/ }).click();
        await sheet.getByText('Turned off on this OS').waitFor();
        assert.equal(await sheet.getByRole('button', { name: 'Give a connection access' }).count(), 0);
        await shot(page, 'space-paused');
    } finally {
        installation.setModule('probe', true);
    }

    const secondTab = await context.newPage();
    await page.goto('/spaces');
    await page.getByRole('button', { name: /^Mamasan/ }).click();
    await sheet.getByRole('button', { name: /Claude on iPhone/ }).click();
    await secondTab.goto('/spaces');
    await secondTab.getByRole('button', { name: /^Mamasan/ }).click();
    await secondTab.getByRole('dialog').getByRole('button', { name: 'Delete Space' }).click();
    await secondTab.getByRole('alertdialog').getByRole('button', { name: 'Delete' }).click();
    await secondTab.getByText('No Spaces yet').waitFor();
    await secondTab.close();

    await sheet.getByRole('switch', { name: 'Read notes in Mamasan for Claude on iPhone' }).click();
    await page.getByText('This Space was deleted.').waitFor();
    await page.getByText('No Spaces yet').waitFor();
    assert.equal(await page.getByRole('button', { name: /^Mamasan/ }).count(), 0);

    await context.close();
});
