import assert from 'node:assert/strict';
import { after, before, test } from 'node:test';
import { type Browser, type Route, chromium } from 'playwright';
import { Installation } from './installation.ts';
import { Phone, isRecoveryRead } from './phone.ts';

const signOutDeadline = 10_000;

let browser: Browser;
let installation: Installation;

before(async () => {
    installation = new Installation(Number(process.env.OS_BROWSER_PORT ?? 8690));
    await installation.start();
    browser = await chromium.launch();
});

after(async () => {
    await browser?.close();
    await installation?.stop();
});

async function signedIn(email: string, name: string) {
    await installation.createUser(browser, email, name);
    return Phone.signIn(browser, installation, email);
}

function released() {
    let release = () => {};
    const gate = new Promise<void>((resolve) => {
        release = resolve;
    });
    return { gate, release };
}

async function reachOS(route: Route) {
    const answer = await route.fetch({ maxRedirects: 0 });
    assert.ok(answer.status() < 400, `OS accepted the request first (${answer.status()})`);
}

void test('a save whose reply is lost stays unknown until a Retry OS confirms', async () => {
    const phone = await signedIn('ana@example.com', 'Ana Ruiz');
    await phone.page.route(
        '**/push-subscriptions',
        (route) => reachOS(route).then(() => route.fulfill({ status: 504 })),
        {
            times: 1,
        },
    );

    assert.equal(await phone.answered('/push-subscriptions', () => phone.toggle.click()), 'Status unknown');
    assert.equal(await phone.toggle.count(), 0, 'no switch while the state is unknown');
    const saved = await phone.address();
    assert.deepEqual(installation.phonesOf('ana@example.com'), [saved]);

    await phone.page.route('**/push-subscriptions', (route) => route.fulfill({ status: 422 }), { times: 1 });
    assert.equal(await phone.answered('/push-subscriptions', () => phone.retry.click()), 'Status unknown');
    assert.equal(await phone.answered('/push-subscriptions', () => phone.retry.click()), 'On');
    assert.equal(await phone.address(), saved);
    assert.deepEqual(installation.phonesOf('ana@example.com'), [saved]);
    await phone.close();

    const refused = await signedIn('ari@example.com', 'Ari Soto');
    await refused.page.route('**/push-subscriptions', (route) => route.fulfill({ status: 422 }), { times: 1 });
    assert.equal(await refused.answered('/push-subscriptions', () => refused.toggle.click()), 'Off');
    assert.equal(await refused.retry.count(), 1, 'a refused save offers Retry');
    assert.deepEqual(installation.phonesOf('ari@example.com'), []);
    await refused.close();
});

void test('coming back to Home shows what OS and the phone hold now', async () => {
    const phone = await signedIn('bea@example.com', 'Bea Campos');
    await phone.turnOn();
    installation.forgetPhonesOf('bea@example.com');
    assert.equal(await phone.returnToApp(), 'Off');
    assert.deepEqual(installation.phonesOf('bea@example.com'), []);

    await phone.turnOn();
    const answer = released();
    const answered = released();
    await phone.page.route(
        '**/push-subscriptions/check',
        async (route) => {
            const response = await route.fetch();
            answered.release();
            await answer.gate;
            await route.fulfill({ response });
        },
        { times: 1 },
    );
    const checking = phone.returnToApp();
    await answered.gate;
    await phone.setPermission('denied');
    await phone.page.evaluate(() => document.dispatchEvent(new Event('visibilitychange')));
    answer.release();
    assert.equal(await checking, 'Blocked in Settings');

    await phone.setPermission('granted');
    assert.equal(await phone.returnToApp(), 'On');

    const sent = released();
    const sessionEnded = released();
    await phone.page.route(
        '**/push-subscriptions/check',
        async (route) => {
            sent.release();
            await sessionEnded.gate;
            await route.continue();
        },
        { times: 1 },
    );
    const reread = phone.page.waitForResponse((response) => isRecoveryRead(response.request()));
    await phone.comeBack();
    await Promise.all([sent.gate, reread]);
    await installation.changePassword(browser, 'bea@example.com');
    sessionEnded.release();
    await phone.page.waitForSelector('main[data-screen=login]');
    await phone.close();
});

void test('turning off waits until the phone itself lets go of its subscription', async () => {
    const phone = await signedIn('cai@example.com', 'Cai Mora');
    await phone.turnOn();
    await phone.refuseUnsubscribe(1);

    assert.equal(await phone.answered('/push-subscriptions', () => phone.toggle.click()), 'Status unknown');
    assert.equal(await phone.retry.count(), 1);
    assert.deepEqual(installation.phonesOf('cai@example.com'), []);
    assert.notEqual(await phone.address(), null, 'the phone still holds its subscription');

    assert.equal(await phone.answered('/push-subscriptions', () => phone.retry.click()), 'Off');
    assert.deepEqual(installation.phonesOf('cai@example.com'), []);
    assert.equal(await phone.address(), null);
    await phone.close();
});

