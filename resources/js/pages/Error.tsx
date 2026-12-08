import { Link, usePage } from '@inertiajs/react';
import { Button } from '@ui-sdk/react/button';
import { focusRing } from '../components/ui';

interface Props {
    error: {
        status: number;
        message: string;
    };
}

function wayBack(url: string, status: number) {
    if (status !== 404) return null;
    if (url.startsWith('/inbox/')) return { href: '/inbox', label: 'Go to Inbox' };
    return { href: '/', label: 'Go to OS' };
}

export default function Error({ error }: Props) {
    const back = wayBack(usePage().url, error.status);
    return (
        <>
            <div className="flex min-h-svh flex-col items-center justify-center gap-6 bg-white px-6 text-[#1b1b18]">
                <main className="flex items-center gap-4 text-[#706f6c]">
                    <span className="border-r border-[#1b1b18]/10 pr-4 text-lg font-medium text-[#1b1b18]">
                        {error.status}
                    </span>
                    <p className="text-sm">{error.message}</p>
                </main>
                {back ? (
                    <Button
                        render={<Link href={back.href} />}
                        className={`flex h-11 items-center rounded-lg px-4 text-[16px] font-semibold text-neutral-900 ring-1 ring-black/[0.09] hover:bg-neutral-100 ${focusRing}`}
                    >
                        {back.label}
                    </Button>
                ) : null}
            </div>
        </>
    );
}
