import { router } from '@inertiajs/react';
import { Button } from '@ui-sdk/react/button';
import { Switch, SwitchThumb } from '@ui-sdk/react/switch';
import { useEffect, useSyncExternalStore } from 'react';
import { moveName } from './list-motion';
import { screenChange } from './motion';
import { SectionLabel, Spinner, card, focusRing, muted } from './ui';

type Busy = 'checking' | 'turning-on' | 'turning-off';
type Unconfirmed = 'check' | 'turn-on' | 'turn-off';
type Settled = 'off' | 'on' | 'blocked' | 'turn-on-failed' | `unknown-after-${Unconfirmed}`;
type CardState = Busy | Settled;
type Unsupported = 'not-set-up' | 'safari' | 'old-ios' | 'unavailable';
type Answer = 'confirmed' | 'refused' | 'unanswered';
type TurnOnFrom = 'off' | 'turn-on-failed' | 'unknown-after-turn-on';

const requestTimeout = 10_000;
const cleanupAttempts = 2;
const writeConfirmed = 204;
const refusedBeforeWriting = new Set([419, 422]);
const sessionEnded = 401;
const loginPage = 'auth/Login';

class SignedOut extends Error {}
class Expired extends Error {}

class Operation {
    recheck = false;
    known: PushSubscription | null = null;
    done: Promise<void> = Promise.resolve();

    constructor(readonly kind: Busy) {}

    get live() {
        return operation === this;
    }

    async wait<T>(promise: Promise<T>): Promise<T> {
        const value = await promise;
        if (!this.live) throw new Expired();
        return value;
    }
}

const interrupted: Record<Busy, Settled> = {
    checking: 'unknown-after-check',
    'turning-on': 'turn-on-failed',
    'turning-off': 'unknown-after-turn-off',
};

let current: CardState = 'checking';
let operation: Operation | null = null;
let leaving = false;
let departure: Departure | null = null;
let unsaved: PushSubscription | null = null;
const listeners = new Set<() => void>();

function subscribe(listener: () => void) {
    listeners.add(listener);
    return () => listeners.delete(listener);
}

function show(next: CardState) {
    current = next;
    for (const listener of listeners) listener();
}

function run(next: Busy, work: (op: Operation) => Promise<Settled>) {
    if (operation || leaving) return;
    const op = new Operation(next);
    operation = op;
    show(next);
    op.done = started(() => work(op)).then(
        (settled) => {
            if (op.live) settle(permitted(settled));
        },
        (error: unknown) => {
            if (!op.live) return;
            if (error instanceof SignedOut) {
                operation = null;
                leaveForLogin();
            } else settle(interrupted[next]);
        },
    );
}

function settle(next: Settled) {
    operation = null;
    show(next);
}

function permitted(settled: Settled): Settled {
    if (settled !== 'on' && settled !== 'off') return settled;
    if (Notification.permission === 'denied') return 'blocked';
    return Notification.permission === 'granted' ? settled : 'off';
}

function leaveForLogin() {
    unsaved = null;
    if (leaving) return;
    router.visit('/login', { replace: true, viewTransition: screenChange('leave') });
}

function started(work: () => Promise<Settled>) {
    try {
        return work();
    } catch (error) {
        return Promise.reject(error);
    }
}

function within<T>(promise: Promise<T>, deadline: number): Promise<{ value: T } | undefined> {
    let timer: ReturnType<typeof setTimeout> | undefined;
    const expired = new Promise<undefined>((resolve) => {
        timer = setTimeout(() => resolve(undefined), Math.max(0, deadline - Date.now()));
    });
    return Promise.race([promise.then((value) => ({ value })), expired]).finally(() => clearTimeout(timer));
}

function pushManager() {
    return (window as Window & { pushManager?: PushManager }).pushManager;
}

function isIPhone() {
    return /iPhone|iPod/.test(navigator.userAgent);
}

function unsupported(pushKey: string | null): Unsupported | null {
    if (pushKey === null) return 'not-set-up';
    const standalone =
        window.matchMedia('(display-mode: standalone)').matches ||
        (navigator as Navigator & { standalone?: boolean }).standalone === true;
    const declarativePush = typeof Notification !== 'undefined' && pushManager() !== undefined;
    if (standalone && declarativePush) return null;
    if (!isIPhone()) return 'unavailable';
    return standalone ? 'old-ios' : 'safari';
}

function xsrfToken() {
    const cookie = document.cookie.split('; ').find((entry) => entry.startsWith('XSRF-TOKEN='));
    return cookie ? decodeURIComponent(cookie.slice('XSRF-TOKEN='.length)) : '';
}

