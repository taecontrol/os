import { router } from '@inertiajs/react';
import { Button } from '@ui-sdk/react/button';
import { Dialog, DialogBackdrop, DialogClose, DialogContent, DialogTitle } from '@ui-sdk/react/dialog';
import { Switch } from '@ui-sdk/react/switch';
import { useState, type ReactNode } from 'react';
import {
    BellIcon,
    StatusIcon,
    agentLabel,
    detailTime,
    notificationCapability,
    rowHeadline,
    shownSpace,
    statusLabelOf,
    type EntrySpace,
    type InboxEntryDetail,
} from './inbox';
import type { Now } from './clock';
import { SafeMarkdown } from './markdown';
import { prefetchConnectionAccess } from './space-grants';
import {
    ChevronRightIcon,
    ClientTile,
    Notice,
    ScreenLink,
    Spinner,
    SwitchTrack,
    card,
    caution,
    focusRing,
    muted,
    quietButton,
    type Status,
} from './ui';
import { sessionRefused } from './csrf';

function explanationFor(entry: InboxEntryDetail): { title: string; body: string } | null {
    const isNotification = entry.capability === notificationCapability;
    if (entry.status === 'interrupted') {
        return {
            title: 'Outcome unconfirmed',
            body: isNotification
                ? 'OS stopped before it recorded what happened. The notification may or may not have reached your phone.'
                : 'OS stopped before it recorded what happened. The request may or may not have completed.',
        };
    }
    if (entry.status === 'in_progress') {
        return isNotification
            ? {
                  title: 'Sending now',
                  body: 'OS is delivering this notification to your phones right now.',
              }
            : {
                  title: 'In progress',
                  body: 'OS is handling this request right now.',
              };
    }
    if (entry.status === 'succeeded') return null;

    switch (entry.reason) {
        case 'not_granted':
            return isNotification
                ? {
                      title: 'OS didn’t send this',
                      body: `${entry.connection.name} isn’t allowed to send you notifications, so this never reached your phone.`,
                  }
                : {
                      title: 'OS refused this',
                      body: `${entry.connection.name} isn’t allowed to do this, so nothing happened.`,
                  };
        case 'denied_by_grant':
            return isNotification
                ? {
                      title: 'OS didn’t send this',
                      body: `Notifications are blocked for ${entry.connection.name}, so nothing was sent.`,
                  }
                : {
                      title: 'OS refused this',
                      body: `This permission is blocked for ${entry.connection.name}, so nothing happened.`,
                  };
        case 'module_off':
            return {
                title: 'Turned off on this OS',
                body: 'The person who runs this OS turned this off for now, so OS refused the request and nothing happened. Your permissions and data are kept, and it works again once it’s turned back on.',
            };
        case 'unknown_agent':
            return {
                title: 'OS refused this',
                body: `${entry.connection.name} said this came from an agent named “${entry.agent?.name ?? ''}”, and you have no agent by that name, so nothing happened.`,
            };
        case 'approval_unavailable':
            return {
                title: isNotification ? 'OS didn’t send this' : 'OS refused this',
                body: 'This permission asks for your approval, and OS can’t ask for approval yet.',
            };
        case 'connection_revoked':
            return {
                title: 'Connection revoked',
                body: `${entry.connection.name} was revoked before this request arrived, so OS refused it without reading the request.`,
            };
        case 'connection_expired':
            return {
                title: 'Connection expired',
                body: `${entry.connection.name} had already expired when this request arrived, so OS refused it.`,
            };
        case 'client_blocked':
            return {
                title: 'App not allowed',
                body: `The person who runs this OS doesn’t allow ${entry.connection.client} right now, so OS refused this request.`,
            };
        case 'no_recipients':
            return {
                title: 'No phone to reach',
                body: 'None of your phones have notifications turned on in OS. Turn them on under This iPhone on Home.',
            };
        case 'timed_out':
            return {
                title: 'Delivery unconfirmed',
                body: 'The push service didn’t confirm this notification in time, so it may or may not have arrived.',
            };
        case 'unreachable':
            return {
                title: 'Couldn’t reach your phones',
                body: 'Apple’s push service didn’t accept this notification. You can still read it here.',
            };
        case 'not_configured':
            return {
                title: 'Notifications aren’t set up',
                body: 'This OS installation doesn’t have a push key configured yet.',
            };
        case 'invalid_input':
            return {
                title: 'OS couldn’t accept the request',
                body: isNotification
                    ? `${entry.connection.name} sent notification parameters that didn’t pass OS’s checks, so nothing was sent.`
                    : `${entry.connection.name} sent parameters that didn’t pass OS’s checks, so nothing happened.`,
            };
        case 'not_found':
            return {
                title: 'Item not found',
                body: 'OS couldn’t find that item, so nothing changed.',
            };
        case 'version_conflict':
            return {
                title: 'Version did not match',
                body: 'The item didn’t match the version this connection expected, so OS stopped without changing it.',
            };
        case 'already_exists':
            return {
                title: 'Already exists',
                body: 'You already have one with that name, so OS didn’t create another.',
            };
        case 'limit_reached':
            return {
                title: 'Limit reached',
                body: 'You already have as many as OS keeps, so nothing was created. Delete one to make room.',
            };
        case 'internal':
            return {
                title: 'Something went wrong',
                body: isNotification
                    ? 'OS ran into an internal problem while handling this notification.'
                    : 'OS ran into an internal problem while handling this request.',
            };
        default:
            return null;
    }
}

