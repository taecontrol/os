import { router, usePage } from '@inertiajs/react';
import {
    AlertDialog,
    AlertDialogBackdrop,
    AlertDialogClose,
    AlertDialogContent,
    AlertDialogDescription,
    AlertDialogTitle,
} from '@ui-sdk/react/alert-dialog';
import { Button } from '@ui-sdk/react/button';
import {
    Dialog,
    DialogBackdrop,
    DialogClose,
    DialogContent,
    DialogDescription,
    DialogTitle,
} from '@ui-sdk/react/dialog';
import { useEffect, useRef, useState, type ReactNode } from 'react';
import { sameName, type ClientKey } from './clients';
import {
    BellIcon,
    EntryHeadline,
    NotificationPermissionControl,
    StatusLine,
    shortTime,
    type InboxEntrySummary,
} from './inbox';
import { moveName, useMedia, useSettled } from './list-motion';
import { prefetchSpaceAccess, useConnectionSpaces } from './spaces';
import {
    ChevronRightIcon,
    ClientTile,
    CopyButton,
    Fade,
    Notice,
    PlusIcon,
    ScreenLink,
    StatusPill,
    card,
    caution,
    focusRing,
    groupRowButton,
    insetDivider,
    muted,
    quietButton,
    type Status,
} from './ui';

export interface Connection {
    id: number;
    name: string;
    client: string;
    clientKey: ClientKey;
    connectedAt: string;
    endsAt: string;
    revokedAt: string | null;
    liveness: Status;
    notificationsAllowed: boolean;
}

export interface ClientListing {
    key: ClientKey;
    name: string;
    allowed: boolean;
}

const dayLength = 86_400_000;
const longestTimer = 2_147_483_647;
const settleDelay = 1000;
const retryDelay = 5000;
const soonDays = 3;

const monthDay = new Intl.DateTimeFormat('en-US', { month: 'short', day: 'numeric' });
const monthDayYear = new Intl.DateTimeFormat('en-US', { month: 'short', day: 'numeric', year: 'numeric' });

function startOfDay(date: Date) {
    return new Date(date.getFullYear(), date.getMonth(), date.getDate()).getTime();
}

export function daysBetween(from: Date, to: Date) {
    return Math.round((startOfDay(to) - startOfDay(from)) / dayLength);
}

function shortDate(date: Date, now: Date) {
    return date.getFullYear() === now.getFullYear() ? monthDay.format(date) : monthDayYear.format(date);
}

function timeLeft(date: Date, now: Date) {
    const days = daysBetween(now, date);
    if (days <= 0) return 'today';
    if (days === 1) return 'tomorrow';
    return `in ${days} days`;
}

function timeSince(date: Date, now: Date) {
    const days = daysBetween(date, now);
    if (days <= 0) return 'today';
    if (days === 1) return 'yesterday';
    return `${days} days ago`;
}

export function isEnded(connection: Connection) {
    return connection.liveness === 'revoked' || connection.liveness === 'ended';
}

export function endedAt(connection: Connection) {
    return new Date(connection.revokedAt ?? connection.endsAt);
}

function endsSoon(connection: Connection, now: Date) {
    return connection.liveness === 'active' && daysBetween(now, new Date(connection.endsAt)) <= soonDays;
}

function statusLine(connection: Connection, now: Date) {
    if (connection.liveness === 'active') return `Ends ${timeLeft(new Date(connection.endsAt), now)}`;
    if (connection.liveness === 'blocked') return 'Blocked, app not allowed';
    const when = endedAt(connection);
    const day = daysBetween(when, now) === 0 ? 'today' : shortDate(when, now);
    return `${connection.liveness === 'revoked' ? 'Revoked' : 'Expired'} ${day}`;
}

function byNewest(a: Connection, b: Connection) {
    return Date.parse(b.connectedAt) - Date.parse(a.connectedAt) || b.id - a.id;
}

function endedNewest(a: Connection, b: Connection) {
    return endedAt(b).getTime() - endedAt(a).getTime() || b.id - a.id;
}

function arrangementOf(list: Connection[]) {
    return list.map((connection) => `${connection.id}:${connection.liveness}`).join(',');
}

function sameArrangement(a: Connection[], b: Connection[]) {
    return arrangementOf(a) === arrangementOf(b);
}

function sharedNames(list: Connection[]) {
    const open = list.filter((connection) => !isEnded(connection));
    return new Set(
        open
            .filter((one) => open.some((other) => other.id !== one.id && sameName(other.name, one.name)))
            .map((one) => one.id),
    );
}

