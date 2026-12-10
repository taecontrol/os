import { usePage } from '@inertiajs/react';
import { Button } from '@ui-sdk/react/button';
import { useMemo, useState, type ReactNode } from 'react';
import { sameName, type ClientKey } from './clients';
import { daysBetween, shortDate, type Now } from './clock';
import { deferredSheet } from './deferred-sheet';
import { useFreshScreen } from './freshness';
import { preloader } from './idle';
import { BellIcon } from './inbox';
import { prefetchConnectionAccess } from './space-grants';
import { moveName, useSettled } from './list-motion';
import {
    ChevronRightIcon,
    ClientTile,
    CopyButton,
    Fade,
    PlusIcon,
    ScreenLink,
    card,
    caution,
    focusRing,
    groupRowButton,
    insetDivider,
    muted,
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
    agentCreationAllowed: boolean;
}

export interface ClientListing {
    key: ClientKey;
    name: string;
    allowed: boolean;
}

const soonDays = 3;

export function timeLeft(date: Date, now: Now) {
    const days = daysBetween(now.at, date, now.zone);
    if (days <= 0) return 'today';
    if (days === 1) return 'tomorrow';
    return `in ${days} days`;
}

export function timeSince(date: Date, now: Now) {
    const days = daysBetween(date, now.at, now.zone);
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

function endsSoon(connection: Connection, now: Now) {
    return connection.liveness === 'active' && daysBetween(now.at, new Date(connection.endsAt), now.zone) <= soonDays;
}

function statusLine(connection: Connection, now: Now) {
    if (connection.liveness === 'active') return `Ends ${timeLeft(new Date(connection.endsAt), now)}`;
    if (connection.liveness === 'blocked') return 'Blocked, app not allowed';
    const when = endedAt(connection);
    const day = daysBetween(when, now.at, now.zone) === 0 ? 'today' : shortDate(when, now);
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

export function useRows(list: Connection[], hold: boolean) {
    const arranged = useSettled(list, hold, sameArrangement);
    return useMemo(() => {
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
    }, [list, arranged]);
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
    now,
    onOpen,
}: {
    connection: Connection;
    twin: boolean;
    now: Now;
    onOpen: () => void;
}) {
    const ended = isEnded(connection);
    const context = [
        sameName(connection.name, connection.client) ? null : connection.client,
        twin && !ended ? `Connected ${shortDate(new Date(connection.connectedAt), now)}` : null,
    ].filter(Boolean);
    return (
        <Button
            onClick={onOpen}
            onPointerEnter={() => preloadConnection(connection.id)}
            onPointerDown={() => preloadConnection(connection.id)}
            onFocus={preloadConnectionSheet}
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

const loadConnectionDetail = preloader(() => import('./connection-detail'));

function preloadConnectionSheet() {
    void loadConnectionDetail().catch(() => undefined);
}

function preloadConnection(connectionId: number) {
    preloadConnectionSheet();
    prefetchConnectionAccess(connectionId);
}

const ConnectionSheet = deferredSheet(loadConnectionDetail, (module) => module.ConnectionSheet);

export function useConnectionSheet(list: Connection[], refreshFailed: boolean, initialOpenId: number | null = null) {
    const [openId, setOpenId] = useState<number | null>(initialOpenId);
    const [shownId, setShownId] = useState<number | null>(initialOpenId);
    const [holding, setHolding] = useState(initialOpenId !== null);
    const shown = list.find((connection) => connection.id === shownId);
    const sheet = (
        <ConnectionSheet
            open={openId !== null}
            connection={shown}
            refreshFailed={refreshFailed}
            onClose={() => setOpenId(null)}
            onClosed={() => setHolding(false)}
        />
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
