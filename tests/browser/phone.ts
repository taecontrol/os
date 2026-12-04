import type { Browser, Locator, Page, Request } from 'playwright';
import { type Installation, fingerprint, password } from './installation.ts';

type Held = 'getSubscription' | 'subscribe';

interface PhoneControls {
    holdNext(call: Held): void;
    release(call: Held): void;
    refuseUnsubscribe(times: number): void;
    setPermission(permission: NotificationPermission): void;
    address(): string | null;
}

declare global {
    interface Window {
        phone: PhoneControls;
    }
}

const iPhone =
    'Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.7 Mobile/15E148 Safari/604.1';
const busy = ['Checking…', 'Turning on…', 'Turning off…'];

function installPushPlatform() {
    interface Stored {
        permission: NotificationPermission;
        subscription: { endpoint: string; p256dh: string; auth: string } | null;
    }
    const key = 'synthetic-phone';
    const load = (): Stored => {
        const saved = localStorage.getItem(key);
        return saved ? (JSON.parse(saved) as Stored) : { permission: 'granted', subscription: null };
    };
    const save = (stored: Stored) => localStorage.setItem(key, JSON.stringify(stored));
    const encode = (bytes: Uint8Array) =>
        btoa(String.fromCharCode(...bytes))
            .replace(/\+/g, '-')
            .replace(/\//g, '_')
            .replace(/=+$/, '');
    const waiting: Record<string, (() => void)[]> = {};
    const nextHeld = new Set<string>();
    let refusals = 0;
    const gate = (call: string) => {
        if (!nextHeld.delete(call)) return Promise.resolve();
        return new Promise<void>((resolve) => (waiting[call] ??= []).push(resolve));
    };

    window.phone = {
        holdNext: (call) => nextHeld.add(call),
        release: (call) => {
            for (const resolve of waiting[call]?.splice(0) ?? []) resolve();
        },
        refuseUnsubscribe: (times) => {
            refusals = times;
        },
        setPermission: (permission) => save({ ...load(), permission }),
        address: () => load().subscription?.endpoint ?? null,
    };

    const subscription = (data: NonNullable<Stored['subscription']>) => ({
        endpoint: data.endpoint,
        expirationTime: null,
        options: { userVisibleOnly: true },
        toJSON: () => ({
            endpoint: data.endpoint,
            expirationTime: null,
            keys: { p256dh: data.p256dh, auth: data.auth },
        }),
        unsubscribe: async () => {
            if (refusals > 0) {
                refusals -= 1;
                return false;
            }
            const stored = load();
            if (stored.subscription?.endpoint === data.endpoint) save({ ...stored, subscription: null });
            return true;
        },
    });

    Object.defineProperty(window, 'pushManager', {
        value: {
            async getSubscription() {
                await gate('getSubscription');
                const stored = load().subscription;
                return stored ? subscription(stored) : null;
            },
            async subscribe() {
                await gate('subscribe');
                const stored = load();
                if (stored.permission !== 'granted') throw new DOMException('Not allowed.', 'NotAllowedError');
                if (!stored.subscription) {
                    const pair = await crypto.subtle.generateKey({ name: 'ECDH', namedCurve: 'P-256' }, true, [
                        'deriveBits',
                    ]);
                    const publicKey = new Uint8Array(await crypto.subtle.exportKey('raw', pair.publicKey));
                    stored.subscription = {
                        endpoint: `https://web.push.apple.com/synthetic-${encode(crypto.getRandomValues(new Uint8Array(24)))}`,
                        p256dh: encode(publicKey),
                        auth: encode(crypto.getRandomValues(new Uint8Array(16))),
                    };
                    save(stored);
                }
                return subscription(stored.subscription);
            },
        },
    });

    Object.defineProperty(window, 'Notification', {
        value: class {
            static get permission() {
                return load().permission;
            }
            static requestPermission() {
                return Promise.resolve(load().permission);
            }
        },
    });

    const matchMedia = window.matchMedia.bind(window);
    window.matchMedia = (query) => {
        const answer = matchMedia(query);
        if (query.includes('display-mode: standalone')) Object.defineProperty(answer, 'matches', { value: true });
        return answer;
    };
}

export class Phone {
    readonly page: Page;
    readonly logouts: (string | null)[] = [];
    readonly saves: Request[] = [];

    private constructor(page: Page) {
        this.page = page;
        page.setDefaultTimeout(20_000);
        page.on('request', (request) => {
            const path = new URL(request.url()).pathname;
            if (path === '/logout') {
                const endpoint = (request.postDataJSON() as { endpoint?: string } | null)?.endpoint;
                this.logouts.push(endpoint ? fingerprint(endpoint) : null);
            }
            if (path === '/push-subscriptions' && request.method() === 'POST') this.saves.push(request);
        });
    }

    static async signIn(browser: Browser, installation: Installation, email: string) {
        const context = await browser.newContext({
            baseURL: installation.url,
            userAgent: iPhone,
            viewport: { width: 390, height: 844 },
            hasTouch: true,
        });
        await context.addInitScript(installPushPlatform);
        const phone = new Phone(await context.newPage());
        await phone.page.goto('/login');
        await phone.page.fill('input[name=email]', email);
        await phone.page.fill('input[name=password]', password);
        await phone.page.press('input[name=password]', 'Enter');
        await phone.page.waitForSelector('main[data-screen=home]');
        await phone.settled();
        return phone;
    }

    get card(): Locator {
        return this.page.getByRole('region', { name: /^This / });
    }

    get toggle() {
        return this.card.getByRole('switch');
    }

    get retry() {
        return this.card.getByRole('button', { name: /^Retry/ });
    }

    async settled() {
        await this.page.waitForFunction((labels) => {
            const shown = document.querySelector('section[aria-label^="This "] [role=status]')?.textContent ?? '';
            return shown !== '' && !labels.some((label) => shown.startsWith(label));
        }, busy);
        return ((await this.card.getByRole('status').textContent()) ?? '').split('.')[0];
    }

    async showing(label: string, timeout = 10_000) {
        const status = this.card.getByRole('status');
        await status
            .filter({ hasText: new RegExp(`^${label}(\\.|$)`) })
            .waitFor({ timeout })
            .catch(() => undefined);
        return ((await status.textContent()) ?? '').split('.')[0];
    }

    reaches(screen: string, timeout = 10_000) {
        return this.page.waitForSelector(`main[data-screen=${screen}]`, { timeout }).then(
            () => true,
            () => false,
        );
    }

    async landing() {
        const landed = await this.page.waitForFunction((labels) => {
            if (document.querySelector('main[data-screen=login]')) return 'login';
            const shown = document.querySelector('section[aria-label^="This "] [role=status]')?.textContent ?? '';
            return shown !== '' && !labels.some((label) => shown.startsWith(label)) && 'home';
        }, busy);
        return landed.jsonValue();
    }

    async answered(path: string, action: () => Promise<void>) {
        const response = this.page.waitForResponse((response) => new URL(response.url()).pathname === path);
        await action();
        await response;
        return this.settled();
    }

    async turnOn() {
        const shown = await this.answered('/push-subscriptions', () => this.toggle.click());
        if (shown !== 'On') throw new Error(`The phone shows ${shown} instead of On`);
    }

    comeBack() {
        return this.page.evaluate(() => {
            for (const state of ['hidden', 'visible']) {
                Object.defineProperty(document, 'visibilityState', { value: state, configurable: true });
                document.dispatchEvent(new Event('visibilitychange'));
            }
        });
    }

    returnToApp() {
        return this.answered('/push-subscriptions/check', () => this.comeBack());
    }

    async address() {
        const address = await this.page.evaluate(() => window.phone.address());
        return address === null ? null : fingerprint(address);
    }

    holdNext(call: Held) {
        return this.page.evaluate((held) => window.phone.holdNext(held), call);
    }

    release(call: Held) {
        return this.page.evaluate((held) => window.phone.release(held), call);
    }

    refuseUnsubscribe(times: number) {
        return this.page.evaluate((count) => window.phone.refuseUnsubscribe(count), times);
    }

    setPermission(permission: NotificationPermission) {
        return this.page.evaluate((chosen) => window.phone.setPermission(chosen), permission);
    }

    screen() {
        return this.page.locator('main[data-screen]').getAttribute('data-screen');
    }

    close() {
        return this.page.context().close();
    }
}

export function isRecoveryRead(request: Request) {
    return (
        request.method() === 'GET' &&
        new URL(request.url()).pathname === '/' &&
        request.headers()['x-inertia'] === 'true'
    );
}