function ShieldCheckIcon() {
    return (
        <svg
            aria-hidden="true"
            viewBox="0 0 16 16"
            className="size-3.5 shrink-0"
            fill="none"
            stroke="currentColor"
            strokeWidth={1.6}
            strokeLinecap="round"
            strokeLinejoin="round"
        >
            <path d="M8 1.75 13 3.8v3.7c0 3.3-2.1 5.6-5 6.75-2.9-1.15-5-3.45-5-6.75V3.8L8 1.75Z" />
            <path d="m5.7 8.2 1.6 1.6 3.1-3.4" />
        </svg>
    );
}

function NoteBubbleIcon() {
    return (
        <svg
            aria-hidden="true"
            viewBox="0 0 16 16"
            className="size-3.5 shrink-0"
            fill="none"
            stroke="currentColor"
            strokeWidth={1.5}
            strokeLinecap="round"
            strokeLinejoin="round"
        >
            <path d="M2.5 3.5h11v7.5H6.8L3.5 13.5V11h-1V3.5Z" />
            <path d="M5.5 6.5h5M5.5 8.8h3.5" />
        </svg>
    );
}

type SaveState =
    | { kind: 'idle' }
    | { kind: 'saving'; target: boolean }
    | { kind: 'confirming' }
    | { kind: 'rejected'; message: string; target: boolean }
    | { kind: 'unconfirmed' };

export type PermissionField = 'notificationsAllowed' | 'agentCreationAllowed';

type PermissionHolder = { id: number } & Partial<Record<PermissionField, boolean>>;

function withAllowed(props: Record<string, unknown>, connectionId: number, field: PermissionField, allowed: boolean) {
    const next: Record<string, unknown> = {};
    if (Array.isArray(props.connections)) {
        next.connections = (props.connections as PermissionHolder[]).map((connection) =>
            connection.id === connectionId ? { ...connection, [field]: allowed } : connection,
        );
    }
    const selected = props.selectedEntry as { connection?: PermissionHolder } | null | undefined;
    if (selected?.connection?.id === connectionId && field in selected.connection) {
        next.selectedEntry = { ...selected, connection: { ...selected.connection, [field]: allowed } };
    }
    return next;
}

function readAllowedFromProps(
    props: Record<string, unknown>,
    connectionId: number,
    field: PermissionField,
): boolean | undefined {
    const connections = props.connections as PermissionHolder[] | undefined;
    const match = connections?.find((connection) => connection.id === connectionId);
    if (match) return match[field];
    const selected = props.selectedEntry as { connection?: PermissionHolder } | undefined;
    if (selected?.connection?.id === connectionId) return selected.connection[field];
    return undefined;
}

interface ControlProps {
    connectionId: number;
    connectionName: string;
    clientName: string;
    liveness: Status;
    allowed: boolean;
    inlineNote?: string;
}