async function ask(method: 'POST' | 'DELETE', url: string, body: object): Promise<Response | null> {
    const response = await reach(method, url, body);
    if (response?.status === sessionEnded) throw new SignedOut();
    return response;
}

async function reach(method: 'POST' | 'DELETE', url: string, body: object): Promise<Response | null> {
    try {
        return await fetch(url, {
            method,
            credentials: 'same-origin',
            headers: {
                Accept: 'application/json',
                'Content-Type': 'application/json',
                'X-Requested-With': 'XMLHttpRequest',
                'X-XSRF-TOKEN': xsrfToken(),
            },
            body: JSON.stringify(body),
            signal: AbortSignal.timeout(requestTimeout),
        });
    } catch {
        return null;
    }
}

async function send(method: 'POST' | 'DELETE', url: string, body: object): Promise<Answer> {
    const response = await ask(method, url, body);
    if (response?.status === writeConfirmed) return 'confirmed';
    if (response && refusedBeforeWriting.has(response.status)) return 'refused';
    return 'unanswered';
}

async function heldFrom(response: Response | null) {
    if (response?.status !== 200) return undefined;
    const answer: unknown = await response.json().catch(() => undefined);
    if (typeof answer !== 'object' || answer === null || !('held' in answer)) return undefined;
    return typeof answer.held === 'boolean' ? answer.held : undefined;
}

async function check(op: Operation): Promise<Settled> {
    const unresolved = departure;
    if (unresolved) {
        const whereabouts = (await op.wait(within(reconcile(unresolved), Date.now() + requestTimeout)))?.value;
        if (whereabouts === undefined) return 'unknown-after-check';
        if (whereabouts === 'signed-out') return 'off';
    }
    let settled: Settled;
    do {
        op.recheck = false;
        settled = await checkOnce(op);
    } while (op.recheck);
    return settled;
}

async function checkOnce(op: Operation): Promise<Settled> {
    if (Notification.permission === 'denied') return 'blocked';
    const manager = pushManager();
    if (!manager) return 'off';
    const subscription = await op.wait(manager.getSubscription());
    op.known = subscription;
    if (Notification.permission !== 'granted' || !subscription) return 'off';
    const held = await op.wait(
        ask('POST', '/push-subscriptions/check', { endpoint: subscription.endpoint }).then(heldFrom),
    );
    if (held === undefined) return 'unknown-after-check';
    return held ? 'on' : 'off';
}

function serverKey(pushKey: string) {
    const base64 = pushKey.replace(/-/g, '+').replace(/_/g, '/');
    return Uint8Array.from(atob(base64), (character) => character.charCodeAt(0));
}

function read(manager: PushManager): Promise<PushSubscription | null | undefined> {
    return manager.getSubscription().catch(() => undefined);
}

async function dropped(manager: PushManager, subscription: PushSubscription) {
    if (await subscription.unsubscribe().catch(() => false)) return true;
    const left = await read(manager);
    return left === null || (left !== undefined && left.endpoint !== subscription.endpoint);
}

async function freshSubscription(op: Operation, manager: PushManager, pushKey: string) {
    const left = await op.wait(read(manager));
    if (left === undefined) return null;
    op.known = left;
    if (left && !(await op.wait(dropped(manager, left)))) return null;
    const options = { userVisibleOnly: true, applicationServerKey: serverKey(pushKey) };
    return op.wait(manager.subscribe(options).catch(() => null));
}

function turnOn(pushKey: string, from: TurnOnFrom) {
    const notSaved: Settled = from === 'unknown-after-turn-on' ? from : 'turn-on-failed';
    return (op: Operation): Promise<Settled> => {
        const prompt = Notification.permission === 'default' ? Notification.requestPermission() : null;
        return (async () => {
            const permission = prompt ? await op.wait(prompt) : Notification.permission;
            if (permission === 'denied') return 'blocked';
            if (permission !== 'granted') return 'off';
            const manager = pushManager();
            if (!manager) return notSaved;
            if (from === 'off' || unsaved === null) {
                unsaved = await freshSubscription(op, manager, pushKey);
                if (unsaved === null) return notSaved;
            }
            op.known = unsaved;
            const { endpoint, keys } = unsaved.toJSON();
            const answer = await op.wait(
                send('POST', '/push-subscriptions', { endpoint, p256dh: keys?.p256dh, auth: keys?.auth }),
            );
            if (answer === 'confirmed') {
                unsaved = null;
                return 'on';
            }
            return answer === 'refused' ? notSaved : 'unknown-after-turn-on';
        })();
    };
}

