const idleFallbackDelay = 300;
const idleDeadline = 2000;

type Cancel = () => void;

function onIdle(task: () => void): Cancel {
    if (typeof window.requestIdleCallback === 'function') {
        const handle = window.requestIdleCallback(task, { timeout: idleDeadline });
        return () => window.cancelIdleCallback(handle);
    }
    const timer = window.setTimeout(task, idleFallbackDelay);
    return () => window.clearTimeout(timer);
}

export function whenIdleAfterLoad(task: () => void): Cancel {
    if (typeof window === 'undefined') return () => undefined;
    if (document.readyState === 'complete') return onIdle(task);
    let cancelIdle: Cancel | undefined;
    const schedule = () => {
        cancelIdle = onIdle(task);
    };
    window.addEventListener('load', schedule, { once: true });
    return () => {
        window.removeEventListener('load', schedule);
        cancelIdle?.();
    };
}

export function whenIdleAfterSettling(task: () => void, settleMs: number): Cancel {
    let cancelIdle: Cancel | undefined;
    const timer = window.setTimeout(() => {
        cancelIdle = whenIdleAfterLoad(task);
    }, settleMs);
    return () => {
        window.clearTimeout(timer);
        cancelIdle?.();
    };
}

export type Preloader<T> = (() => Promise<T>) & { loaded: () => T | undefined };

export function preloader<T>(load: () => Promise<T>): Preloader<T> {
    let loading: Promise<T> | undefined;
    let loaded: T | undefined;
    const get = () => {
        loading ??= load().then(
            (value) => (loaded = value),
            (error: unknown) => {
                loading = undefined;
                throw error;
            },
        );
        return loading;
    };
    return Object.assign(get, { loaded: () => loaded });
}
