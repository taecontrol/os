import { router } from '@inertiajs/react';
import { Button } from '@ui-sdk/react/button';
import { Switch } from '@ui-sdk/react/switch';
import { useState } from 'react';
import type { ClientKey } from './clients';
import { SafeMarkdown } from './markdown';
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
    groupRowButton,
    insetDivider,
    muted,
    type Status,
} from './ui';

export type EntryStatus = 'succeeded' | 'failed' | 'refused' | 'in_progress' | 'interrupted';

export type EntryReason =
    | 'connection_revoked'
    | 'connection_expired'
    | 'client_blocked'
    | 'not_granted'
    | 'denied_by_grant'
    | 'module_off'
    | 'approval_unavailable'
    | 'invalid_input'
    | 'not_configured'
    | 'no_recipients'
    | 'unreachable'
    | 'timed_out'
    | 'not_found'
    | 'version_conflict'
    | 'internal';

export interface EntryConnection {
    id: number;
    name: string;
    client: string;
    clientKey: ClientKey;
    liveness: Status;
    notificationsAllowed: boolean;
}

export interface EntryClaims {
    purpose: string | null;
    session: string | null;
}

export interface EntrySpace {
    id: number | null;
    name: string;
    deleted: boolean;
}

export interface NotificationSummary {
    message: string;
    hasDetails: boolean;
}

export interface NotificationDetail {
    message: string;
    details: string | null;
}

export interface InboxEntrySummary {
    id: number;
    connection: EntryConnection;
    capability: string | null;
    capabilityTitle: string | null;
    tool: string | null;
    toolTitle: string | null;
    status: EntryStatus;
    reason: EntryReason | null;
    startedAt: string;
    finishedAt: string | null;
    claims: EntryClaims;
    notification: NotificationSummary | null;
    space: EntrySpace | null;
}

export interface InboxEntryDetail {
    id: number;
    connection: EntryConnection;
    capability: string | null;
    capabilityTitle: string | null;
    tool: string | null;
    toolTitle: string | null;
    status: EntryStatus;
    reason: EntryReason | null;
    startedAt: string;
    finishedAt: string | null;
    claims: EntryClaims;
    notification: NotificationDetail | null;
    space: EntrySpace | null;
}

export interface InboxPageData {
    data: InboxEntrySummary[];
    next: number | null;
}

const dayMs = 86_400_000;
const hourMinute = new Intl.DateTimeFormat('en-GB', { hour: '2-digit', minute: '2-digit', hour12: false });
const monthDay = new Intl.DateTimeFormat('en-US', { month: 'short', day: 'numeric' });
const monthDayYear = new Intl.DateTimeFormat('en-US', { month: 'short', day: 'numeric', year: 'numeric' });

function startOfDay(date: Date) {
    return new Date(date.getFullYear(), date.getMonth(), date.getDate()).getTime();
}

function dayDiff(from: Date, to: Date) {
    return Math.round((startOfDay(to) - startOfDay(from)) / dayMs);
}

export function dayHeading(iso: string, now: Date) {
    const date = new Date(iso);
    const diff = dayDiff(date, now);
    if (diff === 0) return 'Today';
    if (diff === 1) return 'Yesterday';
    return date.getFullYear() === now.getFullYear() ? monthDay.format(date) : monthDayYear.format(date);
}

export function shortTime(iso: string, now: Date) {
    const date = new Date(iso);
    const seconds = Math.max(0, Math.floor((now.getTime() - date.getTime()) / 1000));
    if (dayDiff(date, now) === 0) {
        if (seconds < 45) return 'now';
        if (seconds < 3600) return `${Math.floor(seconds / 60)} min`;
        return hourMinute.format(date);
    }
    return hourMinute.format(date);
}

function detailTime(iso: string, now: Date) {
    const date = new Date(iso);
    const diff = dayDiff(date, now);
    const clock = hourMinute.format(date);
    if (diff === 0) return `Today at ${clock}`;
    if (diff === 1) return `Yesterday at ${clock}`;
    const label = date.getFullYear() === now.getFullYear() ? monthDay.format(date) : monthDayYear.format(date);
    return `${label} at ${clock}`;
}

