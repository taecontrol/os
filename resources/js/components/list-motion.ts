import { useCallback, useEffect, useState, useSyncExternalStore } from 'react';
import { flushSync } from 'react-dom';

const reducedMotion = () => window.matchMedia('(prefers-reduced-motion: reduce)').matches;

let listChangesRunning = 0;

export function listChange(update: () => void) {
    const start = (document as Document & { startViewTransition?: (callback: () => void) => ViewTransition })
        .startViewTransition;
    if (!start || reducedMotion()) {
        update();
        return;
    }
    const root = document.documentElement;
    listChangesRunning += 1;
    root.dataset.listChange = '';
    const transition = start.call(document, () => flushSync(update));
    void transition.finished
        .catch(() => {})
        .finally(() => {
            listChangesRunning -= 1;
            if (listChangesRunning === 0) delete root.dataset.listChange;
        });
}

export function useSettled<T>(value: T, hold: boolean, arranged: (a: T, b: T) => boolean) {
    const [settled, setSettled] = useState(value);
    useEffect(() => {
        if (hold || settled === value) return;
        if (arranged(settled, value)) {
            setSettled(value);
            return;
        }
        listChange(() => setSettled(value));
    }, [value, hold, settled, arranged]);
    return settled;
}

export function useMedia(query: string) {
    const subscribe = useCallback(
        (notify: () => void) => {
            const media = window.matchMedia(query);
            media.addEventListener('change', notify);
            return () => media.removeEventListener('change', notify);
        },
        [query],
    );
    return useSyncExternalStore(
        subscribe,
        () => window.matchMedia(query).matches,
        () => false,
    );
}

export function moveName(name: string) {
    return { '--move': name } as React.CSSProperties;
}
