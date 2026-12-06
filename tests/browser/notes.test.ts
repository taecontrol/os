import assert from 'node:assert/strict';
import { join } from 'node:path';
import { after, before, test } from 'node:test';
import { type Browser, type Page, chromium } from 'playwright';
import { Installation } from './installation.ts';

let browser: Browser;
let installation: Installation;

const email = 'sofia@example.com';
const phone = { width: 390, height: 844 };
const desktop = { width: 1280, height: 800 };
const fence = '```';
const day = 86_400_000;

const cafeBody = [
    '# Tostadores favoritos',
    '',
    'Lista corta para pedir grano en Córdoba y Buenos Aires.',
    '',
    '- **Puerto Blest**: blend de la casa, tueste medio',
    '- **Fuego Tostadores**: Etiopía lavado para filtro V60',
    '- ~~Cuervo~~: cerró en noviembre',
    '',
    '## Receta base V60',
    '',
    '1. Moler 15 g de café, molienda media',
    '2. Verter 250 ml de agua a 93 °C',
    '3. Esperar 2:45 min',
    '',
    fence,
    'curl -s "https://api.example.com/v1/roasters?city=cordoba&limit=50&include=origin,process,altitude,score" | jq ".roasters[] | {name, origin}"',
    fence,
    '',
    '- [x] Pedir muestra de Geisha',
    '- [ ] Confirmar envío a Mendoza',
    '',
    '> El agua filtrada cambia todo.',
    '',
    '---',
    '',
    'Ver la [guía de extracción](https://example.com/v60), escribir a [Fuego](mailto:hola@fuego.example) o [esto no](javascript:alert(1)).',
].join('\n');

let cafeId = 0;
let checklistId = 0;
let agentToken = '';

before(async () => {
    installation = new Installation(Number(process.env.OS_BROWSER_NOTES_PORT ?? 8696), { modules: 'notes' });
    await installation.start();
    browser = await chromium.launch();
});

after(async () => {
    await browser?.close();
    await installation?.stop();
});

async function shot(page: Page, name: string) {
    const folder = process.env.OS_BROWSER_SHOTS;
    if (folder) {
        await page.waitForTimeout(260);
        await page.screenshot({ path: join(folder, `${name}.png`), fullPage: true });
    }
}

async function assertNoHorizontalOverflow(page: Page) {
    const sizes = await page.evaluate(() => ({
        scroll: document.documentElement.scrollWidth,
        client: document.documentElement.clientWidth,
    }));
    assert.ok(sizes.scroll <= sizes.client, `the page scrolls sideways: ${sizes.scroll} > ${sizes.client}`);
}

async function rowTitles(page: Page) {
    return page.locator('a[data-note] > span > span:first-child').allTextContents();
}