export function shortReason(reason: EntryReason | null, isNotification = true) {
    switch (reason) {
        case 'not_granted':
            return isNotification ? 'Not allowed to notify you' : 'Not allowed';
        case 'denied_by_grant':
            return 'Blocked by permission';
        case 'module_off':
            return 'Turned off on this OS';
        case 'approval_unavailable':
            return 'Needs your approval';
        case 'connection_revoked':
            return 'Connection revoked';
        case 'connection_expired':
            return 'Connection expired';
        case 'client_blocked':
            return 'App not allowed';
        case 'no_recipients':
            return 'No phone has notifications on';
        case 'timed_out':
            return 'Delivery unconfirmed';
        case 'unreachable':
            return 'Couldn’t reach your phones';
        case 'not_configured':
            return 'Notifications not set up';
        case 'invalid_input':
            return 'OS couldn’t accept the request';
        case 'not_found':
            return 'Item not found';
        case 'version_conflict':
            return 'Changed before this ran';
        case 'internal':
            return 'Something went wrong';
        default:
            return null;
    }
}

const notificationCapability = 'notifications.send';

function statusLabelOf(status: EntryStatus, isNotification: boolean) {
    if (status === 'succeeded') return isNotification ? 'Sent' : 'Succeeded';
    if (status === 'in_progress') return isNotification ? 'Sending now' : 'In progress';
    if (status === 'refused') return 'Refused';
    if (status === 'interrupted') return 'Interrupted';
    return 'Failed';
}

export function rowHeadline(entry: InboxEntrySummary | InboxEntryDetail) {
    if (entry.notification) {
        return { text: entry.notification.message, authoredByOs: false };
    }
    if (entry.capability === null) {
        return { text: `${entry.connection.name} tried to reach OS`, authoredByOs: true };
    }
    if (entry.capability !== notificationCapability) {
        return { text: entry.toolTitle ?? entry.capabilityTitle ?? entry.tool ?? entry.capability, authoredByOs: true };
    }
    if (entry.reason === 'invalid_input') {
        return { text: 'A notification OS couldn’t accept', authoredByOs: true };
    }
    return { text: 'Notification attempt', authoredByOs: true };
}

function shownSpace(entry: InboxEntrySummary | InboxEntryDetail) {
    return entry.status === 'refused' ? null : entry.space;
}