export function countsOf(list: Connection[]) {
    const active = list.filter((connection) => connection.liveness === 'active').length;
    const blocked = list.filter((connection) => connection.liveness === 'blocked').length;
    return { active, blocked, ended: list.length - active - blocked };
}

let rereadRestored: (() => void) | undefined;

const navigationStartedAt = 0;
let pageVisitStartedAt = navigationStartedAt;
const rereadStartedAt = new WeakMap<object, number>();

router.on('start', (event) => {
    if (!event.detail.visit.async) pageVisitStartedAt = performance.now();
});

router.on('navigate', (event) => {
    if (event.detail.type === 'history' || event.detail.cached) rereadRestored?.();
});

function rereadWhenRestored(read: () => void) {
    rereadRestored = read;
    return () => {
        if (rereadRestored === read) rereadRestored = undefined;
    };
}

function readStartOf(props: object) {
    return rereadStartedAt.get(props) ?? pageVisitStartedAt;
}

function reread(onFailure: () => void) {
    const startedAt = performance.now();
    router.flushAll();
    router.reload({
        onBeforeUpdate: (page) => {
            rereadStartedAt.set(page.props, startedAt);
        },
        onNetworkError: () => {
            onFailure();
            return false;
        },
        onHttpException: () => {
            onFailure();
            return false;
        },
    });
}

function untilNextEnd(connections: Connection[], checkedAt: string) {
    const checked = Date.parse(checkedAt);
    return connections
        .filter((connection) => !isEnded(connection))
        .map((connection) => Date.parse(connection.endsAt) - checked)
        .sort((a, b) => a - b)
        .at(0);
}

type RowsProps = {
    connections: Connection[];
    checkedAt: string;
};

export function useFreshConnections() {
    const { props } = usePage<RowsProps>();
    return useFreshScreen(untilNextEnd(props.connections, props.checkedAt));
}

export function useFreshScreen(untilNextChange?: number) {
    const { props } = usePage();
    const [failedRefreshOf, setFailedRefreshOf] = useState<object | null>(null);
    useEffect(() => {
        let shown = true;
        let timer: number | undefined;
        const after = (delay: number) => {
            window.clearTimeout(timer);
            timer = window.setTimeout(check, Math.min(delay, longestTimer));
        };
        const check = () => {
            window.clearTimeout(timer);
            reread(() => {
                if (!shown) return;
                setFailedRefreshOf(props);
                if (document.visibilityState === 'visible') after(retryDelay);
            });
        };
        const returned = () => {
            if (document.visibilityState === 'visible') check();
        };
        const restored = (event: PageTransitionEvent) => {
            if (event.persisted) check();
        };
        if (untilNextChange !== undefined)
            after(readStartOf(props) + untilNextChange + settleDelay - performance.now());
        const forget = rereadWhenRestored(check);
        document.addEventListener('visibilitychange', returned);
        window.addEventListener('pageshow', restored);
        return () => {
            shown = false;
            window.clearTimeout(timer);
            forget();
            document.removeEventListener('visibilitychange', returned);
            window.removeEventListener('pageshow', restored);
        };
    }, [props, untilNextChange]);
    return { refreshFailed: failedRefreshOf === props };
}

export function RefreshFailed({ announce = true }: { announce?: boolean }) {
    return (
        <div className="animate-note-in">
            <Notice announce={announce}>
                Couldn’t check for changes, so what you see may be out of date. OS keeps trying.
            </Notice>
        </div>
    );
}

export function useRows(list: Connection[], hold: boolean) {
    const arranged = useSettled(list, hold, sameArrangement);
    const current = new Map(list.map((connection) => [connection.id, connection]));
    const fresh = (connections: Connection[]) =>
        connections.map((connection) => current.get(connection.id) ?? connection);
    const open = arranged.filter((connection) => !isEnded(connection)).sort(byNewest);
    return {
        active: fresh(open.filter((connection) => connection.liveness === 'active')),
        blocked: fresh(open.filter((connection) => connection.liveness === 'blocked')),
        ended: fresh(arranged.filter(isEnded).sort(endedNewest)),
        twins: sharedNames(list),
    };
}

export function ListCard({
    move,
    className = '',
    children,
}: {
    move: string;
    className?: string;
    children: ReactNode;
}) {
    return (
        <div data-move="" style={moveName(move)} className={`overflow-hidden ${card} ${className}`}>
            {children}
        </div>
    );
}