async function seed(browserForSeed: Browser) {
    const { context } = await installation.signedInPage(browserForSeed, email, 'Sofía Herrera');
    await context.close();
    const personal = installation.seedSpace(email, 'Personal');
    const proyectos = installation.seedSpace(email, 'Proyectos');
    const mamasan = installation.seedSpace(email, 'Mamasan');
    installation.seedSpace(email, 'Bóveda');

    const claude = installation.seedConnection(email, { client: 'claude-ai', name: 'Claude Code' });
    const codex = installation.seedConnection(email, { client: 'codex', name: 'Codex' });
    for (const spaceId of [personal, proyectos]) {
        for (const capability of ['notes.read', 'notes.write']) {
            installation.seedSpaceGrant(email, { connectionId: claude, spaceId, capability });
        }
    }
    for (const spaceId of [personal, proyectos, mamasan]) {
        for (const capability of ['notes.read', 'notes.write']) {
            installation.seedSpaceGrant(email, { connectionId: codex, spaceId, capability });
        }
    }
    const claudeToken = installation.seedAgentToken(email, claude);
    agentToken = claudeToken;
    const codexToken = installation.seedAgentToken(email, codex);

    const refused = await installation.callTool(claudeToken, 'search_notes', {});
    assert.equal(refused.structuredContent.reason, 'module_off');
    installation.setModule('notes', true);

    const now = Date.now();
    for (let index = 0; index < 32; index += 1) {
        installation.seedNote(email, {
            spaceId: mamasan,
            title: `Receta ${index + 1}: ${['ramen de miso', 'gyozas de cerdo', 'onigiri de atún', 'curry japonés'][index % 4]}`,
            body: `Prueba de cocina número ${index + 1}. Ajustar sal y tiempos.`,
            tags: index % 2 === 0 ? ['recetas', 'menu'] : ['recetas'],
            updatedAt: new Date(now - (20 + index) * day),
        });
    }
    installation.seedNote(email, {
        spaceId: personal,
        title: 'Viaje a Mendoza: reservas',
        body: 'Vuelo confirmado. Falta reservar bodega para el sábado y avistar un ÑANDÚ en el camino.',
        tags: ['viaje', 'compras'],
        updatedAt: new Date(now - 8 * day),
    });
    installation.seedNote(email, {
        spaceId: personal,
        title: 'Llamar a Ana el lunes',
        tags: ['pendiente'],
        updatedAt: new Date(now - day),
    });

    const replica = await installation.callTool(claudeToken, 'create_note', {
        space: proyectos,
        title: 'Postgres read replica notes',
        body: 'Security reads must call `use_write_connection()` so `DB_STICKY` never routes to a lagging replica.',
        tags: ['os', 'database'],
        purpose: 'Saving what we learned about replicas',
    });
    assert.equal(replica.structuredContent.outcome, 'created');
    const replicaId = Number((replica.structuredContent.note as { id: number }).id);
    installation.moveNote(replicaId, { updatedAt: new Date(now - 3 * day) });

    const cafe = await installation.callTool(claudeToken, 'create_note', {
        space: personal,
        title: 'Café: proveedores',
        body: 'Borrador',
        tags: ['compras', 'cafe'],
    });
    cafeId = Number((cafe.structuredContent.note as { id: number }).id);
    const edited = await installation.callTool(codexToken, 'update_note', {
        space: personal,
        id: cafeId,
        expected_version: 1,
        body: cafeBody,
    });
    assert.equal(edited.structuredContent.outcome, 'updated');

    const checklist = await installation.callTool(codexToken, 'create_note', {
        space: proyectos,
        title: 'OS release checklist',
        body: 'Run dual-engine tests on SQLite and PostgreSQL 17, then check module toggles.',
        tags: ['deploy', 'os'],
    });
    checklistId = Number((checklist.structuredContent.note as { id: number }).id);

    const outside = await installation.callTool(claudeToken, 'create_note', {
        space: mamasan,
        title: 'Not allowed here',
        body: '',
    });
    assert.equal(outside.structuredContent.reason, 'not_granted');
    assert.equal(installation.noteCount(email), 37);
}

