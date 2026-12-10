import { Button } from '@ui-sdk/react/button';
import type { ClientKey } from './clients';
import { clockTime, daysBetween, shortDate, type Now } from './clock';
import { sessionRefused, xsrfToken } from './csrf';
import { preloader } from './idle';
import {
    ChevronRightIcon,
    ClientTile,
    ScreenLink,
    Spinner,
    caution,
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
    | 'unknown_agent'
    | 'invalid_input'
    | 'not_configured'
    | 'no_recipients'
    | 'unreachable'
    | 'timed_out'
    | 'not_found'
    | 'version_conflict'
    | 'already_exists'
    | 'limit_reached'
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

export interface EntryAgent {
    name: string;
    standing: 'known' | 'deleted' | 'unknown';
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
    agent: EntryAgent | null;
    notification: NotificationSummary | null;
    space: EntrySpace | null;
    position: number;
    read: boolean;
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
    agent: EntryAgent | null;
    notification: NotificationDetail | null;
    space: EntrySpace | null;
    position: number;
    read: boolean;
}

export interface InboxPageData {
    data: InboxEntrySummary[];
    next: number | null;
    hasUnread: boolean;
}

export const loadEntryDetail = preloader(() => import('./inbox-detail'));

export function preloadEntryDetail() {
    void loadEntryDetail().catch(() => undefined);
}

export type ReadOutcome = 'read' | 'missing' | 'signed_out' | 'failed';

export async function sendRead(url: string, body: Record<string, number> = {}): Promise<ReadOutcome> {
    try {
        const response = await fetch(url, {
            method: 'POST',
            credentials: 'same-origin',
            cache: 'no-store',
            headers: {
                Accept: 'application/json',
                'Content-Type': 'application/json',
                'X-Requested-With': 'XMLHttpRequest',
                'X-XSRF-TOKEN': xsrfToken(),
            },
            body: JSON.stringify(body),
        });
        if (sessionRefused(response)) return 'signed_out';
        if (response.status === 404) return 'missing';
        return response.ok ? 'read' : 'failed';
    } catch {
        return 'failed';
    }
}

function UnreadDot() {
    return (
        <>
            <span
                aria-hidden="true"
                className="absolute top-[29px] left-[5px] size-2 rounded-full bg-[oklch(0.58_0.19_255)] tight:left-[3px] dark:bg-[oklch(0.7_0.16_255)]"
            />
            <span className="sr-only">Unread. </span>
        </>
    );
}

export function dayHeading(iso: string, now: Now) {
    const date = new Date(iso);
    const diff = daysBetween(date, now.at, now.zone);
    if (diff === 0) return 'Today';
    if (diff === 1) return 'Yesterday';
    return shortDate(date, now);
}

export function shortTime(iso: string, now: Now) {
    const date = new Date(iso);
    const seconds = Math.max(0, Math.floor((now.at.getTime() - date.getTime()) / 1000));
    if (daysBetween(date, now.at, now.zone) === 0) {
        if (seconds < 45) return 'now';
        if (seconds < 3600) return `${Math.floor(seconds / 60)} min`;
    }
    return clockTime(date, now.zone);
}

export function detailTime(iso: string, now: Now) {
    const date = new Date(iso);
    const diff = daysBetween(date, now.at, now.zone);
    const clock = clockTime(date, now.zone);
    if (diff === 0) return `Today at ${clock}`;
    if (diff === 1) return `Yesterday at ${clock}`;
    return `${shortDate(date, now)} at ${clock}`;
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
        case 'unknown_agent':
            return 'Unknown agent';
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
            return 'Version did not match';
        case 'already_exists':
            return 'Already exists';
        case 'limit_reached':
            return 'Limit reached';
        case 'internal':
            return 'Something went wrong';
        default:
            return null;
    }
}

export const notificationCapability = 'notifications.send';

export function statusLabelOf(status: EntryStatus, isNotification: boolean) {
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

export function agentLabel(agent: EntryAgent) {
    if (agent.standing === 'deleted') return `${agent.name} (deleted)`;
    if (agent.standing === 'unknown') return `${agent.name} (unknown)`;
    return agent.name;
}

export function Byline({ entry }: { entry: InboxEntrySummary | InboxEntryDetail }) {
    if (!entry.agent) return <>via {entry.connection.name}</>;
    return (
        <>
            {agentLabel(entry.agent)}
            <span className="sr-only"> (unverified)</span> · via {entry.connection.name}
        </>
    );
}

export function shownSpace(entry: InboxEntrySummary | InboxEntryDetail) {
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

export function StatusIcon({ status }: { status: EntryStatus }) {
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
    unread = !entry.read,
    selected = false,
    now,
    onSelect,
    onIntent,
}: {
    entry: InboxEntrySummary;
    unread?: boolean;
    selected?: boolean;
    now: Now;
    onSelect?: () => void;
    onIntent?: () => void;
}) {
    const headline = rowHeadline(entry);
    const content = (
        <>
            {unread ? <UnreadDot /> : null}
            <ClientTile client={entry.connection.clientKey} quiet={entry.connection.liveness !== 'active'} />
            <span className="min-w-0 flex-1">
                <span className="flex items-baseline justify-between gap-2">
                    <span className={`truncate text-[13px] leading-[18px] ${muted}`}>
                        <Byline entry={entry} />
                    </span>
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
                onPointerEnter={onIntent}
                onPointerDown={onIntent}
                onFocus={onIntent}
                data-entry={entry.id}
                data-unread={unread ? '' : undefined}
                aria-current={selected ? 'true' : undefined}
                className={rowClass}
            >
                {content}
            </Button>
        );
    }

    return (
        <Button
            render={
                <ScreenLink
                    href={`/inbox/${entry.id}`}
                    screen="Inbox"
                    change="enter"
                    onPointerEnter={preloadEntryDetail}
                    onPointerDown={preloadEntryDetail}
                    onFocus={preloadEntryDetail}
                />
            }
            data-entry={entry.id}
            data-unread={unread ? '' : undefined}
            className={rowClass}
        >
            {content}
        </Button>
    );
}
