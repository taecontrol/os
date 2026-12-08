import { Suspense, lazy, useEffect, useState, type ComponentType } from 'react';
import { whenIdleAfterLoad, type Preloader } from './idle';

export function lazyComponent<M, P extends object>(load: Preloader<M>, pick: (module: M) => ComponentType<P>) {
    const Lazy = lazy(() => load().then((value) => ({ default: pick(value) })));
    return function Preloaded(props: P) {
        const [Component] = useState<ComponentType<P>>(() => {
            const module = load.loaded();
            return module === undefined ? Lazy : pick(module);
        });
        return <Component {...props} />;
    };
}

export function deferredSheet<M, P extends { open: boolean }>(
    load: Preloader<M>,
    pick: (module: M) => ComponentType<P>,
) {
    const Loaded = lazyComponent(load, pick);
    return function DeferredSheet(props: P) {
        const [mounted, setMounted] = useState(props.open);
        if (props.open && !mounted) setMounted(true);
        useEffect(() => whenIdleAfterLoad(() => void load().catch(() => undefined)), []);
        if (!mounted) return null;
        return (
            <Suspense fallback={null}>
                <Loaded {...props} />
            </Suspense>
        );
    };
}
