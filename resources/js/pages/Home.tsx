import { Head, router } from '@inertiajs/react';
import { Avatar, AvatarFallback } from '@ui-sdk/react/avatar';
import { Button } from '@ui-sdk/react/button';
import { screenChange } from '../components/motion';
import { Breakable, Group, Screen } from '../components/sheet';

interface Props {
    name: string;
    email: string;
}

function initials(name: string) {
    const words = name.split(/\s+/).filter(Boolean);
    const first = words.at(0)?.at(0) ?? '';
    const last = words.length > 1 ? (words.at(-1)?.at(0) ?? '') : '';
    return (first + last).toUpperCase();
}

export default function Home({ name, email }: Props) {
    return (
        <>
            <Head title="OS" />
            <Screen name="home">
                <h1 tabIndex={-1} className="text-[34px] leading-[41px] font-bold tracking-[-0.02em] outline-none">
                    OS
                </h1>
                <section aria-label="Account" className="mt-4">
                    <Group className="!grid-cols-1">
                        <div className="flex items-center gap-3 px-4 py-3">
                            <Avatar className="grid size-11 shrink-0 place-items-center rounded-full bg-neutral-200 text-[15px] font-semibold text-neutral-600 dark:bg-neutral-700 dark:text-neutral-200">
                                <AvatarFallback aria-hidden="true">{initials(name)}</AvatarFallback>
                            </Avatar>
                            <div className="min-w-0 flex-1">
                                <p className="text-[17px] leading-[22px] font-semibold [overflow-wrap:anywhere]">
                                    {name}
                                </p>
                                <p className="mt-0.5 text-[13px] leading-[18px] [overflow-wrap:anywhere] text-neutral-500 dark:text-neutral-400">
                                    <Breakable text={email} />
                                </p>
                            </div>
                        </div>
                    </Group>
                </section>
                <Group className="mt-8 !grid-cols-1">
                    <Button
                        onClick={() => router.post('/logout', {}, { viewTransition: screenChange('leave') })}
                        className="h-11 w-full px-4 text-center text-[16px] font-medium text-danger outline-none hover:bg-neutral-50 focus-visible:shadow-[inset_0_0_0_2px_var(--color-neutral-500)] active:bg-neutral-100 dark:text-danger-dark dark:hover:bg-neutral-800/60 dark:focus-visible:shadow-[inset_0_0_0_2px_var(--color-neutral-400)] dark:active:bg-neutral-800"
                    >
                        Sign out
                    </Button>
                </Group>
            </Screen>
        </>
    );
}
