import assert from 'node:assert/strict';
import { after, before, test } from 'node:test';
import { type Browser, type Page, chromium } from 'playwright';
import { Installation } from './installation.ts';

let browser: Browser;
let installation: Installation;
let page: Page;
let token = '';
let personal = 0;

const email = 'mara@example.com';

interface Written {
    task: { id: number; version: number };
}

interface Timeline {
    task: { timeline: { kind: string; body: string | null; author: { kind: string } }[] };
}

async function call<T>(name: string, args: Record<string, unknown>) {
    const result = await installation.callTool(token, name, args);
    assert.equal(result.isError, false, `${name} refused: ${JSON.stringify(result)}`);
    return result.structuredContent as T;
}

async function timeline(id: number) {
    return (await call<Timeline>('get_task', { id })).task.timeline;
}

async function newTask(title: string) {
    return (
        await call<Written>('create_task', {
            space: personal,
            title,
            outcome: 'Backups run every night.',
            owner_agent: 'Sagan',
            agent: 'Sagan',
        })
    ).task;
}

async function ask(task: { id: number; version: number }, question: string) {
    return (
        await call<Written>('update_task', {
            space: personal,
            id: task.id,
            expected_version: task.version,
            status: 'waiting_on_you',
            question,
            agent: 'Sagan',
        })
    ).task;
}

before(async () => {
    installation = new Installation(Number(process.env.OS_BROWSER_TASKS_PORT ?? 8698), { modules: 'tasks' });
    await installation.start();
    installation.setModule('tasks', true);
    browser = await chromium.launch();
    ({ page } = await installation.signedInPage(browser, email, 'Mara Diaz'));
    const connection = installation.seedConnection(email, { client: 'claude-ai', name: 'Claude' });
    personal = installation.seedSpace(email, 'Personal');
    for (const capability of ['tasks.read', 'tasks.write']) {
        installation.seedSpaceGrant(email, { connectionId: connection, spaceId: personal, capability });
    }
    installation.seedAgent(email, 'Sagan');
    token = installation.seedAgentToken(email, connection);
});

after(async () => {
    await browser?.close();
    await installation?.stop();
});

void test('an answer drafted for one question never answers the question that replaced it', async () => {
    const created = await newTask('Decide on the backup provider');
    const asked = await ask(created, 'Restic to B2 or Time Machine to the NAS?');
    await page.goto(`/tasks/${created.id}`);
    const answer = page.getByRole('textbox', { name: 'Your answer to Sagan' });
    await answer.fill('Restic to B2.');

    await ask(asked, 'Should the backups also cover the photo library?');
    await page.getByRole('button', { name: 'Send answer' }).click();

    await page.getByText('Sagan changed the question while you were writing.').waitFor();
    await page
        .getByRole('region', { name: 'Sagan asks' })
        .getByText('Should the backups also cover the photo library?')
        .waitFor();
    assert.equal(await answer.inputValue(), 'Restic to B2.');
    assert.equal(await page.getByRole('button', { name: 'Send answer' }).count(), 0);
    assert.equal((await timeline(created.id)).filter((entry) => entry.kind === 'comment').length, 0);

    await page.getByRole('button', { name: 'Answer the new question' }).click();
    await answer.fill('Yes, the photos too.');
    await page.getByRole('button', { name: 'Send answer' }).click();
    await page.getByRole('status').getByText('Answer sent. The task is back in progress.').waitFor();
    const entries = (await timeline(created.id)).slice(-3);
    assert.deepEqual(
        entries.map((entry) => [entry.kind, entry.author.kind, entry.body]),
        [
            ['status', 'agent', 'Should the backups also cover the photo library?'],
            ['comment', 'user', 'Yes, the photos too.'],
            ['status', 'user', null],
        ],
    );
});

void test('a comment saved before its response was lost is not offered again', async () => {
    const created = await newTask('Order the printed schedules');
    await page.goto(`/tasks/${created.id}`);
    await page.route('**/tasks/*/comments', async (route) => {
        await route.fetch();
        await route.abort('failed');
    });
    const comment = page.getByRole('textbox', { name: 'Add a comment' });
    await comment.fill('Please order the printed schedules.');
    await page.getByRole('button', { name: 'Comment' }).click();

    await page.getByRole('status').getByText('Comment added.').waitFor();
    await page.unroute('**/tasks/*/comments');
    assert.equal(await comment.inputValue(), '');
    const saved = (await timeline(created.id)).filter(
        (entry) => entry.kind === 'comment' && entry.body === 'Please order the printed schedules.',
    );
    assert.equal(saved.length, 1);
});