export function ConnectionRow({
    connection,
    twin,
    onOpen,
}: {
    connection: Connection;
    twin: boolean;
    onOpen: () => void;
}) {
    const now = new Date();
    const ended = isEnded(connection);
    const context = [
        sameName(connection.name, connection.client) ? null : connection.client,
        twin && !ended ? `Connected ${shortDate(new Date(connection.connectedAt), now)}` : null,
    ].filter(Boolean);
    return (
        <Button
            onClick={onOpen}
            onPointerDown={() => prefetchSpaceAccess(connection.id)}
            onFocus={() => prefetchSpaceAccess(connection.id)}
            data-connection={connection.id}
            data-move=""
            style={moveName(`row-${connection.id}`)}
            className={`${groupRowButton} ${insetDivider} flex items-center gap-3 px-4 py-2.5 not-first:before:left-[64px] tight:gap-2.5 tight:px-3 tight:not-first:before:left-3`}
        >
            <ClientTile client={connection.clientKey} quiet={connection.liveness !== 'active'} />
            <span className="min-w-0 flex-1">
                <span
                    className={`block text-[16px] leading-[21px] font-medium [overflow-wrap:anywhere] transition-colors duration-200 ${ended ? 'text-neutral-500 dark:text-neutral-500' : ''}`}
                >
                    {connection.name}
                </span>
                <span className={`block text-[13px] leading-[18px] ${muted}`}>
                    {context.map((part) => `${part} · `).join('')}
                    <Fade
                        on={connection.liveness}
                        className={
                            connection.liveness === 'blocked' || endsSoon(connection, now)
                                ? `font-medium ${caution}`
                                : ''
                        }
                    >
                        {statusLine(connection, now)}
                    </Fade>
                </span>
            </span>
            {!ended ? (
                <span
                    className={
                        connection.notificationsAllowed
                            ? 'text-[oklch(0.42_0.11_150)] dark:text-[oklch(0.85_0.12_150)]'
                            : 'text-neutral-400 dark:text-neutral-500'
                    }
                    title={connection.notificationsAllowed ? 'Notifications allowed' : 'Notifications off'}
                >
                    <BellIcon allowed={connection.notificationsAllowed} />
                    <span className="sr-only">
                        {connection.notificationsAllowed ? 'Notifications allowed' : 'Notifications off'}
                    </span>
                </span>
            ) : null}
            <ChevronRightIcon className="tight:hidden" />
        </Button>
    );
}

function DetailRow({ label, value, note }: { label: string; value: string; note: string }) {
    return (
        <div
            className={`${insetDivider} flex items-baseline justify-between gap-x-4 px-4 py-[11px] not-first:before:left-4 tight:flex-col`}
        >
            <dt className="text-[16px] leading-[22px]">{label}</dt>
            <dd className={`text-right text-[16px] leading-[22px] tight:text-left ${muted}`}>
                {value}
                <span className="block text-[13px] leading-[18px]">{note}</span>
            </dd>
        </div>
    );
}

function RevokeAlert({
    connection,
    open,
    onOpenChange,
    onRevoke,
    onClosed,
}: {
    connection: Connection;
    open: boolean;
    onOpenChange: (open: boolean) => void;
    onRevoke: () => void;
    onClosed: () => void;
}) {
    return (
        <AlertDialog open={open} onOpenChange={onOpenChange} onOpenChangeComplete={(next) => !next && onClosed()}>
            <AlertDialogBackdrop className="fixed inset-0 bg-black/40" />
            <AlertDialogContent className="fixed top-1/2 left-1/2 w-[min(300px,calc(100vw-32px))] -translate-x-1/2 -translate-y-1/2 overflow-hidden rounded-[14px] bg-white text-center shadow-[0_20px_50px_-12px_oklch(0_0_0/0.35)] dark:bg-neutral-900 dark:ring-1 dark:ring-white/[0.08]">
                <div className="px-5 pt-5 pb-4">
                    <AlertDialogTitle className="text-[17px] leading-[22px] font-semibold text-balance [overflow-wrap:anywhere]">
                        Revoke “{connection.name}”?
                    </AlertDialogTitle>
                    <AlertDialogDescription className={`mt-1.5 text-[14px] leading-[19px] text-pretty ${muted}`}>
                        {connection.client}’s next request to OS will fail. To use it again, connect again from{' '}
                        {connection.client}.
                    </AlertDialogDescription>
                </div>
                <div className="grid grid-cols-2 border-t border-neutral-200 dark:border-neutral-800">
                    <AlertDialogClose className="h-12 text-[17px] text-neutral-900 outline-none hover:bg-neutral-50 focus-visible:bg-neutral-100 dark:text-neutral-100 dark:hover:bg-neutral-800 dark:focus-visible:bg-neutral-800">
                        Cancel
                    </AlertDialogClose>
                    <AlertDialogClose
                        value="confirm"
                        onClick={onRevoke}
                        className="h-12 border-l border-neutral-200 text-[17px] font-semibold text-danger outline-none hover:bg-neutral-50 focus-visible:bg-neutral-100 dark:border-neutral-800 dark:text-danger-dark dark:hover:bg-neutral-800 dark:focus-visible:bg-neutral-800"
                    >
                        Revoke
                    </AlertDialogClose>
                </div>
            </AlertDialogContent>
        </AlertDialog>
    );
}

