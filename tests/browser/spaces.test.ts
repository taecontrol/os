import assert from 'node:assert/strict';
import { join } from 'node:path';
import { after, before, test } from 'node:test';
import { type Browser, type Page, chromium } from 'playwright';
import { Installation } from './installation.ts';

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
    const { context, page } = await installation.signedInPage(browser, email, 'Ana Ruiz');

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
    const { context, page } = await installation.signedInPage(browser, email, 'Ana Ruiz');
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
    const { context, page } = await installation.signedInPage(browser, email, 'Ana Ruiz');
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
    const { context, page } = await installation.signedInPage(browser, email, 'Ana Ruiz');
    const claude = installation.seedConnection(email, { client: 'claude-ai', name: 'Claude on iPhone' });
    const mamasan = installation.seedSpace(email, 'Mamasan');
    const now = Math.floor(Date.now() / 1000);
    const live = installation.seedEntry(email, {
        connectionId: claude,
        capability: 'probe.write',
        tool: 'write_probe_note',
        startedAt: now - 60,
        spaceId: mamasan,
        spaceName: 'Mamasan',
    });
    const conflict = installation.seedEntry(email, {
        connectionId: claude,
        capability: 'probe.write',
        tool: 'delete_probe_note',
        outcome: 'failed',
        reason: 'version_conflict',
        startedAt: now - 90,
        spaceId: mamasan,
        spaceName: 'Mamasan',
    });
    const missing = installation.seedEntry(email, {
        connectionId: claude,
        capability: 'probe.read',
        tool: 'list_probe_notes',
        outcome: 'failed',
        reason: 'not_found',
        startedAt: now - 105,
    });
    const gone = installation.seedEntry(email, {
        connectionId: claude,
        capability: 'probe.write',
        tool: 'write_probe_note',
        startedAt: now - 120,
        spaceId: mamasan + 1000,
        spaceName: 'Old Client',
    });
    const retired = installation.seedEntry(email, {
        connectionId: claude,
        capability: 'retired.write',
        tool: 'write_probe_note',
        startedAt: now - 150,
    });
    installation.seedEntry(email, {
        connectionId: claude,
        capability: 'probe.write',
        tool: 'delete_probe_note',
        outcome: 'refused',
        reason: 'not_granted',
        startedAt: now - 180,
    });

    await page.goto('/inbox');
    const liveRow = page.locator(`[data-entry="${live}"]`);
    assert.match((await liveRow.innerText()).replace(/\s+/g, ' '), /Write a probe note in Mamasan/);
    const conflictRow = page.locator(`[data-entry="${conflict}"]`);
    assert.match(
        (await conflictRow.innerText()).replace(/\s+/g, ' '),
        /Delete a probe note in Mamasan.*Version did not match/,
    );
    const missingRow = page.locator(`[data-entry="${missing}"]`);
    assert.match((await missingRow.innerText()).replace(/\s+/g, ' '), /List probe notes.*Item not found/);
    const goneRow = page.locator(`[data-entry="${gone}"]`);
    assert.match((await goneRow.innerText()).replace(/\s+/g, ' '), /Write a probe note in Old Client \(deleted\)/);
    const retiredRow = page.locator(`[data-entry="${retired}"]`);
    assert.match((await retiredRow.innerText()).replace(/\s+/g, ' '), /write_probe_note/);
    await shot(page, 'inbox-spaces');

    await conflictRow.click();
    const conflictDetail = page.getByRole('dialog');
    await conflictDetail
        .getByText('The item didn’t match the version this connection expected, so OS stopped without changing it.')
        .waitFor();
    await conflictDetail.getByRole('button', { name: 'Done' }).click();
    await conflictDetail.waitFor({ state: 'hidden' });

    await missingRow.click();
    const missingDetail = page.getByRole('dialog');
    await missingDetail.getByText('OS couldn’t find that item, so nothing changed.').waitFor();
    await missingDetail.getByRole('button', { name: 'Done' }).click();
    await missingDetail.waitFor({ state: 'hidden' });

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
    const { context, page } = await plain.signedInPage(browser, email, 'Ana Ruiz');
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
    const { context, page } = await installation.signedInPage(browser, email, 'Ana Ruiz');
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
    const mamasanId = installation.spaceId(email, 'Mamasan');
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