async function turnOff(op: Operation): Promise<Settled> {
    const manager = pushManager();
    if (!manager) return 'off';
    const subscription = await op.wait(manager.getSubscription());
    op.known = subscription;
    if (!subscription) return 'off';
    const answer = await op.wait(send('DELETE', '/push-subscriptions', { endpoint: subscription.endpoint }));
    if (answer !== 'confirmed') return 'unknown-after-turn-off';
    return (await op.wait(dropped(manager, subscription))) ? 'off' : 'unknown-after-turn-off';
}

class Departure {
    constructor(
        readonly endpoint: string | undefined,
        private readonly subscription: PushSubscription | null,
    ) {}

    signedOut = () => {
        if (departure !== this) return;
        departure = null;
        unsaved = null;
        const manager = pushManager();
        if (manager && this.subscription) void dropFromPhone(manager, this.subscription);
    };

    finished = () => {
        if (departure !== this || !leaving) return;
        leaving = false;
        run('checking', check);
    };

    stayed() {
        if (departure === this) departure = null;
    }
}

function reconcile(unresolved: Departure): Promise<'signed-in' | 'signed-out' | undefined> {
    return new Promise((resolve) => {
        router.flushAll();
        router.reload({
            onSuccess: (page) => {
                if (page.component === loginPage) {
                    unresolved.signedOut();
                    resolve('signed-out');
                } else {
                    unresolved.stayed();
                    resolve('signed-in');
                }
            },
            onNetworkError: () => false,
            onHttpException: () => false,
            onFinish: () => resolve(undefined),
        });
    });
}

export async function leaveThisDevice(): Promise<Departure | null> {
    if (leaving) return null;
    leaving = true;
    const deadline = Date.now() + requestTimeout;
    const inFlight = operation;
    const manager = pushManager();
    let observed: PushSubscription | null | undefined;
    if (!inFlight || (await within(inFlight.done, deadline))) {
        observed = manager ? (await within(read(manager), deadline))?.value : undefined;
    } else if (inFlight.live) settle('unknown-after-check');
    const subscription = observed === undefined ? (inFlight?.known ?? null) : observed;
    departure = new Departure(subscription?.endpoint, subscription);
    return departure;
}

async function dropFromPhone(manager: PushManager, subscription: PushSubscription) {
    for (let attempt = 0; attempt < cleanupAttempts; attempt += 1) {
        if ((await within(dropped(manager, subscription), Date.now() + requestTimeout))?.value) return;
    }
}

const settledCopy: Record<Settled | Busy, [string, string]> = {
    checking: ['Checking…', ''],
    'turning-on': ['Turning on…', ''],
    'turning-off': ['Turning off…', ''],
    off: ['Off', ''],
    on: ['On', ''],
    blocked: [
        'Blocked in Settings',
        'On this {device}, open Settings › Apps › OS › Notifications and turn on Allow Notifications.',
    ],
    'turn-on-failed': ['Off', 'OS couldn’t turn on notifications on this {device}.'],
    'unknown-after-check': ['Status unknown', 'OS couldn’t check this {device}.'],
    'unknown-after-turn-on': ['Status unknown', 'OS couldn’t confirm that notifications are on for this {device}.'],
    'unknown-after-turn-off': ['Status unknown', 'OS couldn’t confirm notifications are off on this {device}.'],
};

const unsupportedCopy: Record<Unsupported, [string, string]> = {
    'not-set-up': ['Not set up', 'Notifications aren’t set up on this OS yet.'],
    safari: ['Unavailable in Safari', 'Add OS to your Home Screen from the Share menu, then open it there.'],
    'old-ios': ['iOS update needed', 'Update this iPhone to iOS 18.4 or later to use notifications.'],
    unavailable: ['Unavailable here', 'Notifications work in OS on iPhone, opened from the Home Screen.'],
};

const retryLabels: Partial<Record<CardState, string>> = {
    'turn-on-failed': 'Retry turning on notifications',
    'unknown-after-check': 'Retry checking notifications',
    'unknown-after-turn-on': 'Retry turning on notifications',
    'unknown-after-turn-off': 'Retry turning off notifications',
};

function retry(state: CardState, pushKey: string) {
    if (state === 'unknown-after-turn-off') run('turning-off', turnOff);
    else if (state === 'unknown-after-check') run('checking', check);
    else if (state === 'turn-on-failed' || state === 'unknown-after-turn-on') run('turning-on', turnOn(pushKey, state));
}

