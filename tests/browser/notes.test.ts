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
let personalId = 0;
let proyectosId = 0;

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
    personalId = personal;
    proyectosId = proyectos;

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
    await page.getByText('Every note lives in a Space. Create a Space first.').waitFor();
    await page.getByRole('link', { name: 'Go to Spaces' }).waitFor();
    assert.equal(await page.getByRole('link', { name: 'New note' }).count(), 0);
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
    await mobile.getByRole('button', { name: 'Edit' }).waitFor();
    await mobile.getByRole('button', { name: 'More' }).waitFor();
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
    assert.equal(await page.getByRole('link', { name: 'New note' }).count(), 0);
    await shot(page, 'notes-390-paused');

    const search = page.getByRole('searchbox', { name: 'Search notes' });
    await search.fill('release');
    await page.waitForFunction(() => document.querySelectorAll('a[data-note]').length === 1);
    await page.locator(`a[data-note="${checklistId}"]`).click();
    await page.getByRole('heading', { name: 'OS release checklist', level: 1 }).waitFor();
    await page.getByText('Created by Codex · Today').waitFor();
    assert.equal(await page.getByText('Edited by').count(), 0);
    for (const action of ['Edit', 'More']) {
        assert.equal(await page.getByRole('button', { name: action }).count(), 0);
    }
    await assertNoHorizontalOverflow(page);
    await shot(page, 'notes-390-paused-reading');

    const blocked = await page.request.post('/notes', {
        failOnStatusCode: false,
        headers: { origin: installation.url, 'sec-fetch-site': 'same-origin' },
        data: { space: personalId, title: 'While paused', body: '' },
    });
    assert.equal(blocked.status(), 409);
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

async function signIn(viewport: { width: number; height: number }) {
    const context = await browser.newContext({ baseURL: installation.url, viewport });
    const page = await context.newPage();
    page.setDefaultTimeout(20_000);
    const editorChunks: string[] = [];
    page.on('request', (request) => {
        if (/note-editor/.test(request.url())) editorChunks.push(request.url());
    });
    await page.goto('/login');
    await page.fill('input[name=email]', email);
    await page.fill('input[name=password]', 'violet kayak under the pier');
    await page.press('input[name=password]', 'Enter');
    await page.waitForSelector('main[data-screen=home]');
    return { context, page, editorChunks };
}

function bodyEditor(page: Page) {
    return page.getByRole('textbox', { name: 'Note text' });
}

async function typeAtEndOf(page: Page, paragraph: string, text: string) {
    const target = page.locator('[data-note-prose] p').filter({ hasText: paragraph }).first();
    await target.click();
    await target.evaluate((element) => {
        const range = document.createRange();
        range.selectNodeContents(element);
        range.collapse(false);
        const selection = window.getSelection();
        selection?.removeAllRanges();
        selection?.addRange(range);
    });
    await page.waitForTimeout(50);
    await page.keyboard.type(text);
}

async function top(page: Page, selector: string) {
    const box = await page.locator(selector).first().boundingBox();
    assert.ok(box, `${selector} is on screen`);
    return box;
}

