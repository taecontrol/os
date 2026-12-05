import { Head, router } from '@inertiajs/react';
import { Button } from '@ui-sdk/react/button';
import { Dialog, DialogBackdrop, DialogClose, DialogContent, DialogTitle } from '@ui-sdk/react/dialog';
import { useEffect, useState } from 'react';
import { RefreshFailed, useConnectionSheet, useFreshScreen, type Connection } from '../components/connections';
import {
    EntryDetailContent,
    InboxRow,
    dayHeading,
    type InboxEntryDetail,
    type InboxEntrySummary,
    type InboxPageData,
} from '../components/inbox';
import { useMedia } from '../components/list-motion';
import {
    BackButton,
    LargeTitle,
    SectionLabel,
    card,
    focusRing,
    muted,
    quietButton,
    secondaryButton,
} from '../components/ui';

interface Props {
    account: number;
    entries: InboxPageData;
    connections: Connection[];
    selectedEntry: InboxEntryDetail | null;
    deepLink: boolean;
    checkedAt: string;
}

function ChevronUpIcon() {
    return (
        <svg
            aria-hidden="true"
            viewBox="0 0 16 16"
            className="size-4"
            fill="none"
            stroke="currentColor"
            strokeWidth={2}
            strokeLinecap="round"
            strokeLinejoin="round"
        >
            <path d="m4 10 4-4 4 4" />
        </svg>
    );
}

function ChevronDownSmallIcon() {
    return (
        <svg
            aria-hidden="true"
            viewBox="0 0 16 16"
            className="size-4"
            fill="none"
            stroke="currentColor"
            strokeWidth={2}
            strokeLinecap="round"
            strokeLinejoin="round"
        >
            <path d="m4 6 4 4 4-4" />
        </svg>
    );
}

function CloseIcon() {
    return (
        <svg
            aria-hidden="true"
            viewBox="0 0 16 16"
            className="size-4"
            fill="none"
            stroke="currentColor"
            strokeWidth={2}
            strokeLinecap="round"
            strokeLinejoin="round"
        >
            <path d="m4 4 8 8M12 4l-8 8" />
        </svg>
    );
}

function groupByDay(entries: InboxEntrySummary[], now: Date) {
    const groups: { label: string; items: InboxEntrySummary[] }[] = [];
    for (const entry of entries) {
        const label = dayHeading(entry.startedAt, now);
        const current = groups.at(-1);
        if (current && current.label === label) {
            current.items.push(entry);
        } else {
            groups.push({ label, items: [entry] });
        }
    }
    return groups;
}

export default function Inbox(props: Props) {
    return <InboxScreen key={props.account} {...props} />;
}