void test('the owner browses, searches, filters, and pages through notes, and reads one safely', async () => {
    await seed(browser);
    const { context, page } = await installation.signedInPage(browser, 'other@example.com', 'Otro Usuario');
    await page.goto('/notes');
    await page.getByRole('heading', { name: 'No notes yet' }).waitFor();
    await page.getByText('Agents add notes to the Spaces you open to them.').waitFor();
    await assertNoHorizontalOverflow(page);
    await shot(page, 'notes-390-empty');
    await context.close();

    const phoneContext = await browser.newContext({ baseURL: installation.url, viewport: phone });
    const mobile = await phoneContext.newPage();
    mobile.setDefaultTimeout(20_000);
    await mobile.goto('/login');
    await mobile.fill('input[name=email]', email);
    await mobile.fill('input[name=password]', 'violet kayak under the pier');
    await mobile.press('input[name=password]', 'Enter');
    await mobile.waitForSelector('main[data-screen=home]');

    const notesRow = mobile.getByRole('link', { name: /All notes/ });
    await notesRow.waitFor();
    assert.match((await notesRow.textContent()) ?? '', /37/);
    await shot(mobile, 'notes-390-home');

    await notesRow.click();
    await mobile.waitForSelector('main[data-screen=notes]');
    await mobile.getByRole('heading', { name: 'Notes', level: 1 }).waitFor();
    for (const label of ['Today', 'Yesterday', 'Earlier']) {
        await mobile.getByRole('region', { name: label }).waitFor();
    }
    const firstPage = await rowTitles(mobile);
    assert.equal(firstPage.length, 30);
    assert.deepEqual(firstPage.slice(0, 2), ['OS release checklist', 'Café: proveedores']);
    await assertNoHorizontalOverflow(mobile);
    await shot(mobile, 'notes-390-list');

    await mobile.getByRole('button', { name: 'Load more' }).click();
    await mobile.waitForFunction(() => document.querySelectorAll('a[data-note]').length === 37);
    assert.equal(new URL(mobile.url()).search, '');
    assert.equal(await mobile.getByRole('button', { name: 'Load more' }).count(), 0);
    const everything = await rowTitles(mobile);
    assert.equal(new Set(everything).size, 37);

    const search = mobile.getByRole('searchbox', { name: 'Search notes' });
    await search.click();
    await search.pressSequentially('cafe', { delay: 60 });
    await mobile.waitForURL(/\?query=cafe$/);
    await mobile.waitForFunction(() => document.querySelectorAll('a[data-note]').length === 1);
    assert.equal(await mobile.evaluate(() => document.activeElement?.getAttribute('aria-label')), 'Search notes');
    assert.equal(await mobile.locator('a[data-note] mark').first().textContent(), 'Café');
    await search.pressSequentially(' v60', { delay: 60 });
    await mobile.waitForURL(/\?query=cafe(\+|%20)v60$/);
    assert.equal(await mobile.evaluate(() => document.activeElement?.getAttribute('aria-label')), 'Search notes');
    await shot(mobile, 'notes-390-search-cafe');

    await search.fill('ñandu');
    await mobile.waitForURL(/query=%C3%B1andu/);
    await mobile.waitForFunction(
        () => document.querySelector('a[data-note]')?.textContent?.includes('Viaje a Mendoza') ?? false,
    );
    assert.equal(await mobile.locator('a[data-note] mark').first().textContent(), 'ÑANDÚ');
    await shot(mobile, 'notes-390-search-body');

    await search.fill('');
    await mobile.waitForURL(/\/notes$/);
    await mobile.getByRole('button', { name: 'Space: All Spaces' }).click();
    await mobile.getByRole('menuitem', { name: 'Personal' }).click();
    await mobile.waitForURL(/space=\d+/);
    await mobile.getByRole('button', { name: 'Tag: All tags' }).click();
    await mobile.getByRole('menuitem', { name: '#compras' }).click();
    await mobile.waitForURL(/tag=compras/);
    await mobile.getByRole('button', { name: 'Clear Space filter' }).waitFor();
    await mobile.getByRole('button', { name: 'Clear Tag filter' }).waitFor();
    await mobile.waitForFunction(() => document.querySelectorAll('a[data-note]').length === 2);
    assert.deepEqual(await rowTitles(mobile), ['Café: proveedores', 'Viaje a Mendoza: reservas']);
    await search.fill('cafe');
    await mobile.waitForURL(/query=cafe/);
    await mobile.waitForFunction(() => document.querySelectorAll('a[data-note]').length === 1);
    assert.match(mobile.url(), /space=\d+/);
    assert.match(mobile.url(), /tag=compras/);
    await assertNoHorizontalOverflow(mobile);
    await shot(mobile, 'notes-390-filtered');

    await search.fill('cafe zzz');
    await mobile.getByRole('status').filter({ hasText: 'No matches' }).waitFor();
    await shot(mobile, 'notes-390-no-matches');
    await mobile.getByRole('button', { name: 'Clear all' }).click();
    await mobile.waitForURL(/\/notes$/);
    await mobile.waitForFunction(() => document.querySelectorAll('a[data-note]').length === 30);
    assert.equal(await search.inputValue(), '');
    assert.equal(
        await search.evaluate((element) => element === document.activeElement),
        true,
        'Clear all returns keyboard focus to search',
    );

    await mobile.getByRole('button', { name: 'Space: All Spaces' }).click();
    await mobile.getByRole('menuitem', { name: 'Mamasan' }).click();
    await mobile.waitForURL(/space=\d+/);
    await search.fill('receta');
    await mobile.waitForURL(/query=receta/);
    await mobile.getByRole('button', { name: 'Load more' }).waitFor();
    await mobile.getByRole('button', { name: 'Load more' }).click();
    await mobile.waitForFunction(() => document.querySelectorAll('a[data-note]').length === 32);
    const recipes = await rowTitles(mobile);
    assert.ok(
        recipes.every((title) => title.startsWith('Receta')),
        'Load more kept the Space and search',
    );
    assert.match(mobile.url(), /query=receta/);
    assert.doesNotMatch(mobile.url(), /cursor=/);

    const lastRecipe = mobile.locator('a[data-note]').last();
    await lastRecipe.scrollIntoViewIfNeeded();
    const scrollBeforeOpen = await mobile.evaluate(() => window.scrollY);
    assert.ok(scrollBeforeOpen > 0, 'scrolled down before opening page-2 note');
    await lastRecipe.click();
    await mobile.waitForSelector('main[data-screen=note]');
    await mobile.getByRole('link', { name: 'Notes' }).click();
    await mobile.waitForSelector('main[data-screen=notes]');
    await mobile.waitForFunction(() => document.querySelectorAll('a[data-note]').length === 32);
    assert.match(mobile.url(), /space=\d+/);
    assert.match(mobile.url(), /query=receta/);
    assert.equal(await search.inputValue(), 'receta');
    await mobile.waitForFunction(() => window.scrollY > 0);

    await mobile.goForward();
    await mobile.waitForSelector('main[data-screen=note]');
    await mobile.getByRole('link', { name: 'Notes' }).click();
    await mobile.waitForSelector('main[data-screen=notes]');
    await mobile.waitForFunction(() => document.querySelectorAll('a[data-note]').length === 32);
    assert.match(mobile.url(), /space=\d+/);
    assert.match(mobile.url(), /query=receta/);
    await mobile.waitForFunction(() => window.scrollY > 0);

    await mobile.goto('/notes');
    await mobile.locator(`a[data-note="${cafeId}"]`).click();
    await mobile.waitForSelector('main[data-screen=note]');
    await mobile.getByRole('heading', { name: 'Café: proveedores', level: 1 }).waitFor();
    await mobile.getByRole('heading', { name: 'Tostadores favoritos' }).waitFor();
    await mobile.getByText('Edited by Codex · Today').waitFor();
    await mobile.getByText('Created by Claude Code · Today').waitFor();
    await mobile.getByRole('link', { name: 'Personal' }).waitFor();
    await mobile.getByRole('link', { name: '#cafe' }).waitFor();
    assert.equal(await mobile.locator('del').textContent(), 'Cuervo');
    assert.equal(await mobile.getByRole('img', { name: 'Done', exact: true }).count(), 1);
    assert.equal(await mobile.getByRole('img', { name: 'Not done', exact: true }).count(), 1);
    assert.equal(await mobile.locator('main ol > li').count(), 3);
    assert.equal(await mobile.locator('main blockquote').count(), 1);
    assert.equal(await mobile.locator('main hr').count(), 1);
    const guide = mobile.getByRole('link', { name: 'guía de extracción' });
    assert.equal(await guide.getAttribute('href'), 'https://example.com/v60');
    assert.match((await guide.getAttribute('rel')) ?? '', /noopener/);
    assert.match((await guide.getAttribute('rel')) ?? '', /noreferrer/);
    assert.equal(await mobile.getByRole('link', { name: 'Fuego' }).getAttribute('href'), 'mailto:hola@fuego.example');
    assert.equal(await mobile.getByRole('link', { name: 'esto no' }).count(), 0);
    assert.equal(await mobile.locator('a[href^="javascript"]').count(), 0);
    assert.equal(await mobile.getByText('esto no).').count(), 0);
    assert.equal(await mobile.getByText('esto no.').count(), 1);
    const code = await mobile.locator('main pre').evaluate((element) => ({
        scroll: element.scrollWidth,
        client: element.clientWidth,
    }));
    assert.ok(code.scroll <= code.client, `the code block scrolls sideways: ${code.scroll} > ${code.client}`);
    for (const action of ['Edit', 'Delete', 'New note']) {
        assert.equal(await mobile.getByRole('button', { name: action }).count(), 0);
    }
    assert.equal(await mobile.getByText(/version/i).count(), 0);
    await assertNoHorizontalOverflow(mobile);
    await shot(mobile, 'notes-390-reading');

    await mobile.getByRole('link', { name: '#cafe' }).click();
    await mobile.waitForURL(/\/notes\?tag=cafe$/);
    await mobile.waitForFunction(() => document.querySelectorAll('a[data-note]').length === 1);
    await phoneContext.close();

    const wide = await browser.newContext({ baseURL: installation.url, viewport: desktop });
    const screen = await wide.newPage();
    screen.setDefaultTimeout(20_000);
    await screen.goto('/login');
    await screen.fill('input[name=email]', email);
    await screen.fill('input[name=password]', 'violet kayak under the pier');
    await screen.press('input[name=password]', 'Enter');
    await screen.waitForSelector('main[data-screen=home]');
    await screen.goto('/notes');
    await screen.waitForFunction(() => document.querySelectorAll('a[data-note]').length === 30);
    const column = await screen.locator('main[data-screen=notes] > div').boundingBox();
    assert.ok(column && column.width <= 640, `the list column is ${column?.width}px wide`);
    await assertNoHorizontalOverflow(screen);
    await shot(screen, 'notes-1280-list');
    await screen.goto(`/notes/${cafeId}`);
    await screen.getByRole('heading', { name: 'Café: proveedores', level: 1 }).waitFor();
    const reading = await screen.locator('main[data-screen=note] > div').boundingBox();
    assert.ok(reading && reading.width <= 640, `the reading column is ${reading?.width}px wide`);
    await assertNoHorizontalOverflow(screen);
    await shot(screen, 'notes-1280-reading');
    await screen.goto('/inbox');
    await screen.waitForSelector('main[data-screen=inbox]');
    await shot(screen, 'notes-1280-inbox');
    await wide.close();
});