void test('input focus rings stay rounded, unbroken, and visible in forced colors and dark mode', async () => {
    const guest = await browser.newContext({ baseURL: plain.url, viewport: { width: 390, height: 844 } });
    const loginPage = await guest.newPage();
    await loginPage.emulateMedia({ forcedColors: 'active', colorScheme: 'dark' });
    await loginPage.goto('/login');
    await loginPage.waitForSelector('main[data-screen=login]');
    await loginPage.locator('input[name=email]').focus();
    const loginEmailFocus = await loginPage.evaluate(() => {
        const emailField = document.querySelector('input[name=email]')?.closest('[data-slot=field]');
        const passwordField = document.querySelector('input[name=password]')?.closest('[data-slot=field]');
        if (!emailField || !passwordField) return null;
        const ring = getComputedStyle(emailField, '::after');
        const nextDivider = getComputedStyle(passwordField, '::before');
        return {
            topLeft: ring.borderTopLeftRadius,
            topRight: ring.borderTopRightRadius,
            outlineStyle: ring.outlineStyle,
            outlineWidth: ring.outlineWidth,
            zIndex: ring.zIndex,
            nextDividerDisplay: nextDivider.display,
        };
    });
    assert.deepEqual(loginEmailFocus, {
        topLeft: '10px',
        topRight: '10px',
        outlineStyle: 'solid',
        outlineWidth: '2px',
        zIndex: '10',
        nextDividerDisplay: 'none',
    });

    await loginPage.locator('input[name=password]').focus();
    const loginPasswordFocus = await loginPage.evaluate(() => {
        const passwordField = document.querySelector('input[name=password]')?.closest('[data-slot=field]');
        if (!passwordField) return null;
        const ring = getComputedStyle(passwordField, '::after');
        const divider = getComputedStyle(passwordField, '::before');
        return {
            bottomLeft: ring.borderBottomLeftRadius,
            bottomRight: ring.borderBottomRightRadius,
            outlineStyle: ring.outlineStyle,
            dividerDisplay: divider.display,
        };
    });
    assert.deepEqual(loginPasswordFocus, {
        bottomLeft: '10px',
        bottomRight: '10px',
        outlineStyle: 'solid',
        dividerDisplay: 'none',
    });
    await guest.close();

    const email = 'spaces-focus@example.com';
    const { context, page } = await plain.signedInPage(browser, email, 'Ada Lovelace');
    await page.emulateMedia({ forcedColors: 'active', colorScheme: 'dark' });
    await page.goto('/spaces');
    await page.getByRole('button', { name: 'New Space' }).click();
    const sheet = page.getByRole('dialog');
    const nameInput = sheet.getByPlaceholder('Personal, Work…');
    await nameInput.waitFor();
    await sheet.getByRole('button', { name: 'Create Space' }).click();
    await sheet.getByText('Enter a name for this Space.').waitFor();
    await sheet.getByRole('button', { name: 'Create Space' }).focus();
    await page.keyboard.press('Shift+Tab');
    const forcedOutline = await nameInput.evaluate((element) => {
        const style = getComputedStyle(element);
        return {
            focused: document.activeElement === element,
            outlineStyle: style.outlineStyle,
            outlineWidth: style.outlineWidth,
        };
    });
    assert.deepEqual(forcedOutline, {
        focused: true,
        outlineStyle: 'solid',
        outlineWidth: '2px',
    });

    await page.emulateMedia({ forcedColors: 'none', colorScheme: 'dark' });
    const darkInvalidRing = await nameInput.evaluate((element) => getComputedStyle(element).boxShadow);
    await sheet.getByRole('button', { name: 'Cancel' }).click();
    await sheet.waitFor({ state: 'hidden' });
    await page.getByRole('button', { name: 'New Space' }).click();
    await nameInput.waitFor();
    await nameInput.focus();
    const darkValidRing = await nameInput.evaluate((element) => getComputedStyle(element).boxShadow);
    assert.notEqual(darkInvalidRing, darkValidRing);

    await context.close();
});

void test('a Space write whose reply is lost ends where OS says it did', async () => {
    const email = 'spaces-lost-replies@example.com';
    const { context, page } = await installation.signedInPage(browser, email, 'Inés Mora');
    installation.seedSpace(email, 'Research');
    const gardenId = installation.seedSpace(email, 'Garden');
    const dropReply = async (url: string, method: string) => {
        await page.route(url, async (route) => {
            if (route.request().method() !== method) return route.fallback();
            await route.fetch({ maxRedirects: 0 });
            await route.abort('connectionreset');
        });
    };

    await page.goto('/spaces');
    const sheet = page.getByRole('dialog');
    await page.getByRole('button', { name: 'New Space' }).click();
    await sheet.getByRole('textbox', { name: 'Name' }).fill('Research');
    await dropReply('**/spaces', 'POST');
    await sheet.getByRole('button', { name: 'Create Space' }).click();
    await sheet
        .getByRole('alert')
        .getByText(/Couldn’t confirm this change, so OS reloaded/)
        .waitFor();
    await page.unroute('**/spaces');
    await sheet.getByRole('textbox', { name: 'Name' }).fill('Field notes');
    await sheet.getByRole('button', { name: 'Create Space' }).click();
    await page.getByRole('button', { name: /^Field notes/ }).waitFor();
    assert.deepEqual(installation.spaceNames(email).sort(), ['Field notes', 'Garden', 'Research']);

    await page.goto(`/spaces/${gardenId}`);
    await dropReply(`**/spaces/${gardenId}`, 'DELETE');
    await sheet.getByRole('button', { name: 'Delete Space' }).click();
    await page.getByRole('alertdialog').getByRole('button', { name: 'Delete' }).click();
    await page.getByText('This Space was deleted.').waitFor();
    await sheet.waitFor({ state: 'hidden' });
    assert.equal(await page.getByRole('button', { name: /^Garden/ }).count(), 0);
    assert.equal(new URL(page.url()).pathname, '/spaces');
    await context.close();
});
