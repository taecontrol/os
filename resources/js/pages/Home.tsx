import { Head, router } from '@inertiajs/react';
import { Button } from '@ui-sdk/react/button';

interface Props {
    appName: string;
}

export default function Home({ appName }: Props) {
    return (
        <>
            <Head title={appName} />
            <main className="mx-auto flex min-h-screen max-w-md flex-col justify-center gap-6 px-6 py-12">
                <header className="flex flex-col gap-2">
                    <h1 className="text-2xl font-semibold tracking-tight">{appName}</h1>
                    <p className="text-sm text-neutral-600 dark:text-neutral-400">
                        Single-owner agent platform running on Laravel for Rust.
                    </p>
                </header>
                <div>
                    <Button
                        type="button"
                        onClick={() => router.reload()}
                        className="inline-flex h-10 items-center justify-center rounded-lg bg-neutral-900 px-4 text-sm font-medium text-neutral-50 transition hover:bg-neutral-800 dark:bg-neutral-100 dark:text-neutral-950 dark:hover:bg-neutral-200"
                    >
                        Refresh
                    </Button>
                </div>
            </main>
        </>
    );
}