void test('signing out while the phone is busy still leaves within the deadline and cleans both copies', async (t) => {
    await t.test('a save that lands before the deadline gives sign-out its address', async () => {
        const phone = await signedIn('dan@example.com', 'Dan Vidal');
        const saved = released();
        const reply = released();
        await phone.page.route(
            '**/push-subscriptions',
            async (route) => {
                const response = await route.fetch();
                saved.release();
                await reply.gate;
                await route.fulfill({ response });
            },
            { times: 1 },
        );
        await phone.toggle.click();
        await saved.gate;
        const address = await phone.address();
        await phone.page.getByRole('button', { name: 'Sign out' }).click();
        await phone.holdNext('getSubscription');
        reply.release();

        await phone.page.waitForSelector('main[data-screen=login]', { timeout: signOutDeadline + 5_000 });
        assert.deepEqual(phone.logouts, [address]);
        assert.deepEqual(installation.phonesOf('dan@example.com'), []);
        await phone.page.waitForFunction(() => window.phone.address() === null);
        await phone.release('getSubscription');
        await phone.close();
    });

    await t.test('a phone that never finishes subscribing cannot hold sign-out past the deadline', async () => {
        const phone = await signedIn('dia@example.com', 'Dia Rey');
        await phone.holdNext('subscribe');
        await phone.toggle.click();
        await phone.page.route('**/logout', (route) => route.abort('internetdisconnected'), { times: 1 });

        const tapped = Date.now();
        const logout = phone.page.waitForRequest('**/logout', { timeout: signOutDeadline + 5_000 });
        const recovered = phone.page.waitForResponse((response) => isRecoveryRead(response.request()), {
            timeout: signOutDeadline + 10_000,
        });
        await phone.page.getByRole('button', { name: 'Sign out' }).click();
        await logout;
        const waited = Date.now() - tapped;
        assert.ok(waited >= signOutDeadline - 500, `sign-out waited for the phone (${waited} ms)`);

        await recovered;
        assert.equal(await phone.settled(), 'Off');
        assert.equal(await phone.screen(), 'home');
        assert.equal(await phone.toggle.count(), 1, 'Home has its switch back');

        const savesBefore = phone.saves.length;
        await phone.release('subscribe');
        await phone.page.waitForFunction(() => window.phone.address() !== null);
        await phone.page.evaluate(() => new Promise((resolve) => setTimeout(resolve, 500)));
        assert.equal(phone.saves.length, savesBefore, 'the late subscription is never saved');
        assert.deepEqual(installation.phonesOf('dia@example.com'), []);
        await phone.close();
    });

    await t.test('a second sign-out reads the phone again once it answers', async () => {
        const phone = await signedIn('dov@example.com', 'Dov Lago');
        await phone.turnOn();
        const address = await phone.address();
        await phone.holdNext('getSubscription');
        await phone.comeBack();
        await phone.page.route('**/logout', (route) => route.abort('internetdisconnected'), { times: 1 });
        await phone.page.route(
            (url) => url.pathname === '/',
            (route) => (isRecoveryRead(route.request()) ? route.abort('internetdisconnected') : route.fallback()),
            { times: 1 },
        );

        const failed = phone.page.waitForEvent('requestfailed', {
            predicate: (request) => isRecoveryRead(request),
            timeout: signOutDeadline + 5_000,
        });
        await phone.page.getByRole('button', { name: 'Sign out' }).click();
        await failed;
        assert.equal(await phone.settled(), 'Status unknown');

        const tapped = Date.now();
        await phone.page.getByRole('button', { name: 'Sign out' }).click();
        await phone.page.waitForSelector('main[data-screen=login]');
        assert.ok(Date.now() - tapped < signOutDeadline / 2, 'the second sign-out did not wait for the old read');
        assert.deepEqual(phone.logouts, [null, address]);
        assert.deepEqual(installation.phonesOf('dov@example.com'), []);
        await phone.page.waitForFunction(() => window.phone.address() === null);

        await phone.release('getSubscription');
        assert.equal(await phone.screen(), 'login');
        assert.deepEqual(installation.phonesOf('dov@example.com'), []);
        await phone.close();
    });
});

void test('a sign-out whose reply is lost ends where OS says it did', async (t) => {
    await t.test('OS signed out: Login, and the phone lets go', async () => {
        const phone = await signedIn('eva@example.com', 'Eva Gil');
        await phone.turnOn();
        await phone.page.route('**/logout', (route) => reachOS(route).then(() => route.abort('connectionreset')), {
            times: 1,
        });
        await phone.page.getByRole('button', { name: 'Sign out' }).click();

        await phone.page.waitForSelector('main[data-screen=login]');
        await phone.page.waitForFunction(() => window.phone.address() === null);
        assert.deepEqual(installation.phonesOf('eva@example.com'), []);
        await phone.close();
    });

    await t.test('OS never heard it: Home keeps the phone on', async () => {
        const phone = await signedIn('eli@example.com', 'Eli Paz');
        await phone.turnOn();
        const address = await phone.address();
        await phone.page.route('**/logout', (route) => route.abort('internetdisconnected'), { times: 1 });
        await phone.page.route(
            (url) => url.pathname === '/',
            (route) => (isRecoveryRead(route.request()) ? route.abort('internetdisconnected') : route.fallback()),
            { times: 1 },
        );
        const failed = phone.page.waitForEvent('requestfailed', { predicate: (request) => isRecoveryRead(request) });
        await phone.page.getByRole('button', { name: 'Sign out' }).click();
        await failed;

        assert.equal(await phone.settled(), 'Status unknown');
        assert.equal(await phone.screen(), 'home');
        assert.equal(await phone.address(), address);
        assert.deepEqual(installation.phonesOf('eli@example.com'), [address]);
        assert.equal(await phone.answered('/push-subscriptions/check', () => phone.retry.click()), 'On');
        assert.deepEqual(installation.phonesOf('eli@example.com'), [address]);
        await phone.close();
    });
});
