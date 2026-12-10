import { router, usePage } from '@inertiajs/react';
import { Button } from '@ui-sdk/react/button';
import { DialogClose, DialogDescription, DialogTitle } from '@ui-sdk/react/dialog';
import { useRef, useState } from 'react';
import { fullDate, useNow } from './clock';
import { isEnded, timeLeft, timeSince, type Connection } from './connections';
import { RefreshFailed } from './freshness';
import { EntryHeadline, StatusLine, shortTime } from './inbox';
import { NotificationPermissionControl, PermissionControl, type Permission } from './inbox-detail';
import { ConfirmAlert, ResponsiveSheet } from './overlays';
import { useConnectionSpaces } from './spaces';
import {
    ChevronRightIcon,
    ClientTile,
    Fade,
    Notice,
    ScreenLink,
    StatusPill,
    card,
    focusRing,
    groupRowButton,
    insetDivider,
    muted,
    quietButton,
} from './ui';

function AgentPlusIcon() {
    return (
        <svg
            aria-hidden="true"
            viewBox="0 0 20 20"
            className="size-[18px] shrink-0"
            fill="none"
            stroke="currentColor"
            strokeWidth={1.6}
            strokeLinecap="round"
            strokeLinejoin="round"
        >
            <circle cx="8" cy="6.5" r="3" />
            <path d="M2.8 16.5c.6-3 2.7-4.7 5.2-4.7 1.3 0 2.5.4 3.4 1.2" />
            <path d="M15 11v5.5M12.25 13.75h5.5" />
        </svg>
    );
}

const agentCreationPermission: Permission = {
    capability: 'agents.create',
    field: 'agentCreationAllowed',
    title: 'Create agents',
    switchLabel: (name) => `Allow ${name} to create agents`,
    icon: () => <AgentPlusIcon />,
    allowedNote: (name) => `${name} can add agents to your list. You rename and delete them on the Agents screen.`,
    offNote: (name) =>
        `New connections start with this off. If you allow it, ${name} can add agents to your list the next time it refreshes its tool list.`,
};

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
    finalFocus,
}: {
    connection: Connection;
    open: boolean;
    onOpenChange: (open: boolean) => void;
    onRevoke: () => void;
    onClosed: () => void;
    finalFocus: () => HTMLElement | null;
}) {
    return (
        <ConfirmAlert
            open={open}
            onOpenChange={onOpenChange}
            onClosed={onClosed}
            finalFocus={finalFocus}
            title={`Revoke “${connection.name}”?`}
            description={`${connection.client}’s next request to OS will fail. To use it again, connect again from ${connection.client}.`}
            confirmLabel="Revoke"
            onConfirm={onRevoke}
        />
    );
}

function Detail({
    connection,
    refreshFailed,
    onRevoke,
    onClose,
}: {
    connection: Connection;
    refreshFailed: boolean;
    onRevoke: () => void;
    onClose: () => void;
}) {
    const [asking, setAsking] = useState(false);
    const done = useRef<HTMLButtonElement>(null);
    const revokeConfirmed = useRef(false);
    const { checkedAt } = usePage<{ checkedAt: string | number }>().props;
    const now = useNow(checkedAt);
    const ended = isEnded(connection);
    const connected = new Date(connection.connectedAt);
    const ends = new Date(connection.endsAt);
    const spaces = useConnectionSpaces(
        connection,
        `${connection.liveness}:${connection.notificationsAllowed}:${connection.agentCreationAllowed}:${checkedAt}`,
    );
    const latest = spaces.recent;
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
                {ended ? null : (
                    <div className="border-t border-neutral-200 dark:border-neutral-800">
                        <PermissionControl
                            key={connection.id}
                            permission={agentCreationPermission}
                            connectionId={connection.id}
                            connectionName={connection.name}
                            clientName={connection.client}
                            liveness={connection.liveness}
                            allowed={connection.agentCreationAllowed}
                        />
                    </div>
                )}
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
                <DetailRow label="Connected" value={fullDate(connected, now.zone)} note={timeSince(connected, now)} />
                <Fade on={connection.liveness} tag="div" className={`${insetDivider} before:left-4`}>
                    {connection.liveness === 'revoked' && connection.revokedAt ? (
                        <DetailRow
                            label="Revoked"
                            value={fullDate(new Date(connection.revokedAt), now.zone)}
                            note={timeSince(new Date(connection.revokedAt), now)}
                        />
                    ) : connection.liveness === 'ended' ? (
                        <DetailRow label="Expired" value={fullDate(ends, now.zone)} note={timeSince(ends, now)} />
                    ) : (
                        <DetailRow label="Ends" value={fullDate(ends, now.zone)} note={timeLeft(ends, now)} />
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
                        onClick={() => {
                            revokeConfirmed.current = false;
                            setAsking(true);
                        }}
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
                onRevoke={() => {
                    revokeConfirmed.current = true;
                    onRevoke();
                }}
                finalFocus={() => (revokeConfirmed.current ? done.current : null)}
                onClosed={() => done.current?.scrollIntoView({ block: 'nearest' })}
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

export function ConnectionSheet({
    open,
    connection,
    refreshFailed,
    onClose,
    onClosed,
}: {
    open: boolean;
    connection: Connection | undefined;
    refreshFailed: boolean;
    onClose: () => void;
    onClosed: () => void;
}) {
    return (
        <ResponsiveSheet open={open} onOpenChange={(next) => !next && onClose()} onClosed={onClosed}>
            {connection ? (
                <Detail
                    key={connection.id}
                    connection={connection}
                    refreshFailed={refreshFailed}
                    onRevoke={() => revoke(connection.id)}
                    onClose={onClose}
                />
            ) : null}
        </ResponsiveSheet>
    );
}