function Detail({
    connection,
    recentEntries,
    refreshFailed,
    onRevoke,
    onClose,
}: {
    connection: Connection;
    recentEntries: InboxEntrySummary[];
    refreshFailed: boolean;
    onRevoke: () => void;
    onClose: () => void;
}) {
    const [asking, setAsking] = useState(false);
    const done = useRef<HTMLButtonElement>(null);
    const now = new Date();
    const ended = isEnded(connection);
    const connected = new Date(connection.connectedAt);
    const ends = new Date(connection.endsAt);
    const latest = recentEntries.filter((entry) => entry.connection.id === connection.id).slice(0, 2);
    const spaces = useConnectionSpaces(connection);
    if (spaces.step) return spaces.step;
    return (
        <div className="mx-auto max-w-[420px]">
            <div className="mt-4 flex items-start gap-3">
                <ClientTile client={connection.clientKey} size={44} quiet={connection.liveness !== 'active'} />
                <div className="min-w-0 flex-1">
                    <DialogTitle className="text-[20px] leading-[25px] font-semibold [overflow-wrap:anywhere]">
                        {connection.name}
                    </DialogTitle>
                    <DialogDescription
                        className={`mt-1 flex flex-wrap items-center gap-x-2 gap-y-1 text-[14px] leading-[19px] ${muted}`}
                    >
                        {connection.client}
                        <StatusPill status={connection.liveness} />
                    </DialogDescription>
                </div>
            </div>
            {refreshFailed ? (
                <div className="mt-4">
                    <RefreshFailed />
                </div>
            ) : null}
            {connection.liveness === 'blocked' ? (
                <div className="mt-4">
                    <Notice tone="quiet">
                        The person who runs this OS doesn’t allow {connection.client} right now, so OS refuses this
                        connection. It works again if they allow {connection.client} before it ends.
                    </Notice>
                </div>
            ) : null}
            <p className={`mt-5 mb-1.5 px-1 text-[12px] font-medium tracking-[0.02em] uppercase ${muted}`}>
                Permissions
            </p>
            <div className={`overflow-hidden ${card} dark:bg-neutral-950/60`}>
                <NotificationPermissionControl
                    key={connection.id}
                    connectionId={connection.id}
                    connectionName={connection.name}
                    clientName={connection.client}
                    liveness={connection.liveness}
                    allowed={connection.notificationsAllowed}
                />
            </div>
            {spaces.section}
            {latest.length > 0 ? (
                <>
                    <p className={`mt-5 mb-1.5 px-1 text-[12px] font-medium tracking-[0.02em] uppercase ${muted}`}>
                        Latest in Inbox
                    </p>
                    <div className={`overflow-hidden ${card} dark:bg-neutral-950/60`}>
                        {latest.map((entry) => (
                            <Button
                                key={entry.id}
                                render={
                                    <ScreenLink
                                        href={`/inbox/${entry.id}`}
                                        screen="Inbox"
                                        change="enter"
                                        onClick={onClose}
                                    />
                                }
                                className={`${groupRowButton} ${insetDivider} flex items-center gap-3 px-4 py-2.5 not-first:before:left-4`}
                            >
                                <span className="min-w-0 flex-1">
                                    <span className="flex items-baseline justify-between gap-2">
                                        <span className="truncate text-[15px] leading-[20px] font-medium">
                                            <EntryHeadline entry={entry} />
                                        </span>
                                        <time
                                            dateTime={entry.startedAt}
                                            className={`shrink-0 text-[12px] tabular-nums ${muted}`}
                                        >
                                            {shortTime(entry.startedAt, now)}
                                        </time>
                                    </span>
                                    <StatusLine
                                        status={entry.status}
                                        reason={entry.reason}
                                        capability={entry.capability}
                                    />
                                </span>
                                <ChevronRightIcon />
                            </Button>
                        ))}
                    </div>
                </>
            ) : null}
            <p className={`mt-5 mb-1.5 px-1 text-[12px] font-medium tracking-[0.02em] uppercase ${muted}`}>
                Connection
            </p>
            <dl className={`overflow-hidden ${card} dark:bg-neutral-950/60`}>
                <DetailRow label="Connected" value={monthDayYear.format(connected)} note={timeSince(connected, now)} />
                <Fade on={connection.liveness} tag="div" className={`${insetDivider} before:left-4`}>
                    {connection.liveness === 'revoked' && connection.revokedAt ? (
                        <DetailRow
                            label="Revoked"
                            value={monthDayYear.format(new Date(connection.revokedAt))}
                            note={timeSince(new Date(connection.revokedAt), now)}
                        />
                    ) : connection.liveness === 'ended' ? (
                        <DetailRow label="Expired" value={monthDayYear.format(ends)} note={timeSince(ends, now)} />
                    ) : (
                        <DetailRow label="Ends" value={monthDayYear.format(ends)} note={timeLeft(ends, now)} />
                    )}
                </Fade>
            </dl>
            <Fade on={ended ? 'ended' : 'open'} tag="div" className="mt-4 grid min-h-11 items-center">
                {ended ? (
                    <p className={`px-1 text-[13px] leading-[18px] text-pretty ${muted}`}>
                        This connection can’t be used again. To reconnect, start from {connection.client}.
                    </p>
                ) : (
                    <Button
                        onClick={() => setAsking(true)}
                        className={`h-11 w-full rounded-[10px] bg-white text-[16px] font-medium text-danger ring-1 ring-black/[0.07] transition-colors duration-150 hover:bg-neutral-50 active:bg-neutral-100 dark:bg-neutral-950/60 dark:text-danger-dark dark:ring-white/[0.07] dark:hover:bg-neutral-950 ${focusRing}`}
                    >
                        Revoke connection
                    </Button>
                )}
            </Fade>
            <DialogClose ref={done} className={`${quietButton} mt-2`}>
                Done
            </DialogClose>
            <RevokeAlert
                connection={connection}
                open={asking && !ended}
                onOpenChange={setAsking}
                onRevoke={onRevoke}
                onClosed={() => {
                    if (!done.current?.ownerDocument.activeElement?.closest('[data-slot=dialog-content]'))
                        done.current?.focus();
                    done.current?.scrollIntoView({ block: 'nearest' });
                }}
            />
        </div>
    );
}

