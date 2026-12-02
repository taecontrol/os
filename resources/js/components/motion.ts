import { useCallback, useLayoutEffect, useRef, useSyncExternalStore } from 'react';

export type ScreenChange = 'enter' | 'leave' | 'swap';

const reducedMotion = () => window.matchMedia('(prefers-reduced-motion: reduce)').matches;

export function screenChange(kind: ScreenChange) {
    return (transition: ViewTransition) => {
        const root = document.documentElement;
        const from = currentScreen();
        if (reducedMotion()) {
            transition.skipTransition();
            return;
        }
        root.dataset.screenChange = kind;
        void transition.updateCallbackDone.then(() => {
            if (currentScreen() === from) transition.skipTransition();
        });
        void transition.finished.finally(() => {
            if (root.dataset.screenChange === kind) delete root.dataset.screenChange;
        });
    };
}

function currentScreen() {
    return document.querySelector<HTMLElement>('[data-screen]')?.dataset.screen;
}

export function useGlide<T extends HTMLElement>() {
    const ref = useRef<T>(null);
    const settledTop = useRef<number | null>(null);
    useLayoutEffect(() => {
        const node = ref.current;
        if (!node) return;
        const top = node.offsetTop;
        const from = settledTop.current;
        settledTop.current = top;
        if (from === null || from === top || reducedMotion()) return;
        node.animate([{ transform: `translateY(${from - top}px)` }, { transform: 'none' }], {
            duration: 240,
            easing: 'cubic-bezier(0.2, 0.8, 0.2, 1)',
        });
    });
    return ref;
}

const keyboardHeightLimit = 600;

function visibleHeight() {
    return window.visualViewport?.height ?? window.innerHeight;
}

function watchVisibleHeight(notify: () => void) {
    window.addEventListener('resize', notify);
    window.visualViewport?.addEventListener('resize', notify);
    return () => {
        window.removeEventListener('resize', notify);
        window.visualViewport?.removeEventListener('resize', notify);
    };
}

export function useShortViewport() {
    return useSyncExternalStore(
        watchVisibleHeight,
        () => visibleHeight() <= keyboardHeightLimit,
        () => false,
    );
}

export function useSecondsLeft(deadline: number | null) {
    const subscribe = useCallback(
        (notify: () => void) => {
            if (deadline === null || Date.now() >= deadline) return () => {};
            const timer = window.setInterval(() => {
                notify();
                if (Date.now() >= deadline) window.clearInterval(timer);
            }, 250);
            return () => window.clearInterval(timer);
        },
        [deadline],
    );
    return useSyncExternalStore(
        subscribe,
        () => secondsUntil(deadline),
        () => 0,
    );
}

function secondsUntil(deadline: number | null) {
    return deadline === null ? 0 : Math.max(0, Math.ceil((deadline - Date.now()) / 1000));
}