void test('while notes is off, agents are refused but the owner still reads every note', async () => {
    installation.setModule('notes', false);
    const refused = await installation.callTool(agentToken, 'get_note', { id: cafeId });
    assert.equal(refused.isError, true);
    assert.equal(refused.structuredContent.reason, 'module_off');
    const context = await browser.newContext({ baseURL: installation.url, viewport: phone });
    const page = await context.newPage();
    page.setDefaultTimeout(20_000);
    await page.goto('/login');
    await page.fill('input[name=email]', email);
    await page.fill('input[name=password]', 'violet kayak under the pier');
    await page.press('input[name=password]', 'Enter');
    await page.waitForSelector('main[data-screen=home]');

    const notesRow = page.getByRole('link', { name: /All notes/ });
    assert.match((await notesRow.textContent()) ?? '', /Paused/);
    await shot(page, 'notes-390-home-paused');
    await notesRow.click();
    await page.waitForSelector('main[data-screen=notes]');
    await page.getByText('Notes are paused on this OS. Your agents can’t reach them.').waitFor();
    await page.waitForFunction(() => document.querySelectorAll('a[data-note]').length === 30);
    await shot(page, 'notes-390-paused');

    const search = page.getByRole('searchbox', { name: 'Search notes' });
    await search.fill('release');
    await page.waitForFunction(() => document.querySelectorAll('a[data-note]').length === 1);
    await page.locator(`a[data-note="${checklistId}"]`).click();
    await page.getByRole('heading', { name: 'OS release checklist', level: 1 }).waitFor();
    await page.getByText('Created by Codex · Today').waitFor();
    assert.equal(await page.getByText('Edited by').count(), 0);
    await assertNoHorizontalOverflow(page);
    await shot(page, 'notes-390-paused-reading');

    const blocked = await page.request.post('/notes', { failOnStatusCode: false });
    assert.equal(blocked.status(), 405);
    assert.equal(installation.noteCount(email), 37);
    await context.close();
});

