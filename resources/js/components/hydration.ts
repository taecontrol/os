import { useSyncExternalStore } from 'react';

const unchanging = () => () => {};

export function useHydrated() {
    return useSyncExternalStore(
        unchanging,
        () => true,
        () => false,
    );
}