function discardReadsOlderThanShown() {
    router.flushAll();
    router.cancelAll({ sync: false, prefetch: false });
}

function revoke(id: number) {
    router.post(
        `/connections/${id}/revocation`,
        {},
        { preserveScroll: true, preserveState: true, onSuccess: discardReadsOlderThanShown },
    );
}

export function useConnectionSheet(
    list: Connection[],
    refreshFailed: boolean,
    recentEntries: InboxEntrySummary[] = [],
    initialOpenId: number | null = null,
) {
    const [openId, setOpenId] = useState<number | null>(initialOpenId);
    const [shownId, setShownId] = useState<number | null>(initialOpenId);
    const [holding, setHolding] = useState(initialOpenId !== null);
    const centered = useMedia('(min-width: 768px), (prefers-reduced-motion: reduce)');
    const shown = list.find((connection) => connection.id === shownId);
    const sheet = (
        <Dialog
            open={openId !== null}
            presentation={centered ? 'dialog' : 'sheet'}
            onOpenChange={(next) => !next && setOpenId(null)}
            onOpenChangeComplete={(next) => !next && setHolding(false)}
        >
            <DialogBackdrop data-fade={centered ? '' : undefined} className="fixed inset-0 bg-black/30" />
            <DialogContent
                initialFocus="content"
                className="flex max-h-[calc(100dvh-24px)] flex-col bg-neutral-50 outline-none data-[presentation=dialog]:fixed data-[presentation=dialog]:top-1/2 data-[presentation=dialog]:left-1/2 data-[presentation=dialog]:w-[min(424px,calc(100vw-24px))] data-[presentation=dialog]:-translate-x-1/2 data-[presentation=dialog]:-translate-y-1/2 data-[presentation=dialog]:rounded-[18px] data-[presentation=dialog]:pt-2 data-[presentation=dialog]:pb-4 data-[presentation=dialog]:ring-1 data-[presentation=dialog]:ring-black/[0.08] data-[presentation=sheet]:w-full data-[presentation=sheet]:rounded-t-[16px] data-[presentation=sheet]:pt-2 data-[presentation=sheet]:pb-[calc(var(--safe-bottom)+16px)] dark:bg-neutral-900 dark:data-[presentation=dialog]:ring-white/[0.08]"
            >
                {centered ? null : (
                    <div
                        aria-hidden="true"
                        className="mx-auto h-1 w-9 rounded-full bg-neutral-300 dark:bg-neutral-700"
                    />
                )}
                <div className="min-h-0 flex-1 overflow-y-auto px-4 md:px-6">
                    {shown ? (
                        <Detail
                            key={shown.id}
                            connection={shown}
                            recentEntries={recentEntries}
                            refreshFailed={refreshFailed}
                            onRevoke={() => revoke(shown.id)}
                            onClose={() => setOpenId(null)}
                        />
                    ) : null}
                </div>
            </DialogContent>
        </Dialog>
    );
    function open(id: number) {
        setShownId(id);
        setOpenId(id);
        setHolding(true);
    }
    return { open, holding, sheet };
}