export interface Permission {
    capability: string;
    field: PermissionField;
    title: string;
    switchLabel: (connectionName: string) => string;
    icon: (allowed: boolean) => ReactNode;
    allowedNote: (connectionName: string) => string;
    offNote: (connectionName: string) => string;
}

const notificationsPermission: Permission = {
    capability: 'notifications.send',
    field: 'notificationsAllowed',
    title: 'Send you notifications',
    switchLabel: (name) => `Allow ${name} to send you notifications`,
    icon: (allowed) => <BellIcon allowed={allowed} />,
    allowedNote: (name) =>
        `${name} can send you notifications. It sees the tool the next time it refreshes its tool list.`,
    offNote: (name) =>
        `New connections start with this off. If you allow it, ${name} sees the notification tool the next time it refreshes its tool list.`,
};

export function NotificationPermissionControl(props: ControlProps) {
    return <PermissionControl permission={notificationsPermission} {...props} />;
}

export function PermissionControl({
    permission,
    connectionId,
    connectionName,
    clientName,
    liveness,
    allowed,
    inlineNote,
}: ControlProps & { permission: Permission }) {
    const [save, setSave] = useState<SaveState>({ kind: 'idle' });
    const ended = liveness === 'revoked' || liveness === 'ended';
    const busy = save.kind === 'saving' || save.kind === 'confirming';

    function confirmFromServer(target: boolean | null) {
        setSave({ kind: 'confirming' });
        router.reload({
            onSuccess: (page) => {
                router.flushAll();
                const fresh = readAllowedFromProps(
                    page.props as Record<string, unknown>,
                    connectionId,
                    permission.field,
                );
                if (target !== null && fresh !== undefined && fresh !== target) {
                    setSave({
                        kind: 'rejected',
                        message: 'Couldn’t save this permission.',
                        target,
                    });
                } else {
                    setSave({ kind: 'idle' });
                }
            },
            onCancel: () => {
                setSave({ kind: 'idle' });
            },
            onHttpException: (response: { status: number; headers: Record<string, string> }) => {
                if (sessionRefused(response)) return true;
                setSave({ kind: 'unconfirmed' });
                return false;
            },
            onNetworkError: () => {
                setSave({ kind: 'unconfirmed' });
                return false;
            },
        });
    }

    function submit(nextAllowed: boolean) {
        if (busy || ended) return;
        setSave({ kind: 'saving', target: nextAllowed });
        const url = `/connections/${connectionId}/grants/${permission.capability}`;
        const options = {
            async: false,
            preserveScroll: true,
            preserveState: true,
            onSuccess: () => {
                router.flushAll();
                setSave({ kind: 'idle' });
            },
            onCancel: () => {
                setSave({ kind: 'idle' });
            },
            onError: (errors: Record<string, string>) => {
                setSave({
                    kind: 'rejected',
                    message: errors.mode ?? 'Couldn’t save this permission.',
                    target: nextAllowed,
                });
            },
            onHttpException: (response: { status: number; headers: Record<string, string> }) => {
                if (sessionRefused(response)) return true;
                confirmFromServer(nextAllowed);
                return false;
            },
            onNetworkError: () => {
                confirmFromServer(nextAllowed);
                return false;
            },
        };

        const optimistic = router.optimistic((current: Record<string, unknown>) =>
            withAllowed(current, connectionId, permission.field, nextAllowed),
        );
        if (nextAllowed) {
            optimistic.put(url, { mode: 'allow' }, options);
        } else {
            optimistic.delete(url, options);
        }
    }

    const statusLabel =
        save.kind === 'saving'
            ? save.target
                ? 'Allowing…'
                : 'Turning off…'
            : save.kind === 'confirming'
              ? 'Checking…'
              : save.kind === 'unconfirmed'
                ? 'Status unknown'
                : ended
                  ? 'Not available'
                  : allowed
                    ? 'Allowed'
                    : 'Off';

    const showActiveStyle = allowed && !ended && save.kind !== 'confirming' && save.kind !== 'unconfirmed';

    return (
        <div>
            <div className="flex items-center gap-3 px-4 py-3">
                <span
                    aria-hidden="true"
                    className={`grid size-9 shrink-0 place-items-center rounded-[9px] ${
                        showActiveStyle
                            ? 'bg-[oklch(0.95_0.05_150)] text-[oklch(0.42_0.11_150)] dark:bg-[oklch(0.3_0.06_150)] dark:text-[oklch(0.85_0.12_150)]'
                            : 'bg-neutral-200/80 text-neutral-600 dark:bg-neutral-800 dark:text-neutral-300'
                    }`}
                >
                    {permission.icon(showActiveStyle)}
                </span>
                <div className="min-w-0 flex-1">
                    <p className="text-[16px] leading-[21px] font-medium">{permission.title}</p>
                    <p
                        role="status"
                        aria-live="polite"
                        className={`flex items-center gap-1.5 text-[13px] leading-[18px] ${
                            showActiveStyle
                                ? 'font-medium text-[oklch(0.42_0.11_150)] dark:text-[oklch(0.85_0.12_150)]'
                                : muted
                        }`}
                    >
                        {busy ? <Spinner /> : null}
                        <span>{statusLabel}</span>
                    </p>
                </div>
                {ended || save.kind === 'unconfirmed' ? null : (
                    <Switch
                        checked={allowed}
                        aria-disabled={busy || undefined}
                        onCheckedChange={(checked) => submit(checked)}
                        aria-label={permission.switchLabel(connectionName)}
                        className={`group grid min-h-11 min-w-12 cursor-pointer place-items-center rounded-md aria-disabled:cursor-wait aria-disabled:opacity-60 ${focusRing}`}
                    >
                        <SwitchTrack />
                    </Switch>
                )}
            </div>
            {save.kind === 'rejected' ? (
                <div className="mx-3 mb-3 flex flex-wrap items-center gap-2 rounded-lg bg-[oklch(0.97_0.035_85)] px-3 py-2.5 text-[14px] leading-[19px] text-[oklch(0.4_0.08_70)] dark:bg-[oklch(0.25_0.04_80)] dark:text-[oklch(0.88_0.08_85)]">
                    <p role="alert" className="min-w-0 flex-1 text-pretty">
                        {save.message}
                    </p>
                    <Button
                        onClick={() => submit(save.target)}
                        className={`min-h-9 rounded-lg bg-black/[0.07] px-3 text-[14px] font-semibold hover:bg-black/[0.12] dark:bg-white/[0.12] dark:hover:bg-white/[0.18] ${focusRing}`}
                    >
                        Try again
                    </Button>
                </div>
            ) : save.kind === 'unconfirmed' ? (
                <div className="mx-3 mb-3 flex flex-wrap items-center gap-2 rounded-lg bg-[oklch(0.97_0.035_85)] px-3 py-2.5 text-[14px] leading-[19px] text-[oklch(0.4_0.08_70)] dark:bg-[oklch(0.25_0.04_80)] dark:text-[oklch(0.88_0.08_85)]">
                    <p role="alert" className="min-w-0 flex-1 text-pretty">
                        Couldn’t confirm whether this changed. Check again when OS is reachable.
                    </p>
                    <Button
                        onClick={() => confirmFromServer(null)}
                        className={`min-h-9 rounded-lg bg-black/[0.07] px-3 text-[14px] font-semibold hover:bg-black/[0.12] dark:bg-white/[0.12] dark:hover:bg-white/[0.18] ${focusRing}`}
                    >
                        Check again
                    </Button>
                </div>
            ) : null}
            {save.kind === 'unconfirmed' ? null : (
                <p className={`px-4 pb-3 pl-[64px] text-[13px] leading-[18px] text-pretty ${muted}`}>
                    {ended
                        ? 'Ended connections can’t be given permissions.'
                        : inlineNote
                          ? inlineNote
                          : liveness === 'blocked'
                            ? `${clientName} isn’t allowed right now. Your choice here applies once the person who runs this OS allows ${clientName} again.`
                            : allowed
                              ? permission.allowedNote(connectionName)
                              : permission.offNote(connectionName)}
                </p>
            )}
        </div>
    );
}