void test('session recovery handles deleted Spaces, slow Space selection, long Space names, and live pause updates', async () => {
    installation.setModule('notes', true);
    const secondEmail = 'elena@example.com';
    const { context: seedContext } = await installation.signedInPage(browser, secondEmail, 'Elena Ríos');
    await seedContext.close();

    const longSpaceName = 'LAKE_MONITORING_PROJECT_2026_Q4_NORTH_SHORE_SENSOR_ARRAY';
    const fieldwork = installation.seedSpace(secondEmail, 'Fieldwork');
    const archive = installation.seedSpace(secondEmail, 'Archive');
    const longSpace = installation.seedSpace(secondEmail, longSpaceName);

    const now = Date.now();
    for (let index = 1; index <= 32; index += 1) {
        installation.seedNote(secondEmail, {
            spaceId: fieldwork,
            title: `Transect ${index}`,
            body: `Fieldwork reading ${index}`,
            tags: ['coast'],
            updatedAt: new Date(now - index * day),
        });
    }
    installation.seedNote(secondEmail, {
        spaceId: archive,
        title: 'Estuary travel ledger',
        body: 'Archive only note',
        tags: ['ledger'],
        updatedAt: new Date(now - 60 * day),
    });
    const longNoteId = installation.seedNote(secondEmail, {
        spaceId: longSpace,
        title: 'Sensor calibration',
        body: 'North shore reading',
        tags: ['sensors'],
        updatedAt: new Date(now - day),
    });

    const phoneContext = await browser.newContext({ baseURL: installation.url, viewport: phone });
    const page = await phoneContext.newPage();
    page.setDefaultTimeout(20_000);
    await page.goto('/login');
    await page.fill('input[name=email]', secondEmail);
    await page.fill('input[name=password]', 'violet kayak under the pier');
    await page.press('input[name=password]', 'Enter');
    await page.waitForSelector('main[data-screen=home]');

    await page.goto(`/notes/${longNoteId}`);
    await page.getByRole('heading', { name: 'Sensor calibration', level: 1 }).waitFor();
    await assertNoHorizontalOverflow(page);

    await page.goto('/notes');
    await page.getByRole('button', { name: 'Space: All Spaces' }).click();
    const menu = page.getByRole('menu');
    await menu.waitFor();
    const menuBox = await menu.boundingBox();
    assert.ok(
        menuBox && menuBox.x + menuBox.width <= phone.width,
        `picker overflows mobile viewport: ${JSON.stringify(menuBox)}`,
    );
    await page.keyboard.press('Escape');

    let delaySpace = true;
    await page.route('**/notes*', async (route) => {
        const url = route.request().url();
        if (delaySpace && url.includes(`space=${archive}`) && !url.includes('query=')) {
            await new Promise((resolve) => setTimeout(resolve, 450));
        }
        await route.continue().catch(() => {});
    });
    await page.getByRole('button', { name: 'Space: All Spaces' }).click();
    await page.getByRole('menuitem', { name: 'Archive' }).click();
    await page.waitForTimeout(100);
    const search = page.getByRole('searchbox', { name: 'Search notes' });
    await search.fill('Transect');
    await page.getByRole('status').filter({ hasText: 'No matches' }).waitFor();
    assert.match(page.url(), new RegExp(`space=${archive}`));
    assert.match(page.url(), /query=Transect/);
    assert.equal(await page.getByRole('button', { name: 'Space: Archive' }).count(), 1);
    delaySpace = false;
    await page.unroute('**/notes*');

    await page.goto(`/notes?space=${archive}`);
    await page.getByText('Estuary travel ledger').waitFor();
    await page.route('**/notes*', async (route) => {
        if (route.request().url().includes(`space=${longSpace}`)) {
            await route.abort('failed');
            return;
        }
        await route.continue().catch(() => {});
    });
    await page.getByRole('button', { name: 'Space: Archive' }).click();
    await page.getByRole('menuitem', { name: longSpaceName }).click();
    await page.getByText('Couldn’t update notes. Try again.').waitFor();
    assert.equal(await page.getByRole('button', { name: 'Space: Archive' }).count(), 1);
    assert.equal(await page.getByRole('button', { name: `Space: ${longSpaceName}` }).count(), 0);
    assert.match(page.url(), new RegExp(`space=${archive}`));
    await page.unroute('**/notes*');

    await page.goto(`/notes?space=${fieldwork}`);
    await page.waitForFunction(() => document.querySelectorAll('a[data-note]').length === 30);
    installation.setModule('notes', false);
    await page.getByRole('button', { name: 'Load more' }).click();
    await page.waitForFunction(() => document.querySelectorAll('a[data-note]').length === 32);
    await page.getByText('Notes are paused on this OS. Your agents can’t reach them.').waitFor();

    installation.setModule('notes', true);
    await page.goto(`/notes?space=${fieldwork}`);
    await page.waitForFunction(() => document.querySelectorAll('a[data-note]').length === 30);
    const spacesTab = await phoneContext.newPage();
    await spacesTab.goto('/spaces');
    await spacesTab.getByRole('button', { name: /^Fieldwork/ }).click();
    await spacesTab.getByRole('dialog').getByRole('button', { name: 'Delete Space' }).click();
    await spacesTab.getByRole('alertdialog').getByRole('button', { name: 'Delete' }).click();
    await spacesTab.getByRole('button', { name: /^Fieldwork/ }).waitFor({ state: 'detached' });
    await spacesTab.close();

    await page.getByRole('button', { name: 'Load more' }).click();
    await page.getByRole('status').filter({ hasText: 'No matches' }).waitFor();
    assert.equal(await page.locator('a[data-note]').count(), 0);
    assert.equal(await page.getByText('Estuary travel ledger').count(), 0);
    assert.equal(await page.getByRole('button', { name: 'Load more' }).count(), 0);
    await page.getByRole('button', { name: 'Space: Unavailable Space' }).waitFor();

    await phoneContext.close();
});