void test('the comment field holds still while a comment is sending', async () => {
    const created = await newTask('Book the workshop room');
    await page.goto(`/tasks/${created.id}`);
    let release = () => {};
    const held = new Promise<void>((resolve) => {
        release = resolve;
    });
    await page.route('**/tasks/*/comments', async (route) => {
        await held;
        await route.continue();
    });
    const comment = page.getByRole('textbox', { name: 'Add a comment' });
    await comment.fill('Deliver at noon.');
    await page.getByRole('button', { name: 'Comment' }).click();

    await page.getByRole('button', { name: 'Adding…' }).waitFor();
    assert.equal(await comment.getAttribute('readonly'), '');
    release();
    await page.getByRole('status').getByText('Comment added.').waitFor();
    await page.unroute('**/tasks/*/comments');
    assert.equal(await comment.getAttribute('readonly'), null);
});

void test('a comment that never reached OS is not reported as added when another tab comments meanwhile', async () => {
    const created = await newTask('Collect the signed forms');
    await page.goto(`/tasks/${created.id}`);
    const other = await page.context().newPage();
    await other.goto(`/tasks/${created.id}`);
    await page.route('**/tasks/*/comments', async (route) => {
        await other.getByRole('textbox', { name: 'Add a comment' }).fill('Print the schedules.');
        await other.getByRole('button', { name: 'Comment' }).click();
        await other.getByRole('status').getByText('Comment added.').waitFor();
        await route.abort('failed');
    });
    const comment = page.getByRole('textbox', { name: 'Add a comment' });
    await comment.fill('Bring the signed form.');
    await page.getByRole('button', { name: 'Comment' }).click();

    await page.getByText('Couldn’t reach OS, so your comment wasn’t added. Try again.').waitFor();
    await page.unroute('**/tasks/*/comments');
    await other.close();
    assert.equal(await comment.inputValue(), 'Bring the signed form.');
    assert.deepEqual(
        (await timeline(created.id)).filter((entry) => entry.kind === 'comment').map((entry) => entry.body),
        ['Print the schedules.'],
    );
});

void test('closing a task leaves no stale prefetched board behind', async () => {
    const created = await newTask('Renew the domain');
    await page.goto(`/tasks/${created.id}`);
    await page.getByRole('link', { name: 'This cycle' }).hover();
    await page.waitForTimeout(300);
    await page.getByRole('button', { name: 'Mark done' }).click();
    await page.getByRole('status').getByText('Marked done.').waitFor();
    await page.getByRole('link', { name: 'History' }).first().click();
    await page.waitForURL('**/tasks?view=history');
    await page.getByRole('link', { name: 'This cycle' }).click();
    await page.waitForURL(/\/tasks$/);
    await page.waitForTimeout(300);
    assert.equal(await page.getByText('Renew the domain').count(), 0);
});

void test('a done whose response was lost shows the task as OS saved it', async () => {
    const created = await newTask('Send the invoice');
    await page.goto(`/tasks/${created.id}`);
    await page.route('**/tasks/*/status', async (route) => {
        await route.fetch();
        await route.abort('failed');
    });
    await page.getByRole('button', { name: 'Mark done' }).click();
    await page.getByRole('link', { name: 'History' }).first().waitFor();
    await page.unroute('**/tasks/*/status');
    assert.equal(await page.getByRole('button', { name: 'Mark done' }).count(), 0);
    const closings = (await timeline(created.id)).filter((entry) => entry.kind === 'status');
    assert.equal(closings.length, 1);
});

void test('a refused close lists the subtasks that are open now', async () => {
    const parent = await newTask('Prepare the exhibition catalogue');
    const child = (
        await call<Written>('create_task', {
            space: personal,
            parent: parent.id,
            title: 'Check artist credits',
            outcome: 'Every credit matches the contract.',
            owner_agent: 'Sagan',
            agent: 'Sagan',
        })
    ).task;
    await page.goto(`/tasks/${parent.id}`);
    await page.getByRole('button', { name: 'Mark done' }).click();
    const refusal = page.getByRole('alert').filter({ hasText: 'Not yet.' });
    await refusal.getByText('Not yet. 1 subtask still open:').waitFor();
    assert.equal(await refusal.getByRole('link', { name: 'Check artist credits' }).count(), 1);

    await call<Written>('update_task', {
        space: personal,
        id: child.id,
        expected_version: child.version,
        status: 'done',
        agent: 'Sagan',
    });
    await page.evaluate(() => document.dispatchEvent(new Event('visibilitychange')));
    await refusal.waitFor({ state: 'detached' });
    await page.getByRole('button', { name: 'Mark done' }).click();
    await page.getByRole('status').getByText('Marked done.').waitFor();
});