function SpaceIcon() {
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
            <path d="M2.75 6.25a1.5 1.5 0 0 1 1.5-1.5h3.4l1.6 1.75h6.5a1.5 1.5 0 0 1 1.5 1.5v6.75a1.5 1.5 0 0 1-1.5 1.5H4.25a1.5 1.5 0 0 1-1.5-1.5Z" />
        </svg>
    );
}

function SpaceLine({ space }: { space: EntrySpace }) {
    const content = (
        <>
            <span className="grid size-7 shrink-0 place-items-center rounded-[7px] bg-neutral-200/80 text-neutral-600 dark:bg-neutral-800 dark:text-neutral-300">
                <SpaceIcon />
            </span>
            <span className="min-w-0 flex-1">
                <span className={`block text-[12px] leading-[16px] ${muted}`}>Space</span>
                <span
                    className={`block text-[15px] leading-[20px] font-medium [overflow-wrap:anywhere] ${space.deleted ? muted : ''}`}
                >
                    {space.deleted ? `${space.name} (deleted)` : space.name}
                </span>
            </span>
        </>
    );
    if (space.id === null || space.deleted) {
        return (
            <div className="mt-1">
                <div className="flex items-center gap-2.5 px-2.5 py-2">{content}</div>
                <p className={`px-2.5 text-[13px] leading-[18px] ${muted}`}>Deleted Space. Activity history is kept.</p>
            </div>
        );
    }
    return (
        <Button
            render={<ScreenLink href={`/spaces/${space.id}`} screen="Spaces" change="enter" />}
            className={`mt-1 flex w-full items-center gap-2.5 rounded-[10px] px-2.5 py-2 text-left transition-colors hover:bg-neutral-100 active:bg-neutral-200/70 dark:hover:bg-neutral-800/70 ${focusRing}`}
        >
            {content}
            <ChevronRightIcon />
        </Button>
    );
}