void test('the owner creates notes on a phone and a desktop, and the editor loads only for writing', async () => {
    installation.setModule('notes', true);
    const { context, page, editorChunks } = await signIn(phone);
    await page.goto('/notes');
    await page.waitForFunction(() => document.querySelectorAll('a[data-note]').length === 30);
    await page.waitForLoadState('networkidle');
    assert.deepEqual(editorChunks, [], 'Home and the notes list never load the editor');

    await page.getByRole('button', { name: 'Space: All Spaces' }).click();
    await page.getByRole('menuitem', { name: 'Proyectos' }).click();
    await page.waitForURL(/space=\d+/);
    await page.getByRole('link', { name: 'New note' }).click();
    await page.waitForSelector('main[data-screen=new-note]');
    assert.match(page.url(), new RegExp(`/notes/new\\?space=${proyectosId}$`));
    await page.getByRole('button', { name: 'Space: Proyectos' }).waitFor();
    await bodyEditor(page).waitFor();
    assert.equal(editorChunks.length, 1, 'opening the new-note screen loads the editor once');
    await assertNoHorizontalOverflow(page);
    await shot(page, 'notes-390-new-empty');

    await page.getByRole('button', { name: 'Save' }).click();
    await page.getByText('Give the note a non-blank title.').waitFor();
    await page.getByRole('button', { name: 'Space: Proyectos' }).click();
    await page.getByRole('menuitem', { name: 'Personal' }).click();
    await page.getByRole('textbox', { name: 'Title' }).fill('Ideas para el domingo');
    const tag = page.getByLabel('Add tag');
    await tag.fill('Menu');
    await tag.press('Enter');
    await tag.pressSequentially('brunch,');
    await tag.pressSequentially('menu');
    await tag.press('Enter');
    await page.getByText('#menu is already on this note.').waitFor();
    await tag.fill('hola!');
    await tag.press('Enter');
    await page.getByText('Use up to 32 letters, digits, hyphens, or underscores, with no spaces.').waitFor();
    await tag.fill('');
    await page.getByRole('button', { name: 'Remove tag brunch' }).click();
    await tag.fill('domingo');
    await tag.press('Enter');

    await bodyEditor(page).click();
    await page.keyboard.type('## Brunch');
    await page.keyboard.press('Enter');
    await page.keyboard.type('- Huevos benedictinos');
    await page.keyboard.press('Enter');
    await page.getByRole('button', { name: 'Bold' }).click();
    await page.keyboard.type('Pan');
    await page.getByRole('button', { name: 'Bold' }).click();
    await page.keyboard.type(' de masa madre');
    await page.keyboard.press('Enter');
    await page.keyboard.press('Enter');
    await page.getByRole('button', { name: 'Checklist' }).click();
    await page.keyboard.type('Comprar café');
    await assertNoHorizontalOverflow(page);
    await shot(page, 'notes-390-new-filled');
    await page.getByRole('button', { name: 'Save' }).click();

    await page.waitForSelector('main[data-screen=note]');
    await page.getByRole('heading', { name: 'Ideas para el domingo', level: 1 }).waitFor();
    const created = Number(new URL(page.url()).pathname.split('/').pop());
    assert.deepEqual(installation.note(created), {
        title: 'Ideas para el domingo',
        body: '## Brunch\n\n- Huevos benedictinos\n- **Pan** de masa madre\n\n- [ ] Comprar café',
        version: 1,
        createdBy: null,
        editedBy: null,
        tags: ['domingo', 'menu'],
    });
    await page.getByText('Created by you · Today').waitFor();
    assert.equal(await page.getByText('Edited by').count(), 0);
    await page.getByRole('heading', { name: 'Brunch' }).waitFor();
    assert.equal(await page.locator('main strong').filter({ hasText: 'Pan' }).count(), 1);
    await page.getByRole('link', { name: 'Personal' }).waitFor();
    await page.getByRole('link', { name: '#domingo' }).waitFor();
    await assertNoHorizontalOverflow(page);
    await shot(page, 'notes-390-created');

    await page.goto('/notes?query=masa');
    await page.waitForFunction(() => document.querySelectorAll('a[data-note]').length === 1);
    assert.deepEqual(await rowTitles(page), ['Ideas para el domingo']);
    await shot(page, 'notes-390-created-in-search');
    await context.close();

    const wide = await signIn(desktop);
    await wide.page.goto('/notes');
    await wide.page.getByRole('link', { name: 'New note' }).click();
    await bodyEditor(wide.page).waitFor();
    const column = await wide.page.locator('main[data-screen=new-note] > div').boundingBox();
    assert.ok(column && column.width <= 640, `the new-note column is ${column?.width}px wide`);
    await wide.page.getByRole('textbox', { name: 'Title' }).fill('Plan de lanzamiento');
    await bodyEditor(wide.page).click();
    await wide.page.keyboard.type('Revisar ');
    await wide.page.getByRole('button', { name: 'Code' }).click();
    await wide.page.keyboard.type('pnpm run check');
    await wide.page.getByRole('button', { name: 'Code' }).click();
    await wide.page.keyboard.type(' antes de mergear.');
    await shot(wide.page, 'notes-1280-new-filled');
    await wide.page.keyboard.press('Control+Enter');
    await wide.page.getByRole('heading', { name: 'Plan de lanzamiento', level: 1 }).waitFor();
    const desktopNote = Number(new URL(wide.page.url()).pathname.split('/').pop());
    assert.equal(installation.note(desktopNote)?.body, 'Revisar `pnpm run check` antes de mergear.');
    await wide.page.getByText('Created by you · Today').waitFor();
    await shot(wide.page, 'notes-1280-created');
    await wide.context.close();
});