export function EntryHeadline({ entry }: { entry: InboxEntrySummary | InboxEntryDetail }) {
    const headline = rowHeadline(entry);
    const space = shownSpace(entry);
    if (!space) return <>{headline.text}</>;
    return (
        <>
            <span className="text-neutral-900 dark:text-neutral-100">{headline.text}</span>
            <span className={muted}> in </span>
            {space.deleted ? (
                <span className={muted}>{space.name} (deleted)</span>
            ) : (
                <span className="font-semibold text-neutral-900 dark:text-neutral-100">{space.name}</span>
            )}
        </>
    );
}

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
                body: 'OS couldn’t find that item in the Space this connection named, so nothing changed.',
            };
        case 'version_conflict':
            return {
                title: 'Changed before this ran',
                body: 'The item changed after this connection last read it, so OS stopped to avoid overwriting newer edits.',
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

export function BellIcon({ allowed, className = '' }: { allowed: boolean; className?: string }) {
    if (allowed) {
        return (
            <svg
                aria-hidden="true"
                viewBox="0 0 20 20"
                className={`size-[18px] shrink-0 ${className}`}
                fill="none"
                stroke="currentColor"
                strokeWidth={1.6}
                strokeLinecap="round"
                strokeLinejoin="round"
            >
                <path d="M15 8.5a5 5 0 0 0-10 0c0 4-1.8 4.5-1.8 5.8h13.6c0-1.3-1.8-1.8-1.8-5.8Z" />
                <path d="M8 16.5a2.3 2.3 0 0 0 4 0" />
            </svg>
        );
    }
    return (
        <svg
            aria-hidden="true"
            viewBox="0 0 20 20"
            className={`size-[18px] shrink-0 ${className}`}
            fill="none"
            stroke="currentColor"
            strokeWidth={1.6}
            strokeLinecap="round"
            strokeLinejoin="round"
        >
            <path d="M7.1 4.4A5 5 0 0 1 15 8.5c0 1.8.4 3 .8 3.8M5 8.5c0 4-1.8 4.5-1.8 5.8h10.4" />
            <path d="M8 16.5a2.3 2.3 0 0 0 4 0" />
            <path d="M3 3l14 14" />
        </svg>
    );
}

function StatusIcon({ status }: { status: EntryStatus }) {
    if (status === 'in_progress') return <Spinner />;
    if (status === 'succeeded') {
        return (
            <svg
                aria-hidden="true"
                viewBox="0 0 16 16"
                className="size-3.5 shrink-0 text-[oklch(0.42_0.11_150)] dark:text-[oklch(0.85_0.12_150)]"
                fill="none"
                stroke="currentColor"
                strokeWidth={2}
                strokeLinecap="round"
                strokeLinejoin="round"
            >
                <path d="m3.2 8.5 3 3 6.5-7" />
            </svg>
        );
    }
    if (status === 'refused') {
        return (
            <svg
                aria-hidden="true"
                viewBox="0 0 16 16"
                className="size-3.5 shrink-0 text-danger dark:text-danger-dark"
                fill="none"
                stroke="currentColor"
                strokeWidth={1.7}
                strokeLinecap="round"
                strokeLinejoin="round"
            >
                <circle cx="8" cy="8" r="5.75" />
                <path d="m4.2 4.2 7.6 7.6" />
            </svg>
        );
    }
    return (
        <svg
            aria-hidden="true"
            viewBox="0 0 16 16"
            className={`size-3.5 shrink-0 ${status === 'interrupted' ? caution : 'text-danger dark:text-danger-dark'}`}
            fill="none"
            stroke="currentColor"
            strokeWidth={1.6}
            strokeLinecap="round"
            strokeLinejoin="round"
        >
            <path d="M7.13 2.5a1 1 0 0 1 1.74 0l5.5 9.75a1 1 0 0 1-.87 1.5H2.5a1 1 0 0 1-.87-1.5Z" />
            <path d="M8 6.25v3" />
            <circle cx="8" cy="11.4" r="0.4" fill="currentColor" />
        </svg>
    );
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

export function StatusLine({
    status,
    reason,
    capability = notificationCapability,
}: {
    status: EntryStatus;
    reason: EntryReason | null;
    capability?: string | null;
}) {
    const isNotification = capability === notificationCapability;
    const label = statusLabelOf(status, isNotification);
    const tone =
        status === 'succeeded' || status === 'in_progress'
            ? 'text-neutral-700 dark:text-neutral-300'
            : status === 'interrupted'
              ? `font-medium ${caution}`
              : 'font-medium text-danger dark:text-danger-dark';
    const why = status === 'refused' || status === 'failed' ? shortReason(reason, isNotification) : null;

    return (
        <span className="mt-1 flex flex-wrap items-center gap-x-1.5 gap-y-0.5 text-[13px] leading-[18px]">
            <StatusIcon status={status} />
            <span className={tone}>{label}</span>
            {why ? <span className={muted}>· {why}</span> : null}
        </span>
    );
}

export function InboxRow({
    entry,
    selected = false,
    now,
    onSelect,
}: {
    entry: InboxEntrySummary;
    selected?: boolean;
    now: Date;
    onSelect?: () => void;
}) {
    const headline = rowHeadline(entry);
    const content = (
        <>
            <ClientTile client={entry.connection.clientKey} quiet={entry.connection.liveness !== 'active'} />
            <span className="min-w-0 flex-1">
                <span className="flex items-baseline justify-between gap-2">
                    <span className={`truncate text-[13px] leading-[18px] ${muted}`}>{entry.connection.name}</span>
                    <time
                        dateTime={entry.startedAt}
                        className={`shrink-0 text-[12px] leading-[18px] tabular-nums ${muted}`}
                    >
                        {shortTime(entry.startedAt, now)}
                    </time>
                </span>
                <span
                    className={`mt-0.5 line-clamp-2 block text-[15px] leading-[20px] [overflow-wrap:anywhere] ${
                        headline.authoredByOs
                            ? shownSpace(entry)
                                ? 'text-neutral-900 dark:text-neutral-100'
                                : muted
                            : 'font-medium text-neutral-900 dark:text-neutral-100'
                    }`}
                >
                    <EntryHeadline entry={entry} />
                </span>
                <StatusLine status={entry.status} reason={entry.reason} capability={entry.capability} />
            </span>
            <ChevronRightIcon className="self-center tight:hidden" />
        </>
    );

    const rowClass = `${groupRowButton} ${insetDivider} flex items-start gap-3 px-4 py-3 not-first:before:left-[64px] tight:gap-2.5 tight:px-3 tight:not-first:before:left-3 ${
        selected ? 'bg-neutral-100 dark:bg-neutral-800/80' : ''
    }`;

    if (onSelect) {
        return (
            <Button
                onClick={onSelect}
                data-entry={entry.id}
                aria-current={selected ? 'true' : undefined}
                className={rowClass}
            >
                {content}
            </Button>
        );
    }

    return (
        <Button
            render={<ScreenLink href={`/inbox/${entry.id}`} screen="Inbox" change="enter" />}
            data-entry={entry.id}
            className={rowClass}
        >
            {content}
        </Button>
    );
}

type SaveState =
    | { kind: 'idle' }
    | { kind: 'saving'; target: boolean }
    | { kind: 'confirming' }
    | { kind: 'rejected'; message: string; target: boolean }
    | { kind: 'unconfirmed' };

function readAllowedFromProps(props: Record<string, unknown>, connectionId: number): boolean | undefined {
    const connections = props.connections as { id: number; notificationsAllowed: boolean }[] | undefined;
    const match = connections?.find((connection) => connection.id === connectionId);
    if (match) return match.notificationsAllowed;
    const selected = props.selectedEntry as { connection?: { id: number; notificationsAllowed: boolean } } | undefined;
    if (selected?.connection?.id === connectionId) return selected.connection.notificationsAllowed;
    return undefined;
}

export function NotificationPermissionControl({
    connectionId,
    connectionName,
    clientName,
    liveness,
    allowed,
    inlineNote,
}: {
    connectionId: number;
    connectionName: string;
    clientName: string;
    liveness: Status;
    allowed: boolean;
    inlineNote?: string;
}) {
    const [save, setSave] = useState<SaveState>({ kind: 'idle' });
    const ended = liveness === 'revoked' || liveness === 'ended';
    const busy = save.kind === 'saving' || save.kind === 'confirming';

    function confirmFromServer(target: boolean | null) {
        setSave({ kind: 'confirming' });
        router.reload({
            onSuccess: (page) => {
                router.flushAll();
                const fresh = readAllowedFromProps(page.props as Record<string, unknown>, connectionId);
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
            onHttpException: (response: { status: number }) => {
                if (response.status === 401 || response.status === 419) return true;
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
        const url = `/connections/${connectionId}/grants/notifications.send`;
        const options = {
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
            onHttpException: (response: { status: number }) => {
                if (response.status === 401 || response.status === 419) return true;
                confirmFromServer(nextAllowed);
                return false;
            },
            onNetworkError: () => {
                confirmFromServer(nextAllowed);
                return false;
            },
        };

        if (nextAllowed) {
            router.put(url, { mode: 'allow' }, options);
        } else {
            router.delete(url, options);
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

    const showActiveStyle = allowed && !ended && !busy && save.kind !== 'unconfirmed';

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
                    <BellIcon allowed={showActiveStyle} />
                </span>
                <div className="min-w-0 flex-1">
                    <p className="text-[16px] leading-[21px] font-medium">Send you notifications</p>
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
                        aria-label={`Allow ${connectionName} to send you notifications`}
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
                              ? `${connectionName} can send you notifications. It sees the tool the next time it refreshes its tool list.`
                              : `New connections start with this off. If you allow it, ${connectionName} sees the notification tool the next time it refreshes its tool list.`}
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
    onOpenConnection,
}: {
    entry: InboxEntryDetail;
    now: Date;
    refreshFailed?: boolean;
    onOpenConnection?: (connectionId: number) => void;
}) {
    const headline = rowHeadline(entry).text;
    const explanation = explanationFor(entry);
    const hasClaims = entry.claims.purpose !== null || entry.claims.session !== null;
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