export function EntryDetailContent({
    entry,
    now,
    refreshFailed = false,
    loadingDetails = false,
    onOpenConnection,
}: {
    entry: InboxEntryDetail;
    now: Now;
    refreshFailed?: boolean;
    loadingDetails?: boolean;
    onOpenConnection?: (connectionId: number) => void;
}) {
    const headline = rowHeadline(entry).text;
    const explanation = explanationFor(entry);
    const hasClaims = entry.agent !== null || entry.claims.purpose !== null || entry.claims.session !== null;
    const isEnded = entry.connection.liveness === 'revoked' || entry.connection.liveness === 'ended';
    const isNotification = entry.capability === notificationCapability;
    const showInlineGrant = isNotification && entry.status === 'refused' && entry.reason === 'not_granted' && !isEnded;
    const space = shownSpace(entry);

    return (
        <div className="space-y-4">
            {refreshFailed ? (
                <Notice announce>
                    Couldn’t check for changes, so what you see may be out of date. OS keeps trying.
                </Notice>
            ) : null}
            <div>
                <div className="flex flex-wrap items-center gap-x-1.5 gap-y-0.5 text-[13px] leading-[18px]">
                    <StatusIcon status={entry.status} />
                    <span
                        className={
                            entry.status === 'succeeded' || entry.status === 'in_progress'
                                ? 'font-medium text-neutral-700 dark:text-neutral-300'
                                : entry.status === 'interrupted'
                                  ? `font-medium ${caution}`
                                  : 'font-medium text-danger dark:text-danger-dark'
                        }
                    >
                        {statusLabelOf(entry.status, isNotification)}
                    </span>
                    <span className={muted}>·</span>
                    <time dateTime={entry.startedAt} className={muted}>
                        {detailTime(entry.startedAt, now)}
                    </time>
                </div>
                <h2 className="mt-1.5 text-[22px] leading-[28px] font-bold tracking-[-0.015em] [overflow-wrap:anywhere]">
                    {headline}
                </h2>
                {onOpenConnection ? (
                    <Button
                        onClick={() => onOpenConnection(entry.connection.id)}
                        onPointerEnter={() => prefetchConnectionAccess(entry.connection.id)}
                        onPointerDown={() => prefetchConnectionAccess(entry.connection.id)}
                        className={`mt-3 flex w-full items-center gap-2.5 rounded-[10px] px-2.5 py-2 text-left transition-colors hover:bg-neutral-100 active:bg-neutral-200/70 dark:hover:bg-neutral-800/70 ${focusRing}`}
                    >
                        <ClientTile
                            client={entry.connection.clientKey}
                            size={28}
                            quiet={entry.connection.liveness !== 'active'}
                        />
                        <span className="min-w-0 flex-1">
                            <span className="flex flex-wrap items-center gap-x-2 gap-y-0.5">
                                <span className="text-[15px] font-medium [overflow-wrap:anywhere]">
                                    {entry.connection.name}
                                </span>
                                <span className="inline-flex items-center gap-1 text-[13px] font-medium text-[oklch(0.42_0.11_150)] dark:text-[oklch(0.85_0.12_150)]">
                                    <ShieldCheckIcon />
                                    Verified by OS
                                </span>
                            </span>
                        </span>
                        <ChevronRightIcon />
                    </Button>
                ) : (
                    <div className="mt-3 flex items-center gap-2.5 px-1">
                        <ClientTile
                            client={entry.connection.clientKey}
                            size={28}
                            quiet={entry.connection.liveness !== 'active'}
                        />
                        <span className="text-[15px] font-medium [overflow-wrap:anywhere]">
                            {entry.connection.name}
                        </span>
                        <span className="inline-flex items-center gap-1 text-[13px] font-medium text-[oklch(0.42_0.11_150)] dark:text-[oklch(0.85_0.12_150)]">
                            <ShieldCheckIcon />
                            Verified by OS
                        </span>
                    </div>
                )}
                {space ? <SpaceLine space={space} /> : null}
            </div>

            {explanation ? (
                <div className={`overflow-hidden ${card} dark:bg-neutral-950/60`}>
                    <div className="px-4 py-3.5">
                        <h3 className="text-[15px] leading-[20px] font-semibold">{explanation.title}</h3>
                        <p className={`mt-1 text-[14px] leading-[20px] text-pretty ${muted}`}>{explanation.body}</p>
                    </div>
                    {showInlineGrant ? (
                        <div className="border-t border-neutral-200 dark:border-neutral-800">
                            <NotificationPermissionControl
                                key={entry.connection.id}
                                connectionId={entry.connection.id}
                                connectionName={entry.connection.name}
                                clientName={entry.connection.client}
                                liveness={entry.connection.liveness}
                                allowed={entry.connection.notificationsAllowed}
                                inlineNote={
                                    entry.connection.notificationsAllowed
                                        ? `You’ve allowed notifications since. ${entry.connection.name} can notify you on its next try. OS won’t resend this one.`
                                        : `If you allow it, ${entry.connection.name} can notify you from its next try. OS won’t send this one.`
                                }
                            />
                        </div>
                    ) : null}
                </div>
            ) : null}

            {entry.notification?.details ? (
                <div>
                    {entry.status === 'refused' ? (
                        <p className={`mb-1.5 px-1 text-[12px] font-medium tracking-[0.02em] uppercase ${muted}`}>
                            Details it wanted to send
                        </p>
                    ) : null}
                    <div className={`px-4 py-3.5 ${card} dark:bg-neutral-950/60`}>
                        <SafeMarkdown content={entry.notification.details} />
                    </div>
                </div>
            ) : loadingDetails ? (
                <div aria-hidden="true" className={`space-y-2.5 px-4 py-4 ${card} dark:bg-neutral-950/60`}>
                    <div className="h-3 w-2/5 rounded-full bg-neutral-200 motion-safe:animate-pulse dark:bg-neutral-800" />
                    <div className="h-3 w-full rounded-full bg-neutral-200 motion-safe:animate-pulse dark:bg-neutral-800" />
                    <div className="h-3 w-4/5 rounded-full bg-neutral-200 motion-safe:animate-pulse dark:bg-neutral-800" />
                </div>
            ) : null}

            {hasClaims ? (
                <div>
                    <div className="mb-1.5 flex items-center justify-between gap-2 px-1 text-[12px] leading-[16px]">
                        <span className={`font-medium tracking-[0.02em] uppercase ${muted}`}>The agent says</span>
                        <span className="inline-flex items-center gap-1 font-medium text-neutral-700 dark:text-neutral-300">
                            <NoteBubbleIcon />
                            Not verified by OS
                        </span>
                    </div>
                    <dl className="divide-y divide-dashed divide-neutral-300 rounded-[10px] border border-dashed border-neutral-300 bg-neutral-100/50 dark:divide-neutral-700 dark:border-neutral-700 dark:bg-neutral-950/40">
                        {entry.agent ? (
                            <div className="px-4 py-3">
                                <dt className={`text-[12px] leading-[16px] ${muted}`}>Agent</dt>
                                <dd
                                    className={`mt-0.5 text-[15px] leading-[21px] font-medium [overflow-wrap:anywhere] ${
                                        entry.agent.standing === 'known' ? '' : muted
                                    }`}
                                >
                                    {agentLabel(entry.agent)}
                                </dd>
                            </div>
                        ) : null}
                        {entry.claims.purpose ? (
                            <div className="px-4 py-3">
                                <dt className={`text-[12px] leading-[16px] ${muted}`}>Purpose</dt>
                                <dd className="mt-0.5 text-[15px] leading-[21px] [overflow-wrap:anywhere]">
                                    “{entry.claims.purpose}”
                                </dd>
                            </div>
                        ) : null}
                        {entry.claims.session ? (
                            <div className="px-4 py-3">
                                <dt className={`text-[12px] leading-[16px] ${muted}`}>Session</dt>
                                <dd className="mt-0.5 font-mono text-[13.5px] leading-[20px] [overflow-wrap:anywhere]">
                                    “{entry.claims.session}”
                                </dd>
                            </div>
                        ) : null}
                    </dl>
                    <p className={`mt-1.5 px-1 text-[12.5px] leading-[18px] text-pretty ${muted}`}>
                        OS verified which connection sent this. The agent wrote the words, and OS can’t confirm they’re
                        true.
                    </p>
                </div>
            ) : null}

            <p className={`px-1 text-[12.5px] leading-[18px] ${muted}`}>
                {entry.capability === notificationCapability ? 'Notification' : 'Attempt'} · Entry {entry.id}
            </p>
        </div>
    );
}

