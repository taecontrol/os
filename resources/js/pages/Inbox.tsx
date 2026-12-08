import { Head, router } from '@inertiajs/react';
import { Button } from '@ui-sdk/react/button';
import { Suspense, useEffect, useMemo, useState } from 'react';
import { useNow, type Now } from '../components/clock';
import { useConnectionSheet, type Connection } from '../components/connections';
import { deferredSheet, lazyComponent } from '../components/deferred-sheet';
import { RefreshFailed, useFreshScreen } from '../components/freshness';
import { whenIdleAfterSettling } from '../components/idle';
import {
    InboxRow,
    dayHeading,
    loadEntryDetail,
    preloadEntryDetail,
    type InboxEntryDetail,
    type InboxEntrySummary,
    type InboxPageData,
} from '../components/inbox';
import { useMedia } from '../components/list-motion';
import { prefetchCache } from '../components/prefetch';
import {
    BackButton,
    LargeTitle,
    Notice,
    SectionLabel,
    card,
    focusRing,
    muted,
    secondaryButton,
} from '../components/ui';
import { sessionRefused } from '../components/csrf';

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

function groupByDay(entries: InboxEntrySummary[], now: Now) {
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

const EntryDetailContent = lazyComponent(loadEntryDetail, (module) => module.EntryDetailContent);

const EntrySheet = deferredSheet(loadEntryDetail, (module) => module.EntrySheet);

export default function Inbox(props: Props) {
    return <InboxScreen key={props.account} {...props} />;
}

const pageStep = 40;
const maxWindow = 1000;
const entryProps = ['selectedEntry', 'deepLink', 'checkedAt'];
const sheetSettleMs = 350;

function currentQuery() {
    return typeof window === 'undefined' ? '' : window.location.search;
}

function entryHref(id: number) {
    return `/inbox/${id}${currentQuery()}`;
}

function prefetchEntry(id: number) {
    preloadEntryDetail();
    router.prefetch(entryHref(id), { method: 'get', only: entryProps }, prefetchCache);
}

function previewOf(summary: InboxEntrySummary): InboxEntryDetail {
    return {
        ...summary,
        notification: summary.notification ? { message: summary.notification.message, details: null } : null,
    };
}

interface Opening {
    entry: InboxEntryDetail;
    loadingDetails: boolean;
}

const sidePanel =
    'sticky top-7 rounded-[16px] bg-neutral-50 ring-1 ring-black/[0.07] dark:bg-neutral-900 dark:ring-white/[0.07]';

function EntryStepper({
    newer,
    older,
    size,
    onOpen,
}: {
    newer: InboxEntrySummary | undefined;
    older: InboxEntrySummary | undefined;
    size: string;
    onOpen: (id: number) => void;
}) {
    return (
        <>
            <Button
                onClick={() => newer && onOpen(newer.id)}
                disabled={!newer}
                aria-label="Newer entry"
                className={`grid ${size} place-items-center rounded-lg text-neutral-700 hover:bg-neutral-200/70 disabled:opacity-35 dark:text-neutral-200 dark:hover:bg-neutral-800 ${focusRing}`}
            >
                <ChevronUpIcon />
            </Button>
            <Button
                onClick={() => older && onOpen(older.id)}
                disabled={!older}
                aria-label="Older entry"
                className={`grid ${size} place-items-center rounded-lg text-neutral-700 hover:bg-neutral-200/70 disabled:opacity-35 dark:text-neutral-200 dark:hover:bg-neutral-800 ${focusRing}`}
            >
                <ChevronDownSmallIcon />
            </Button>
        </>
    );
}

function InboxScreen({ entries, connections, selectedEntry, checkedAt }: Props) {
    const { refreshFailed } = useFreshScreen();
    const [loadingMore, setLoadingMore] = useState(false);
    const [loadMoreFailed, setLoadMoreFailed] = useState(false);
    const wide = useMedia('(min-width: 1024px)');
    const { open: openConnection, sheet: connectionSheet } = useConnectionSheet(connections, refreshFailed);

    const [opening, setOpening] = useState<Opening | null>(null);
    if (opening && selectedEntry?.id === opening.entry.id) setOpening(null);
    const shownEntry = opening?.entry ?? selectedEntry;

    useEffect(() => preloadEntryDetail(), []);

    const list = entries.data;
    const now = useNow(checkedAt);
    const groups = useMemo(() => groupByDay(list, now), [list, now]);

    const selectedIndex = shownEntry ? list.findIndex((item) => item.id === shownEntry.id) : -1;
    const prevEntry = selectedIndex > 0 ? list[selectedIndex - 1] : undefined;
    const nextEntry = selectedIndex >= 0 && selectedIndex + 1 < list.length ? list[selectedIndex + 1] : undefined;

    const prevId = prevEntry?.id;
    const nextId = nextEntry?.id;
    useEffect(() => {
        if (prevId === undefined && nextId === undefined) return;
        return whenIdleAfterSettling(() => {
            if (prevId !== undefined) prefetchEntry(prevId);
            if (nextId !== undefined) prefetchEntry(nextId);
        }, sheetSettleMs);
    }, [prevId, nextId]);

    function openEntry(id: number) {
        preloadEntryDetail();
        const summary = list.find((item) => item.id === id);
        setOpening(
            summary && selectedEntry?.id !== id
                ? { entry: previewOf(summary), loadingDetails: Boolean(summary.notification?.hasDetails) }
                : null,
        );
        router.visit(entryHref(id), {
            only: entryProps,
            preserveScroll: true,
            preserveState: true,
            onFinish: () => {
                setOpening((current) => (current?.entry.id === id ? null : current));
            },
        });
    }

    function closeEntry() {
        if (opening) router.cancelAll({ async: false, prefetch: false });
        setOpening(null);
        router.replace({
            url: `/inbox${currentQuery()}`,
            props: (current) => ({ ...current, selectedEntry: null, deepLink: false }),
            preserveState: true,
            preserveScroll: true,
        });
    }

    function loadOlder() {
        if (entries.next === null || loadingMore) return;
        setLoadingMore(true);
        setLoadMoreFailed(false);
        const search = new URLSearchParams(currentQuery());
        const before = search.get('before');
        const shiftingWindow = list.length >= maxWindow;
        const query: Record<string, number> = shiftingWindow
            ? { before: entries.next }
            : before !== null
              ? { before: Number(before), limit: Math.min(list.length + pageStep, maxWindow) }
              : { limit: Math.min(list.length + pageStep, maxWindow) };

        router.get(window.location.pathname, query, {
            preserveScroll: !shiftingWindow,
            preserveState: true,
            replace: !shiftingWindow,
            only: ['entries', 'checkedAt'],
            onSuccess: () => {
                setLoadMoreFailed(false);
            },
            onHttpException: (response: { status: number; headers: Record<string, string> }) => {
                if (sessionRefused(response)) return true;
                setLoadMoreFailed(true);
                return false;
            },
            onNetworkError: () => {
                setLoadMoreFailed(true);
                return false;
            },
            onFinish: () => {
                setLoadingMore(false);
            },
        });
    }

    return (
        <>
            <Head title={shownEntry ? `Entry ${shownEntry.id} · Inbox` : 'Inbox'} />
            <main
                data-screen="inbox"
                className="px-[calc(var(--safe-left)+16px)] pt-[calc(var(--safe-top)+12px)] pb-[calc(var(--safe-bottom)+32px)] [view-transition-name:screen] roomy:pt-[max(5vh,28px)]"
            >
                <div
                    className={`mx-auto w-full max-w-[420px] ${
                        list.length > 0
                            ? 'roomy:max-lg:max-w-[480px] lg:grid lg:max-w-[1040px] lg:grid-cols-[minmax(0,440px)_minmax(0,560px)] lg:items-start lg:justify-center lg:gap-8'
                            : 'roomy:max-w-[480px]'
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
                                                    selected={shownEntry?.id === entry.id}
                                                    now={now}
                                                    onSelect={() => openEntry(entry.id)}
                                                    onIntent={() => prefetchEntry(entry.id)}
                                                />
                                            ))}
                                        </div>
                                    </div>
                                ))}
                                {entries.next !== null ? (
                                    <div className="mt-4 space-y-2">
                                        {loadMoreFailed ? (
                                            <Notice announce>Couldn’t load older entries. Try again.</Notice>
                                        ) : null}
                                        <Button onClick={loadOlder} disabled={loadingMore} className={secondaryButton}>
                                            {loadingMore
                                                ? 'Loading older…'
                                                : list.length >= maxWindow
                                                  ? 'Older page'
                                                  : 'Load older'}
                                        </Button>
                                    </div>
                                ) : null}
                            </>
                        )}
                    </div>

                    {wide && shownEntry ? (
                        <aside
                            aria-label="Inbox entry details"
                            className={`${sidePanel} max-h-[calc(100dvh-56px)] overflow-y-auto overscroll-contain`}
                        >
                            <div className="flex items-center gap-1 px-4 pt-3 pb-1">
                                {selectedIndex >= 0 ? (
                                    <EntryStepper
                                        newer={prevEntry}
                                        older={nextEntry}
                                        size="size-9"
                                        onOpen={openEntry}
                                    />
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
                                <Suspense fallback={null}>
                                    <EntryDetailContent
                                        entry={shownEntry}
                                        loadingDetails={opening?.loadingDetails ?? false}
                                        now={now}
                                        onOpenConnection={(id) => openConnection(id)}
                                    />
                                </Suspense>
                            </div>
                        </aside>
                    ) : list.length > 0 ? (
                        <div className={`${sidePanel} hidden px-6 py-12 text-center lg:block`}>
                            <p className="text-[16px] font-semibold">Select an entry</p>
                            <p className={`mx-auto mt-1 max-w-[320px] text-[14px] leading-[19px] text-pretty ${muted}`}>
                                Choose an activity from the list to inspect its details, permissions, and claims.
                            </p>
                        </div>
                    ) : null}
                </div>

                {!wide ? (
                    <EntrySheet
                        open={shownEntry !== null}
                        entry={shownEntry}
                        loadingDetails={opening?.loadingDetails ?? false}
                        now={now}
                        refreshFailed={refreshFailed}
                        stepper={
                            selectedIndex >= 0 ? (
                                <EntryStepper newer={prevEntry} older={nextEntry} size="size-11" onOpen={openEntry} />
                            ) : null
                        }
                        onOpenConnection={(id) => openConnection(id)}
                        onClose={closeEntry}
                    />
                ) : null}

                {connectionSheet}
            </main>
        </>
    );
}