function InboxScreen({ entries, connections, selectedEntry, checkedAt }: Props) {
    const { refreshFailed } = useFreshScreen();
    const [older, setOlder] = useState<InboxEntrySummary[]>([]);
    const [nextCursor, setNextCursor] = useState<number | null>(entries.next);
    const [loadingMore, setLoadingMore] = useState(false);
    const wide = useMedia('(min-width: 1024px)');
    const { open: openConnection, sheet: connectionSheet } = useConnectionSheet(
        connections,
        refreshFailed,
        entries.data,
    );

    useEffect(() => {
        setOlder([]);
        setNextCursor(entries.next);
    }, [entries]);

    const seen = new Set(entries.data.map((entry) => entry.id));
    const list = [...entries.data, ...older.filter((entry) => !seen.has(entry.id))];
    const now = new Date(checkedAt);
    const groups = groupByDay(list, now);

    const selectedIndex = selectedEntry ? list.findIndex((item) => item.id === selectedEntry.id) : -1;
    const prevEntry = selectedIndex > 0 ? list[selectedIndex - 1] : undefined;
    const nextEntry = selectedIndex >= 0 && selectedIndex + 1 < list.length ? list[selectedIndex + 1] : undefined;

    function openEntry(id: number) {
        router.visit(`/inbox/${id}`, {
            preserveScroll: true,
            preserveState: true,
        });
    }

    function closeEntry() {
        router.visit('/inbox', {
            preserveScroll: true,
            preserveState: true,
        });
    }

    function loadOlder() {
        if (nextCursor === null || loadingMore) return;
        setLoadingMore(true);
        router.get(
            '/inbox',
            { before: nextCursor },
            {
                preserveScroll: true,
                preserveState: true,
                only: ['entries', 'checkedAt'],
                onSuccess: (page) => {
                    const loaded = (page.props as unknown as Props).entries;
                    setOlder((current) => [...current, ...loaded.data]);
                    setNextCursor(loaded.next);
                },
                onFinish: () => {
                    setLoadingMore(false);
                },
            },
        );
    }

    return (
        <>
            <Head title={selectedEntry ? `Entry ${selectedEntry.id} · Inbox` : 'Inbox'} />
            <main
                data-screen="inbox"
                className="min-h-dvh px-[calc(var(--safe-left)+16px)] pt-[calc(var(--safe-top)+12px)] pb-[calc(var(--safe-bottom)+32px)] [view-transition-name:screen] roomy:pt-[max(5vh,28px)]"
            >
                <div
                    className={`mx-auto w-full ${
                        wide && selectedEntry
                            ? 'grid max-w-[1040px] grid-cols-[minmax(0,440px)_minmax(0,560px)] items-start justify-center gap-8'
                            : 'max-w-[420px] roomy:max-w-[480px]'
                    }`}
                >
                    <div className="min-w-0">
                        <div className="-mr-2 flex items-center justify-between">
                            <BackButton label="OS" href="/" screen="Home" />
                        </div>
                        <LargeTitle>Inbox</LargeTitle>
                        <p className={`mt-1 text-[14px] leading-[19px] ${muted}`}>
                            What your agents tried to do in OS, newest first.
                        </p>
                        {refreshFailed ? (
                            <div className="mt-4">
                                <RefreshFailed />
                            </div>
                        ) : null}
                        {list.length === 0 ? (
                            <div className={`mt-6 px-4 py-6 text-center ${card}`}>
                                <p className="text-[16px] font-semibold">No agent activity yet</p>
                                <p className={`mt-1 text-[14px] leading-[19px] text-pretty ${muted}`}>
                                    When an agent tries to reach OS or send a notification, each attempt appears here.
                                </p>
                            </div>
                        ) : (
                            <>
                                {groups.map((group) => (
                                    <div key={group.label}>
                                        <SectionLabel>{group.label}</SectionLabel>
                                        <div className={`overflow-hidden ${card}`}>
                                            {group.items.map((entry) => (
                                                <InboxRow
                                                    key={entry.id}
                                                    entry={entry}
                                                    selected={selectedEntry?.id === entry.id}
                                                    now={now}
                                                    onSelect={() => openEntry(entry.id)}
                                                />
                                            ))}
                                        </div>
                                    </div>
                                ))}
                                {nextCursor !== null ? (
                                    <div className="mt-4">
                                        <Button onClick={loadOlder} disabled={loadingMore} className={secondaryButton}>
                                            {loadingMore ? 'Loading older…' : 'Load older'}
                                        </Button>
                                    </div>
                                ) : null}
                            </>
                        )}
                    </div>

                    {wide && selectedEntry ? (
                        <aside
                            aria-label="Inbox entry details"
                            className="sticky top-7 max-h-[calc(100dvh-56px)] overflow-y-auto rounded-[16px] bg-neutral-50 ring-1 ring-black/[0.07] dark:bg-neutral-900 dark:ring-white/[0.07]"
                        >
                            <div className="flex items-center gap-1 px-4 pt-3 pb-1">
                                {selectedIndex >= 0 ? (
                                    <>
                                        <Button
                                            onClick={() => prevEntry && openEntry(prevEntry.id)}
                                            disabled={!prevEntry}
                                            aria-label="Newer entry"
                                            className={`grid size-9 place-items-center rounded-lg text-neutral-700 hover:bg-neutral-200/70 disabled:opacity-35 dark:text-neutral-200 dark:hover:bg-neutral-800 ${focusRing}`}
                                        >
                                            <ChevronUpIcon />
                                        </Button>
                                        <Button
                                            onClick={() => nextEntry && openEntry(nextEntry.id)}
                                            disabled={!nextEntry}
                                            aria-label="Older entry"
                                            className={`grid size-9 place-items-center rounded-lg text-neutral-700 hover:bg-neutral-200/70 disabled:opacity-35 dark:text-neutral-200 dark:hover:bg-neutral-800 ${focusRing}`}
                                        >
                                            <ChevronDownSmallIcon />
                                        </Button>
                                    </>
                                ) : null}
                                <span className="flex-1" />
                                <Button
                                    onClick={closeEntry}
                                    aria-label="Close entry"
                                    className={`grid size-9 place-items-center rounded-full bg-neutral-200/70 text-neutral-700 hover:bg-neutral-200 dark:bg-neutral-800 dark:text-neutral-200 dark:hover:bg-neutral-700 ${focusRing}`}
                                >
                                    <CloseIcon />
                                </Button>
                            </div>
                            <div className="px-6 pt-1 pb-6">
                                <EntryDetailContent
                                    entry={selectedEntry}
                                    now={now}
                                    onOpenConnection={(id) => openConnection(id)}
                                />
                            </div>
                        </aside>
                    ) : null}
                </div>

                {!wide ? (
                    <Dialog
                        open={selectedEntry !== null}
                        presentation="sheet"
                        onOpenChange={(open) => {
                            if (!open) closeEntry();
                        }}
                    >
                        <DialogBackdrop className="fixed inset-0 bg-black/30" />
                        <DialogContent
                            initialFocus="content"
                            className="flex max-h-[calc(100dvh-24px)] w-full flex-col rounded-t-[16px] bg-neutral-50 pt-2 outline-none dark:bg-neutral-900"
                        >
                            <div
                                aria-hidden="true"
                                className="mx-auto mb-2 h-1 w-9 shrink-0 rounded-full bg-neutral-300 dark:bg-neutral-700"
                            />
                            <DialogTitle className="sr-only">
                                {selectedEntry ? `Entry ${selectedEntry.id}` : 'Inbox entry'}
                            </DialogTitle>
                            <div className="min-h-0 flex-1 overflow-y-auto px-4 pb-3">
                                {selectedEntry ? (
                                    <EntryDetailContent
                                        entry={selectedEntry}
                                        now={now}
                                        refreshFailed={refreshFailed}
                                        onOpenConnection={(id) => openConnection(id)}
                                    />
                                ) : null}
                            </div>
                            <div className="flex items-center gap-1 border-t border-neutral-200 bg-neutral-50 px-3 pt-2 pb-[calc(var(--safe-bottom)+10px)] dark:border-neutral-800 dark:bg-neutral-900">
                                {selectedIndex >= 0 ? (
                                    <>
                                        <Button
                                            onClick={() => prevEntry && openEntry(prevEntry.id)}
                                            disabled={!prevEntry}
                                            aria-label="Newer entry"
                                            className={`grid size-11 place-items-center rounded-lg text-neutral-700 hover:bg-neutral-200/70 disabled:opacity-35 dark:text-neutral-200 dark:hover:bg-neutral-800 ${focusRing}`}
                                        >
                                            <ChevronUpIcon />
                                        </Button>
                                        <Button
                                            onClick={() => nextEntry && openEntry(nextEntry.id)}
                                            disabled={!nextEntry}
                                            aria-label="Older entry"
                                            className={`grid size-11 place-items-center rounded-lg text-neutral-700 hover:bg-neutral-200/70 disabled:opacity-35 dark:text-neutral-200 dark:hover:bg-neutral-800 ${focusRing}`}
                                        >
                                            <ChevronDownSmallIcon />
                                        </Button>
                                    </>
                                ) : null}
                                <span className="flex-1" />
                                <DialogClose className={`${quietButton} !w-auto px-4`}>Done</DialogClose>
                            </div>
                        </DialogContent>
                    </Dialog>
                ) : null}

                {connectionSheet}
            </main>
        </>
    );
}