function useThisDevice(pushKey: string | null) {
    const state = useSyncExternalStore(subscribe, () => current);
    const missing = unsupported(pushKey);
    useEffect(() => {
        if (missing !== null) return;
        leaving = false;
        run('checking', check);
        const returned = () => {
            if (document.visibilityState !== 'visible') return;
            if (operation?.kind === 'checking') operation.recheck = true;
            else run('checking', check);
        };
        document.addEventListener('visibilitychange', returned);
        return () => document.removeEventListener('visibilitychange', returned);
    }, [missing]);
    return { state, missing };
}

export function ThisDevice({ pushKey }: { pushKey: string | null }) {
    const { state, missing } = useThisDevice(pushKey);
    const device = isIPhone() ? 'iPhone' : 'device';
    const label = `This ${device}`;
    const [status, template] = missing ? unsupportedCopy[missing] : settledCopy[state];
    const note = template.replace('{device}', device);
    const toggle = missing === null && (state === 'off' || state === 'on');
    const spinning = missing === null && (state === 'checking' || state === 'turning-on' || state === 'turning-off');
    const retryLabel = missing === null ? retryLabels[state] : undefined;
    return (
        <section aria-label={label} data-move="" style={moveName('card-device')}>
            <SectionLabel>{label}</SectionLabel>
            <div className={card}>
                <div className="flex flex-wrap items-center gap-x-3 gap-y-1.5 px-4 py-2.5">
                    <span
                        aria-hidden="true"
                        className="grid size-9 shrink-0 place-items-center rounded-[9px] bg-neutral-200/80 text-neutral-700 dark:bg-neutral-800 dark:text-neutral-200"
                    >
                        <BellIcon />
                    </span>
                    <div className="min-w-0 flex-[1_1_7rem] [overflow-wrap:anywhere]">
                        <h3 className="text-[1rem] leading-[1.3125] font-medium">Notifications</h3>
                        <p
                            id="device-status"
                            role="status"
                            aria-atomic="true"
                            className={`text-[0.8125rem] leading-[1.385] ${muted}`}
                        >
                            {status}
                            {note ? <span className="sr-only">. {note}</span> : null}
                        </p>
                    </div>
                    {toggle ? (
                        <Switch
                            checked={state === 'on'}
                            onCheckedChange={() => {
                                if (state === 'on') run('turning-off', turnOff);
                                else if (pushKey !== null) run('turning-on', turnOn(pushKey, 'off'));
                            }}
                            aria-label={`Notifications on this ${device}`}
                            aria-describedby="device-status"
                            className={`group ml-auto grid min-h-11 min-w-12 cursor-pointer place-items-center rounded-md ${focusRing}`}
                        >
                            <span className="flex h-[28px] w-[46px] items-center rounded-full bg-[#898989] p-[3px] transition-colors duration-200 group-aria-checked:bg-[#187848] dark:bg-[#636363] dark:group-aria-checked:bg-[#258c56]">
                                <SwitchThumb className="size-[22px] rounded-full bg-white shadow-[0_1px_3px_#0003] transition-transform duration-200 group-aria-checked:translate-x-[18px]" />
                            </span>
                        </Switch>
                    ) : null}
                    {spinning ? (
                        <span aria-hidden="true" className="ml-auto grid min-h-11 min-w-12 place-items-center">
                            <Spinner />
                        </span>
                    ) : null}
                    {retryLabel && pushKey !== null ? (
                        <Button
                            aria-label={`${retryLabel} on this ${device}`}
                            onClick={() => retry(state, pushKey)}
                            className={`ml-auto min-h-11 rounded-lg bg-neutral-100 px-3 text-[0.9375rem] font-semibold hover:bg-neutral-200 dark:bg-neutral-800 dark:hover:bg-neutral-700 ${focusRing}`}
                        >
                            Retry
                        </Button>
                    ) : null}
                </div>
                {note ? (
                    <p
                        aria-hidden="true"
                        className={`ml-4 border-t border-neutral-200 py-2.5 pr-4 pb-3 text-[0.8125rem] leading-[1.385] text-pretty dark:border-neutral-800 ${muted}`}
                    >
                        {note}
                    </p>
                ) : null}
            </div>
        </section>
    );
}

function BellIcon() {
    return (
        <svg
            aria-hidden="true"
            viewBox="0 0 24 24"
            className="size-5"
            fill="none"
            stroke="currentColor"
            strokeWidth={1.65}
            strokeLinecap="round"
            strokeLinejoin="round"
        >
            <path d="M18 10a6 6 0 0 0-12 0c0 5-2.3 5.5-2.3 7h16.6c0-1.5-2.3-2-2.3-7ZM9.5 20a3.2 3.2 0 0 0 5 0" />
        </svg>
    );
}