export function EntrySheet({
    open,
    entry,
    loadingDetails,
    now,
    refreshFailed,
    stepper,
    onOpenConnection,
    onClose,
}: {
    open: boolean;
    entry: InboxEntryDetail | null;
    loadingDetails: boolean;
    now: Now;
    refreshFailed: boolean;
    stepper: ReactNode;
    onOpenConnection: (connectionId: number) => void;
    onClose: () => void;
}) {
    const [held, setHeld] = useState<{ entry: InboxEntryDetail; stepper: ReactNode; loadingDetails: boolean } | null>(
        null,
    );
    if (entry && held?.entry !== entry) setHeld({ entry, stepper, loadingDetails });
    const shown = entry ? { entry, stepper, loadingDetails } : held;
    return (
        <Dialog
            open={open}
            presentation="sheet"
            onOpenChange={(next) => {
                if (!next) onClose();
            }}
            onOpenChangeComplete={(next) => !next && setHeld(null)}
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
                <DialogTitle className="sr-only">{shown ? `Entry ${shown.entry.id}` : 'Inbox entry'}</DialogTitle>
                <div
                    inert={!open}
                    aria-hidden={!open || undefined}
                    className="min-h-0 flex-1 overflow-y-auto overscroll-contain px-4 pb-3"
                >
                    {shown ? (
                        <EntryDetailContent
                            entry={shown.entry}
                            now={now}
                            refreshFailed={refreshFailed}
                            loadingDetails={shown.loadingDetails}
                            onOpenConnection={onOpenConnection}
                        />
                    ) : null}
                </div>
                <div
                    inert={!open}
                    aria-hidden={!open || undefined}
                    className="flex items-center gap-1 border-t border-neutral-200 bg-neutral-50 px-3 pt-2 pb-[calc(var(--safe-bottom)+10px)] dark:border-neutral-800 dark:bg-neutral-900"
                >
                    {shown?.stepper}
                    <span className="flex-1" />
                    <DialogClose className={`${quietButton} !w-auto px-4`}>Done</DialogClose>
                </div>
            </DialogContent>
        </Dialog>
    );
}
