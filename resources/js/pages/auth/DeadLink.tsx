import { Head, router } from '@inertiajs/react';
import { useEffect, useRef } from 'react';
import { Screen, SecondaryLink, Title } from '../../components/sheet';

export default function DeadLink() {
    const loginModuleLoaded = useRef<Promise<boolean>>(null);

    useEffect(() => {
        loginModuleLoaded.current = router.resolveComponent('auth/Login').then(
            () => true,
            () => false,
        );
    }, []);

    return (
        <>
            <Head title="This link no longer works" />
            <Screen name="dead-link" sheet>
                <Title>This link no longer works</Title>
                <p className="mx-auto mt-2 max-w-[36ch] text-center text-balance text-neutral-600 dark:text-neutral-400">
                    If you already chose a password, sign in. If not, ask the person who runs this OS for a new link.
                </p>
                <div className="mt-6">
                    <SecondaryLink
                        href="/login"
                        onBefore={(visit) => {
                            void loginModuleLoaded.current?.then((loaded) => {
                                if (loaded) {
                                    router.visit(visit.url, { viewTransition: visit.viewTransition });
                                } else {
                                    window.location.assign(visit.url);
                                }
                            });
                            return false;
                        }}
                    >
                        Go to sign in
                    </SecondaryLink>
                </div>
            </Screen>
        </>
    );
}