void test('editing an agent note in place keeps every piece of its Markdown', async () => {
    const { context, page, editorChunks } = await signIn(phone);
    await page.goto(`/notes/${cafeId}`);
    await page.getByRole('heading', { name: 'Café: proveedores', level: 1 }).waitFor();
    await page.waitForLoadState('networkidle');
    assert.deepEqual(editorChunks, [], 'reading a note never loads the editor');
    const reading = await top(page, 'main h1');

    await page.getByRole('button', { name: 'Edit' }).click();
    await bodyEditor(page).waitFor();
    assert.equal(editorChunks.length, 1);
    const editing = await top(page, 'main textarea[aria-label="Title"]');
    assert.ok(Math.abs(editing.y - reading.y) < 1, `the title moved ${editing.y - reading.y}px`);
    assert.ok(Math.abs(editing.x - reading.x) < 1, `the title moved ${editing.x - reading.x}px sideways`);
    assert.equal(await page.getByRole('textbox', { name: 'Title' }).inputValue(), 'Café: proveedores');
    await page.locator('[data-note-prose] pre').first().waitFor();
    assert.equal(await page.locator('[data-note-prose] ul[data-type="taskList"] > li').count(), 2);
    const code = await page.locator('[data-note-prose] pre').evaluate((element) => ({
        scroll: element.scrollWidth,
        client: element.clientWidth,
    }));
    assert.ok(code.scroll <= code.client, `the code block scrolls sideways: ${code.scroll} > ${code.client}`);
    await assertNoHorizontalOverflow(page);
    await shot(page, 'notes-390-editing');

    await typeAtEndOf(page, 'Lista corta', ' Hoy.');
    await page.getByRole('button', { name: 'Save' }).click();
    await page.getByRole('button', { name: 'Edit' }).waitFor();

    const saved = installation.note(cafeId);
    assert.equal(saved?.body, cafeBody.replace('Buenos Aires.', 'Buenos Aires. Hoy.'));
    assert.equal(saved?.version, 3);
    assert.equal(saved?.editedBy, null);
    assert.notEqual(saved?.createdBy, null);
    await page.getByText('Edited by you · Today').waitFor();
    await page.getByText('Created by Claude Code · Today').waitFor();
    await page.getByText('Lista corta para pedir grano en Córdoba y Buenos Aires. Hoy.').waitFor();
    await page.getByRole('heading', { name: 'Tostadores favoritos' }).waitFor();
    await page.getByRole('heading', { name: 'Receta base V60' }).waitFor();
    assert.equal(await page.locator('main del').textContent(), 'Cuervo');
    assert.equal(await page.locator('main strong').filter({ hasText: 'Puerto Blest' }).count(), 1);
    assert.equal(await page.locator('main ol > li').count(), 3);
    assert.equal(await page.getByRole('img', { name: 'Done', exact: true }).count(), 1);
    assert.equal(await page.getByRole('img', { name: 'Not done', exact: true }).count(), 1);
    assert.equal(await page.locator('main blockquote').count(), 1);
    assert.equal(await page.locator('main hr').count(), 1);
    assert.match((await page.locator('main pre').textContent()) ?? '', /curl -s "https:\/\/api\.example\.com/);
    assert.equal(
        await page.getByRole('link', { name: 'guía de extracción' }).getAttribute('href'),
        'https://example.com/v60',
    );
    assert.equal(await page.getByRole('link', { name: 'Fuego' }).getAttribute('href'), 'mailto:hola@fuego.example');
    assert.equal(await page.locator('a[href^="javascript"]').count(), 0);
    assert.equal(await page.getByText(/version/i).count(), 0);
    await assertNoHorizontalOverflow(page);
    await shot(page, 'notes-390-saved');
    await context.close();
});

void test('a save that races an agent keeps the draft and never overwrites the agent silently', async () => {
    const { context, page } = await signIn(phone);
    await page.goto(`/notes/${checklistId}`);
    await page.getByRole('button', { name: 'Edit' }).click();
    await bodyEditor(page).waitFor();
    await page.getByRole('textbox', { name: 'Title' }).fill('OS release checklist (mine)');
    await typeAtEndOf(page, 'Run dual-engine', ' Then tag the release.');

    const before = installation.note(checklistId);
    const agentEdit = await installation.callTool(agentToken, 'update_note', {
        space: proyectosId,
        id: checklistId,
        expected_version: before?.version,
        body: 'Agent revision: run the browser suite too.',
    });
    assert.equal(agentEdit.structuredContent.outcome, 'updated');

    await page.getByRole('button', { name: 'Save' }).click();
    const alert = page.getByRole('alert').filter({ hasText: 'changed this note while you were editing it' });
    await alert.waitFor();
    assert.match((await alert.textContent()) ?? '', /Claude Code changed this note/);
    assert.equal(await page.getByRole('textbox', { name: 'Title' }).inputValue(), 'OS release checklist (mine)');
    await bodyEditor(page).getByText('Then tag the release.').waitFor();
    const agentVersion = installation.note(checklistId);
    assert.equal(agentVersion?.body, 'Agent revision: run the browser suite too.');
    assert.equal(agentVersion?.title, 'OS release checklist');
    assert.equal(agentVersion?.version, (before?.version ?? 0) + 1);
    await page.getByText('See the saved version').click();
    await page.getByRole('alert').getByText('Agent revision: run the browser suite too.').waitFor();
    await assertNoHorizontalOverflow(page);
    await shot(page, 'notes-390-conflict');

    await page.getByRole('button', { name: 'Save my draft' }).click();
    await page.getByRole('button', { name: 'Edit' }).waitFor();
    const mine = installation.note(checklistId);
    assert.equal(mine?.title, 'OS release checklist (mine)');
    assert.equal(
        mine?.body,
        'Run dual-engine tests on SQLite and PostgreSQL 17, then check module toggles. Then tag the release.',
    );
    assert.equal(mine?.version, (before?.version ?? 0) + 2);
    await page.getByText('Edited by you · Today').waitFor();
    await context.close();
});

void test('pausing Notes mid-edit keeps the draft, and paused notes offer no write controls', async () => {
    const { context, page } = await signIn(phone);
    await page.goto(`/notes/${cafeId}`);
    await page.getByRole('button', { name: 'Edit' }).click();
    await bodyEditor(page).waitFor();
    await page.getByRole('textbox', { name: 'Title' }).fill('Café: proveedores (borrador)');
    const before = installation.note(cafeId);

    installation.setModule('notes', false);
    await page.getByRole('button', { name: 'Save' }).click();
    await page.getByText('Notes was paused on this OS, so nothing was saved. Your draft is still here.').waitFor();
    assert.equal(await page.getByRole('textbox', { name: 'Title' }).inputValue(), 'Café: proveedores (borrador)');
    await bodyEditor(page).getByText('Tostadores favoritos').waitFor();
    assert.deepEqual(installation.note(cafeId), before);
    await shot(page, 'notes-390-paused-mid-edit');

    await page.goto(`/notes/${cafeId}`);
    await page.getByRole('heading', { name: 'Café: proveedores', level: 1 }).waitFor();
    for (const action of ['Edit', 'More']) {
        assert.equal(await page.getByRole('button', { name: action }).count(), 0);
    }
    await page.goto('/notes');
    await page.waitForFunction(() => document.querySelectorAll('a[data-note]').length === 30);
    assert.equal(await page.getByRole('link', { name: 'New note' }).count(), 0);
    await page.goto('/notes/new');
    await page.getByText('Notes are paused on this OS, so you can’t add notes right now.').waitFor();
    assert.equal(await page.getByRole('textbox', { name: 'Title' }).count(), 0);
    installation.setModule('notes', true);
    await context.close();
});

void test('deleting a note asks first and then removes it for good', async () => {
    const doomed = installation.seedNote(email, {
        spaceId: personalId,
        title: 'Borrar esta nota',
        body: 'Temporal.',
        tags: ['temporal'],
    });
    const { context, page } = await signIn(desktop);
    await page.goto(`/notes/${doomed}`);
    await page.getByRole('button', { name: 'More' }).click();
    await page.getByRole('menuitem', { name: 'Delete note' }).click();
    const dialog = page.getByRole('alertdialog');
    await dialog.getByText('Delete this note?').waitFor();
    await dialog.getByText('This permanently deletes the note. There is no trash.').waitFor();
    await shot(page, 'notes-1280-delete-confirm');
    await dialog.getByRole('button', { name: 'Cancel' }).click();
    await dialog.waitFor({ state: 'detached' });
    assert.notEqual(installation.note(doomed), null);

    await page.getByRole('button', { name: 'More' }).click();
    await page.getByRole('menuitem', { name: 'Delete note' }).click();
    await page.getByRole('alertdialog').getByRole('button', { name: 'Delete' }).click();
    await page.waitForSelector('main[data-screen=notes]');
    assert.match(page.url(), /\/notes$/);
    assert.equal(installation.note(doomed), null);
    assert.equal(await page.locator(`a[data-note="${doomed}"]`).count(), 0);
    const gone = await page.request.get(`/notes/${doomed}`, { failOnStatusCode: false });
    assert.equal(gone.status(), 404);
    await shot(page, 'notes-1280-after-delete');
    await context.close();
});

void test('editing preserves standalone images, reference images, and nested code fences', async () => {
    const complexId = installation.seedNote(email, {
        spaceId: personalId,
        title: 'Complex markdown note',
        body: [
            'Summary line.',
            '',
            '![Architecture](https://example.org/arch.png)',
            '',
            '![Map [west]](https://example.org/plot.png)',
            '',
            '![Map [west]][plot]',
            '',
            '![Diagram][diagram]',
            '',
            '````markdown',
            '```rust',
            'fn main() {}',
            '```',
            '````',
            '',
            '[diagram]: https://example.org/diagram.svg "Section A"',
            '[plot]: https://example.org/plot.png "West"',
        ].join('\n'),
        tags: ['markdown'],
    });
    const { context, page } = await signIn(phone);
    await page.goto(`/notes/${complexId}`);
    await page.getByRole('button', { name: 'Edit' }).click();
    await bodyEditor(page).waitFor();

    await typeAtEndOf(page, 'Summary line.', ' Updated.');
    await page.getByRole('button', { name: 'Save' }).click();
    await page.getByRole('button', { name: 'Edit' }).waitFor();

    const saved = installation.note(complexId);
    assert.ok(saved, 'note still exists');
    assert.match(saved.body, /Summary line\. Updated\./);
    assert.match(saved.body, /!\[Architecture\]\(https:\/\/example\.org\/arch\.png\)/);
    assert.match(saved.body, /!\[Map \[west\]\]\(https:\/\/example\.org\/plot\.png\)/);
    assert.match(saved.body, /!\[Map \\\[west\\\]\]\(https:\/\/example\.org\/plot\.png "West"\)/);
    assert.match(saved.body, /!\[Diagram\]\(https:\/\/example\.org\/diagram\.svg "Section A"\)/);
    assert.match(saved.body, /````markdown\n```rust\nfn main\(\) \{\}\n```\n````/);

    await page.getByRole('button', { name: 'Edit' }).click();
    await bodyEditor(page).waitFor();
    assert.equal(await page.locator('[data-note-prose] [data-kept]').count(), 4);
    await context.close();
});

void test('retried creates stay idempotent and saving commits or blocks pending tags', async () => {
    const { context, page } = await signIn(phone);
    await page.goto('/notes/new');
    await bodyEditor(page).waitFor();
    await page.getByRole('textbox', { name: 'Title' }).fill('Idempotent draft');
    await page.getByLabel('Add tag').fill('pending');

    let droppedOnce = false;
    await page.route('**/notes', async (route) => {
        if (route.request().method() === 'POST' && !droppedOnce) {
            droppedOnce = true;
            await route.fetch();
            await route.fulfill({ status: 504, contentType: 'text/plain', body: 'Gateway Timeout' });
            return;
        }
        await route.continue();
    });

    await page.keyboard.press('Control+s');
    await page
        .getByText('Couldn’t save the note. Check your connection and try again. Your draft is still here.')
        .waitFor();
    await page.unroute('**/notes');

    await page.getByRole('textbox', { name: 'Title' }).fill('Idempotent draft corrected');
    await page.getByRole('button', { name: 'Save' }).click();
    await page.waitForSelector('main[data-screen=note]');
    const createdId = Number(new URL(page.url()).pathname.split('/').pop());
    assert.equal(installation.note(createdId)?.title, 'Idempotent draft corrected');
    assert.deepEqual(installation.note(createdId)?.tags, ['pending']);

    await page.goto('/notes?query=Idempotent');
    await page.waitForFunction(() => document.querySelectorAll('a[data-note]').length === 1);
    assert.deepEqual(await rowTitles(page), ['Idempotent draft corrected']);

    await page.goto(`/notes/${createdId}`);
    await page.getByRole('button', { name: 'Edit' }).click();
    await bodyEditor(page).waitFor();
    await page.getByLabel('Add tag').fill('hola!');
    await page.keyboard.press('Control+s');
    await page.getByText('Use up to 32 letters, digits, hyphens, or underscores, with no spaces.').waitFor();
    await page.locator('[data-editing]').waitFor();
    assert.deepEqual(installation.note(createdId)?.tags, ['pending']);

    const fifteenTags = Array.from({ length: 15 }, (_, index) => `tag${index + 1}`);
    const fullNoteId = installation.seedNote(email, {
        spaceId: personalId,
        title: 'Fifteen tags note',
        body: 'Overflow check.',
        tags: fifteenTags,
    });
    await page.goto(`/notes/${fullNoteId}`);
    await page.getByRole('button', { name: 'Edit' }).click();
    await bodyEditor(page).waitFor();
    const tagInput = page.getByLabel('Add tag');
    await tagInput.fill('fresh extra');
    await page.getByText('A note can have up to 16 tags.').waitFor();
    assert.equal(await tagInput.inputValue(), 'extra');
    await tagInput.fill('');
    await page.getByRole('button', { name: 'Save' }).click();
    await page.getByRole('button', { name: 'Edit' }).waitFor();
    assert.equal(installation.note(fullNoteId)?.tags.length, 16);
    assert.ok(installation.note(fullNoteId)?.tags.includes('fresh'));
    await context.close();
});

void test('conflict shows changed tags, back refreshes stale list, deleted space recovers, and 404 delete exits', async () => {
    const embargoId = installation.seedNote(email, {
        spaceId: proyectosId,
        title: 'Embargo plan',
        body: 'Initial embargo details.',
        tags: ['draft'],
    });
    const { context, page } = await signIn(phone);
    await page.goto('/notes?query=Embargo');
    await page.getByRole('link', { name: /Embargo plan/ }).click();
    await page.waitForSelector('main[data-screen=note]');
    await page.getByRole('button', { name: 'Edit' }).click();
    await bodyEditor(page).waitFor();
    await page.getByRole('textbox', { name: 'Title' }).fill('Embargo revised');

    const agentTagEdit = await installation.callTool(agentToken, 'update_note', {
        space: proyectosId,
        id: embargoId,
        expected_version: 1,
        tags: ['draft', 'embargoed'],
    });
    assert.equal(agentTagEdit.structuredContent.outcome, 'updated');

    await page.getByRole('button', { name: 'Save' }).click();
    const conflictAlert = page.getByRole('alert').filter({ hasText: 'changed this note while you were editing it' });
    await conflictAlert.waitFor();
    await conflictAlert.getByText('See the saved version').click();
    await conflictAlert.getByText('#embargoed').waitFor();

    await page.getByRole('button', { name: 'Save my draft' }).click();
    await page.getByRole('button', { name: 'Edit' }).waitFor();
    await page.getByRole('link', { name: 'Notes' }).click();
    await page.waitForSelector('main[data-screen=notes]');
    await page.getByRole('link', { name: /Embargo revised/ }).waitFor();

    const followedId = installation.seedNote(email, {
        spaceId: proyectosId,
        title: 'Followedrow unique',
        body: 'Matches once.',
    });
    await page.goto('/notes?query=Followedrow');
    await page.getByRole('link', { name: /Followedrow unique/ }).click();
    await page.waitForSelector('main[data-screen=note]');
    await page.getByRole('button', { name: 'Edit' }).click();
    await bodyEditor(page).waitFor();
    await page.getByRole('textbox', { name: 'Title' }).fill('Renamed away from query');
    await page.getByRole('button', { name: 'Save' }).click();
    await page.getByRole('button', { name: 'Edit' }).waitFor();
    await page.goBack();
    await page.waitForSelector('main[data-screen=notes]');
    await page.getByRole('status').filter({ hasText: 'No matches' }).waitFor();
    assert.equal(await page.locator(`a[data-note="${followedId}"]`).count(), 0);

    const spacesTab = await context.newPage();
    await spacesTab.goto('/spaces');
    await spacesTab.getByRole('button', { name: 'New Space' }).click();
    await spacesTab.getByLabel('Name').fill('Ephemeral');
    await spacesTab.getByRole('button', { name: 'Create Space' }).click();
    await spacesTab.getByRole('dialog').getByRole('heading', { name: 'Ephemeral' }).waitFor();

    await page.goto('/notes/new');
    await bodyEditor(page).waitFor();
    await page.getByRole('button', { name: /^Space:/ }).click();
    await page.getByRole('menuitem', { name: 'Ephemeral' }).click();
    await page.getByRole('textbox', { name: 'Title' }).fill('Saved before delete');
    await bodyEditor(page).click();
    await page.keyboard.type('Keep this text.');
    await page.getByRole('button', { name: 'Save' }).click();
    await page.waitForSelector('main[data-screen=note]');
    await page.getByRole('button', { name: 'Edit' }).click();
    await bodyEditor(page).waitFor();

    await spacesTab.getByRole('dialog').getByRole('button', { name: 'Delete Space' }).click();
    await spacesTab.getByRole('alertdialog').getByRole('button', { name: 'Delete' }).click();
    await spacesTab.getByRole('button', { name: /^Ephemeral/ }).waitFor({ state: 'detached' });
    await spacesTab.close();

    await page.getByRole('textbox', { name: 'Title' }).fill('');
    await page.getByRole('button', { name: 'Save' }).click();
    await page.getByText('This note was deleted while you were editing it.').waitFor();
    await page.getByRole('button', { name: 'Save as a new note' }).click();
    await page.getByText('Give the note a non-blank title.').waitFor();
    await page.getByRole('button', { name: 'Save as a new note' }).waitFor();

    await page.getByRole('textbox', { name: 'Title' }).fill('Recovered from deleted space');
    await page.getByRole('button', { name: 'Save as a new note' }).click();
    await page.waitForSelector('main[data-screen=note]');
    await page.getByRole('heading', { name: 'Recovered from deleted space', level: 1 }).waitFor();
    await page.getByText('Keep this text.').waitFor();

    const lastSpaceNoteId = installation.seedNote(email, {
        spaceId: proyectosId,
        title: 'Last space draft',
        body: 'Must survive replacement.',
    });
    await page.goto(`/notes/${lastSpaceNoteId}`);
    await page.getByRole('button', { name: 'Edit' }).click();
    await bodyEditor(page).waitFor();
    await page.getByRole('textbox', { name: 'Title' }).fill('Last space draft edited');
    await installation.callTool(agentToken, 'delete_note', {
        space: proyectosId,
        id: lastSpaceNoteId,
        expected_version: 1,
    });
    await page.route('**/notes/new', async (route) => {
        if (route.request().headers()['x-requested-with'] === 'XMLHttpRequest') {
            await route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ spaces: [] }) });
            return;
        }
        await route.continue();
    });
    await page.getByRole('button', { name: 'Save' }).click();
    await page.getByLabel('New Space name').fill('Replacement Space');
    await page.getByRole('button', { name: 'Create Space' }).click();
    await page.getByRole('button', { name: 'Save as a new note' }).waitFor();
    await page.unroute('**/notes/new');
    await page.getByRole('button', { name: 'Save as a new note' }).click();
    await page.waitForSelector('main[data-screen=note]');
    await page.getByRole('heading', { name: 'Last space draft edited', level: 1 }).waitFor();
    await page.getByText('Must survive replacement.').waitFor();
    await page.getByRole('link', { name: 'Replacement Space' }).waitFor();

    const vanishedId = installation.seedNote(email, {
        spaceId: proyectosId,
        title: 'Vanished before delete',
        body: 'Gone.',
    });
    await page.goto(`/notes/${vanishedId}`);
    await page.getByRole('heading', { name: 'Vanished before delete', level: 1 }).waitFor();
    const deleted = await installation.callTool(agentToken, 'delete_note', {
        space: proyectosId,
        id: vanishedId,
        expected_version: 1,
    });
    assert.equal(deleted.structuredContent.outcome, 'deleted');
    await page.getByRole('button', { name: 'More' }).click();
    await page.getByRole('menuitem', { name: 'Delete note' }).click();
    await page.getByRole('alertdialog').getByRole('button', { name: 'Delete' }).click();
    await page.waitForSelector('main[data-screen=notes]');
    assert.match(page.url(), /\/notes$/);
    await context.close();
});