export function GuideLink({ from }: { from: 'home' | 'connections' }) {
    return (
        <Button
            render={
                <ScreenLink
                    href={from === 'home' ? '/connect' : '/connect?from=connections'}
                    screen="Guide"
                    change="enter"
                />
            }
            aria-label="Connect an agent"
            className={`flex h-11 items-center gap-1.5 rounded-lg px-2 text-[16px] font-medium text-neutral-900 hover:bg-neutral-200/60 dark:text-neutral-100 dark:hover:bg-neutral-800 ${focusRing}`}
        >
            <PlusIcon />
            <span className="whitespace-nowrap">
                Connect<span className="tight:hidden"> an agent</span>
            </span>
        </Button>
    );
}

export function Address({ url, quiet }: { url: string; quiet?: boolean }) {
    return (
        <div
            className={`flex flex-wrap items-center justify-end gap-2 py-1.5 pr-1.5 pl-3 ${quiet ? 'rounded-lg bg-neutral-100 dark:bg-neutral-800/70' : `py-2 pr-2 pl-4 ${card}`}`}
        >
            <code className="min-w-0 flex-1 basis-[150px] font-mono text-[13px] leading-[20px] [overflow-wrap:anywhere]">
                {url}
            </code>
            <CopyButton text={url} />
        </div>
    );
}

function spokenList(names: string[]) {
    if (names.length < 2) return names.join('');
    return `${names.slice(0, -1).join(', ')}, or ${names.at(-1)}`;
}

export function FirstConnection({
    mcpUrl,
    clients,
    from,
}: {
    mcpUrl: string;
    clients: ClientListing[];
    from: 'home' | 'connections';
}) {
    const allowed = clients.filter((client) => client.allowed).map((client) => client.name);
    return (
        <div data-move="" style={moveName('card-connections')} className={`p-4 ${card} rounded-[12px]`}>
            <div className="flex -space-x-1.5" aria-hidden="true">
                {clients.map((client) => (
                    <span key={client.key} className="rounded-[9px] ring-2 ring-white dark:ring-neutral-900">
                        <ClientTile client={client.key} size={30} quiet={!client.allowed} />
                    </span>
                ))}
            </div>
            <h2 className="mt-3 text-[17px] leading-[22px] font-semibold">Connect your first agent</h2>
            <p className={`mt-1 mb-3 text-[14px] leading-[19px] text-pretty ${muted}`}>
                {allowed.length > 0
                    ? `Add this address in ${spokenList(allowed)}. The app then opens OS and asks you to approve it.`
                    : 'No app can connect to this OS yet. The person who runs it chooses which apps can connect.'}
            </p>
            <Address url={mcpUrl} quiet />
            <Button
                render={
                    <ScreenLink
                        href={from === 'home' ? '/connect' : '/connect?from=connections'}
                        screen="Guide"
                        change="enter"
                    />
                }
                className={`mt-2 -mb-1 flex min-h-11 w-full items-center justify-center gap-1 rounded-lg text-[15px] font-semibold text-neutral-900 hover:bg-neutral-100 dark:text-neutral-100 dark:hover:bg-neutral-800 ${focusRing}`}
            >
                Step-by-step for each app
                <ChevronRightIcon className="!text-current" />
            </Button>
        </div>
    );
}
