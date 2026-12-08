import { router } from '@inertiajs/react';
import { whenIdleAfterLoad } from './idle';

const freshFor = 5_000;
const keptFor = 30_000;

export const prefetchCache = { cacheFor: [freshFor, keptFor] };

const prefetchedAt = new Map<string, number>();

function pageKey(url: string | URL) {
    const parsed = new URL(url, window.location.href);
    return `${parsed.pathname}${parsed.search}`;
}

router.on('prefetched', (event) => {
    prefetchedAt.set(pageKey(event.detail.visit.url), event.detail.fetchedAt);
});

export function prefetchedRecently(url: string) {
    const fetchedAt = prefetchedAt.get(pageKey(url));
    return fetchedAt !== undefined && Date.now() - fetchedAt < freshFor;
}

const resolvedScreens = new Set<string>();

export function resolveScreen(screen: string) {
    if (resolvedScreens.has(screen)) return;
    resolvedScreens.add(screen);
    void router.resolveComponent(screen).catch(() => resolvedScreens.delete(screen));
}

export function resolveScreenWhenIdle(screen: string) {
    if (resolvedScreens.has(screen)) return;
    whenIdleAfterLoad(() => resolveScreen(screen));
}

export function prefetchScreen(href: string, screen: string) {
    resolveScreen(screen);
    router.prefetch(href, { method: 'get' }, prefetchCache);
}