void test('new note and edit mode stay free of horizontal overflow at 32px root font size', async () => {
    const { context, page } = await signIn(phone);
    await page.goto('/notes/new');
    await bodyEditor(page).waitFor();
    await page.evaluate(() => {
        document.documentElement.style.fontSize = '32px';
    });
    await assertNoHorizontalOverflow(page);

    await page.goto(`/notes/${cafeId}`);
    await page.getByRole('button', { name: 'Edit' }).click();
    await bodyEditor(page).waitFor();
    await page.evaluate(() => {
        document.documentElement.style.fontSize = '32px';
    });
    await assertNoHorizontalOverflow(page);
    await context.close();
});

void test('owner attaches, downloads, and removes files on a note, and downloads still work while paused', async () => {
    const { context, page } = await signIn(phone);
    const noteId = installation.seedNote(email, {
        spaceId: personalId,
        title: 'Rental contract',
        body: 'Key documents attached.',
    });

    await page.goto(`/notes/${noteId}`);
    await page.getByRole('heading', { name: 'Rental contract', level: 1 }).waitFor();
    await page.getByTestId('note-attachments').waitFor();

    const sampleContent = 'item,amount\nrent,1200\n';
    await page.getByTestId('attachment-input').setInputFiles({
        name: 'rent-schedule.csv',
        mimeType: 'text/csv',
        buffer: Buffer.from(sampleContent, 'utf8'),
    });

    const downloadLink = page.getByRole('link', { name: 'rent-schedule.csv' });
    await downloadLink.waitFor();
    const href = await downloadLink.getAttribute('href');
    assert.ok(href && href.startsWith(`/notes/${noteId}/attachments/`), `unexpected href: ${href}`);

    const fetched = await page.request.get(href);
    assert.equal(fetched.status(), 200);
    assert.equal(await fetched.text(), sampleContent);
    assert.equal(fetched.headers()['content-type'], 'application/octet-stream');
    assert.equal(fetched.headers()['x-content-type-options'], 'nosniff');
    assert.equal(fetched.headers()['cache-control'], 'private, no-store');

    await page.evaluate(() => {
        document.documentElement.style.fontSize = '32px';
    });
    await assertNoHorizontalOverflow(page);
    await page.evaluate(() => {
        document.documentElement.style.fontSize = '';
    });

    installation.setModule('notes', false);
    try {
        await page.reload();
        await downloadLink.waitFor();
        assert.equal(await page.getByRole('button', { name: 'Attach file' }).count(), 0);
        assert.equal(await page.getByRole('button', { name: 'Remove rent-schedule.csv' }).count(), 0);
        const pausedFetch = await page.request.get(href);
        assert.equal(pausedFetch.status(), 200);
        assert.equal(await pausedFetch.text(), sampleContent);
    } finally {
        installation.setModule('notes', true);
    }

    await page.reload();
    await page.getByRole('button', { name: 'Remove rent-schedule.csv' }).click();
    await page.getByRole('alertdialog').getByRole('button', { name: 'Remove' }).click();
    await page.getByText('No files attached yet.').waitFor();
    await page
        .getByTestId('note-attachments')
        .getByRole('status')
        .filter({ hasText: 'Removed rent-schedule.csv.' })
        .waitFor();
    const afterRemove = await page.request.get(href);
    assert.equal(afterRemove.status(), 404);

    await context.close();
});

