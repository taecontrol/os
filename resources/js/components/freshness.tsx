import { router, usePage } from '@inertiajs/react';
import { useEffect, useState } from 'react';
import { prefetchedRecently } from './prefetch';
import { Notice } from './ui';

const longestTimer = 2_147_483_647;
const settleDelay = 1000;
const retryDelay = 5000;

let rereadRestored: (() => void) | undefined;

const navigationStartedAt = 0;
let pageVisitStartedAt = navigationStartedAt;
const rereadStartedAt = new WeakMap<object, number>();

router.on('start', (event) => {
    if (!event.detail.visit.async) pageVisitStartedAt = performance.now();
});

router.on('navigate', (event) => {
    if (event.detail.type === 'history' || (event.detail.cached && !prefetchedRecently(event.detail.page.url))) {
        rereadRestored?.();
    }
});

function rereadWhenRestored(read: () => void) {
    rereadRestored = read;
    return () => {
        if (rereadRestored === read) rereadRestored = undefined;
    };
}

function readStartOf(props: object) {
    return rereadStartedAt.get(props) ?? pageVisitStartedAt;
}

function reread(onFailure: () => void) {
    const startedAt = performance.now();
    router.flushAll();
    router.reload({
        onBeforeUpdate: (page) => {
            rereadStartedAt.set(page.props, startedAt);
        },
        onNetworkError: () => {
            onFailure();
            return false;
        },
        onHttpException: () => {
            onFailure();
            return false;
        },
    });
}

export function useFreshScreen(untilNextChange?: number) {
    const { props } = usePage();
    const [failedRefreshOf, setFailedRefreshOf] = useState<object | null>(null);
    useEffect(() => {
        let shown = true;
        let timer: number | undefined;
        const after = (delay: number) => {
            window.clearTimeout(timer);
            timer = window.setTimeout(check, Math.min(delay, longestTimer));
        };
        const check = () => {
            window.clearTimeout(timer);
            reread(() => {
                if (!shown) return;
                setFailedRefreshOf(props);
                if (document.visibilityState === 'visible') after(retryDelay);
            });
        };
        const returned = () => {
            if (document.visibilityState === 'visible') check();
        };
        const restored = (event: PageTransitionEvent) => {
            if (event.persisted) check();
        };
        if (untilNextChange !== undefined)
            after(readStartOf(props) + untilNextChange + settleDelay - performance.now());
        const forget = rereadWhenRestored(check);
        document.addEventListener('visibilitychange', returned);
        window.addEventListener('pageshow', restored);
        return () => {
            shown = false;
            window.clearTimeout(timer);
            forget();
            document.removeEventListener('visibilitychange', returned);
            window.removeEventListener('pageshow', restored);
        };
    }, [props, untilNextChange]);
    return { refreshFailed: failedRefreshOf === props };
}

export function RefreshFailed({ announce = true }: { announce?: boolean }) {
    return (
        <div className="animate-note-in">
            <Notice announce={announce}>
                Couldn’t check for changes, so what you see may be out of date. OS keeps trying.
            </Notice>
        </div>
    );
}