void test('attachments stay usable in edit mode and recover from lost replies, timeouts, deleted notes, and focus/dialog edge cases', async () => {
    const { context, page } = await signIn(phone);
    const noteId = installation.seedNote(email, {
        spaceId: proyectosId,
        title: 'Calibration log',
        body: 'Initial reading.',
    });

    await page.goto(`/notes/${noteId}`);
    await page.getByRole('button', { name: 'Edit' }).click();
    await bodyEditor(page).waitFor();
    await page.getByRole('textbox', { name: 'Title' }).fill('Calibration log (unsaved edit)');

    await page.getByTestId('attachment-input').setInputFiles({
        name: 'June "Field" 32.csv',
        mimeType: 'text/csv',
        buffer: Buffer.from('col\n1\n', 'utf8'),
    });
    await page.getByRole('link', { name: 'June "Field" 32.csv' }).waitFor();
    await page
        .getByTestId('note-attachments')
        .getByRole('status')
        .filter({ hasText: 'Attached June "Field" 32.csv.' })
        .waitFor();
    assert.equal(await page.getByRole('textbox', { name: 'Title' }).inputValue(), 'Calibration log (unsaved edit)');
    assert.equal(installation.note(noteId)?.version, 1);

    await page.getByRole('button', { name: 'Cancel' }).click();
    await page.getByRole('alertdialog').getByRole('button', { name: 'Discard' }).click();
    await page.getByRole('heading', { name: 'Calibration log', level: 1 }).waitFor();

    const longName = 'Calibration_Certificate_2026_Section_B_BeforeService.pdf';
    await page.getByTestId('attachment-input').setInputFiles({
        name: longName,
        mimeType: 'application/pdf',
        buffer: Buffer.from('%PDF-1.4\n1\n', 'utf8'),
    });
    await page.getByRole('link', { name: longName }).waitFor();

    const attachBtn = page.getByRole('button', { name: 'Attach file' });
    await attachBtn.focus();
    await page.keyboard.press('Shift+Tab');
    const focusedTag = await page.evaluate(() => ({
        tag: document.activeElement?.tagName,
        type: (document.activeElement as HTMLInputElement | null)?.type ?? null,
    }));
    assert.notEqual(focusedTag.type, 'file', 'hidden native file input must stay out of tab order');

    await page.evaluate(() => {
        document.documentElement.style.fontSize = '32px';
    });
    const removeLongBtn = page.getByRole('button', { name: `Remove ${longName}` });
    await removeLongBtn.click();
    const dialog = page.getByRole('alertdialog');
    await dialog.waitFor();
    const clipped = await dialog.evaluate((element) => {
        const desc = element.querySelector('p');
        return desc !== null && desc.scrollWidth > desc.clientWidth + 1;
    });
    assert.equal(clipped, false, 'removal dialog filename must wrap inside the dialog');
    await page.keyboard.press('Escape');
    await dialog.waitFor({ state: 'detached' });
    const focusedAfterCancel = await page.evaluate(() => document.activeElement?.getAttribute('aria-label'));
    assert.equal(focusedAfterCancel, `Remove ${longName}`);
    await page.evaluate(() => {
        document.documentElement.style.fontSize = '';
    });

    let dropUploadReply = true;
    await page.route(`**/notes/${noteId}/attachments`, async (route) => {
        if (route.request().method() === 'POST' && dropUploadReply) {
            dropUploadReply = false;
            await route.fetch();
            await route.abort('failed');
            return;
        }
        await route.continue();
    });
    await page.getByTestId('attachment-input').setInputFiles({
        name: 'Field  report.csv',
        mimeType: 'text/csv',
        buffer: Buffer.from('saved before drop', 'utf8'),
    });
    await page.getByRole('link', { name: 'Field report.csv' }).waitFor();
    await page
        .getByTestId('note-attachments')
        .getByRole('status')
        .filter({ hasText: 'Attached Field report.csv.' })
        .waitFor();
    assert.equal(await page.getByRole('button', { name: 'Retry upload' }).count(), 0);
    assert.equal(await page.getByTestId('note-attachments').getByRole('alert').count(), 0);
    await page.unroute(`**/notes/${noteId}/attachments`);

    let timeoutOnce = true;
    await page.route(`**/notes/${noteId}/attachments`, async (route) => {
        if (route.request().method() === 'POST' && timeoutOnce) {
            timeoutOnce = false;
            await route.abort('timedout');
            return;
        }
        await route.continue();
    });
    await page.getByTestId('attachment-input').setInputFiles({
        name: 'after-timeout.txt',
        mimeType: 'text/plain',
        buffer: Buffer.from('retried cleanly', 'utf8'),
    });
    await page.getByRole('button', { name: 'Retry upload' }).waitFor();
    await page.unroute(`**/notes/${noteId}/attachments`);
    await page.getByRole('button', { name: 'Retry upload' }).click();
    await page.getByRole('link', { name: 'after-timeout.txt' }).waitFor();

    let timeoutRemoveReply = true;
    await page.route(`**/notes/${noteId}/attachments/*`, async (route) => {
        if (route.request().method() === 'DELETE' && timeoutRemoveReply) {
            timeoutRemoveReply = false;
            await route.fetch();
            await route.abort('timedout');
            return;
        }
        await route.continue();
    });
    await page.getByRole('button', { name: 'Remove after-timeout.txt' }).click();
    await page.getByRole('alertdialog').getByRole('button', { name: 'Remove' }).click();
    await page.getByRole('link', { name: 'after-timeout.txt' }).waitFor({ state: 'detached' });
    await page
        .getByTestId('note-attachments')
        .getByRole('status')
        .filter({ hasText: 'Removed after-timeout.txt.' })
        .waitFor();
    await page.unroute(`**/notes/${noteId}/attachments/*`);

    await page.getByRole('button', { name: 'Remove Field report.csv' }).click();
    await page.getByRole('alertdialog').waitFor();
    const deleted = await installation.callTool(agentToken, 'delete_note', {
        space: proyectosId,
        id: noteId,
        expected_version: 1,
    });
    assert.equal(deleted.structuredContent.outcome, 'deleted');
    await page.getByRole('alertdialog').getByRole('button', { name: 'Remove' }).click();
    await page.waitForSelector('main[data-screen=notes]');
    assert.match(page.url(), /\/notes$/);

    await context.close();
});
