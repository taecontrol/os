import { Button } from '@ui-sdk/react/button';
import type { ReactNode } from 'react';
import { BackButton, ChevronRightIcon, ScreenLink, card, focusRing, muted } from './ui';

export type TaskStatus = 'to_do' | 'in_progress' | 'waiting_on_you' | 'done' | 'dropped';
export type Placement = 'last' | 'this' | 'next' | 'closed';
export type TaskOwner = { kind: 'you' } | { kind: 'agent'; id: number; name: string; deleted: boolean };

export type Byline =
    | { kind: 'you' }
    | { kind: 'agent'; agent: string | null; agentDeleted: boolean; connection: string | null };

export interface Asked {
    id: number;
    body: string;
    by: Byline;
    askedAt: string;
}

export function authorName(by: Byline) {
    if (by.kind === 'you') return 'You';
    if (by.agent !== null) return by.agentDeleted ? `${by.agent} (deleted)` : by.agent;
    return by.connection ?? 'A removed connection';
}

export interface TaskSpace {
    id: number;
    name: string;
}

export interface ListedTask {
    id: number;
    title: string;
    outcome: string;
    space: TaskSpace;
    owner: TaskOwner;
    status: TaskStatus;
    placement: Placement;
    dueOn: string | null;
    closedAt: string | null;
    closedOn: string | null;
    closedIn: { startsOn: string; endsOn: string } | null;
    version: number;
    question: Asked | null;
    parent: { id: number; title: string } | null;
    progress: { done: number; open: number; total: number } | null;
}

export interface CycleView {
    startsOn: string;
    endsOn: string;
    today: string;
    day: number;
    days: number;
}

export type TasksView = 'this' | 'next' | 'history';

export const tasksMain =
    'px-[calc(var(--safe-left)+16px)] pt-[calc(var(--safe-top)+12px)] pb-[calc(var(--safe-bottom)+32px)] [view-transition-name:screen] md:px-7';

export const tasksColumn = 'mx-auto w-full max-w-[450px] md:max-w-[1040px]';

export const warmText = 'text-[#86521d] dark:text-[#eac18d]';
const warmTile = 'bg-[#f6ebdc] text-[#86521d] dark:bg-[#3a2e20] dark:text-[#eac18d]';
const goodTile = 'bg-[#eaf1eb] text-[#3f6653] dark:bg-[#253229] dark:text-[#afcfba]';
const softTile = 'bg-neutral-100 text-neutral-500 dark:bg-neutral-800 dark:text-neutral-400';
const softFill = 'bg-neutral-100 dark:bg-neutral-800';
export const hairline = 'border-black/[0.08] dark:border-white/[0.09]';

export const statusName: Record<TaskStatus, string> = {
    to_do: 'To do',
    in_progress: 'In progress',
    waiting_on_you: 'Waiting on you',
    done: 'Done',
    dropped: 'Dropped',
};

export function ownerName(owner: TaskOwner) {
    if (owner.kind === 'you') return 'You';
    return owner.deleted ? `${owner.name} (deleted)` : owner.name;
}

export function initials(name: string) {
    const words = name.split(/\s+/).filter(Boolean);
    if (words.length > 1) return ((words[0]?.[0] ?? '') + (words.at(-1)?.[0] ?? '')).toUpperCase();
    return name.slice(0, 2).toUpperCase();
}

export function ownerInitials(owner: TaskOwner) {
    return owner.kind === 'you' ? 'YO' : initials(owner.name);
}

const dayFormat = new Intl.DateTimeFormat('en-US', { weekday: 'short', timeZone: 'UTC' });
const longDayFormat = new Intl.DateTimeFormat('en-GB', {
    weekday: 'long',
    day: 'numeric',
    month: 'long',
    timeZone: 'UTC',
});
const shortDayFormat = new Intl.DateTimeFormat('en-GB', {
    weekday: 'short',
    day: 'numeric',
    month: 'short',
    timeZone: 'UTC',
});
const rangeFormat = new Intl.DateTimeFormat('en-US', { month: 'short', day: 'numeric', timeZone: 'UTC' });
const dayMs = 86_400_000;

function civil(date: string) {
    return new Date(`${date}T00:00:00Z`);
}

export function weekday(date: string) {
    return dayFormat.format(civil(date));
}

export function dayOfMonth(date: string) {
    return civil(date).getUTCDate();
}

export function longDay(date: string) {
    return longDayFormat.format(civil(date));
}

export function shortDay(date: string) {
    return shortDayFormat.format(civil(date));
}

export function cycleRange(startsOn: string, endsOn: string) {
    const start = civil(startsOn);
    const end = civil(endsOn);
    if (start.getUTCMonth() === end.getUTCMonth()) {
        return `${rangeFormat.format(start)} – ${end.getUTCDate()}`;
    }
    return `${rangeFormat.format(start)} – ${rangeFormat.format(end)}`;
}

export function daysFrom(from: string, to: string) {
    return Math.round((civil(to).getTime() - civil(from).getTime()) / dayMs);
}

export function shiftDays(date: string, days: number) {
    return new Date(civil(date).getTime() + days * dayMs).toISOString().slice(0, 10);
}

export function dueWord(dueOn: string, today: string) {
    const days = daysFrom(today, dueOn);
    if (days < 0) return `was due ${weekday(dueOn)}`;
    if (days === 0) return 'due today';
    if (days === 1) return 'due tomorrow';
    if (days < 7) return `due ${weekday(dueOn)}`;
    return `due ${rangeFormat.format(civil(dueOn))}`;
}

export function plural(count: number, word: string) {
    return `${count} ${word}${count === 1 ? '' : 's'}`;
}

const numberWords = ['No', 'One', 'Two', 'Three', 'Four', 'Five', 'Six', 'Seven', 'Eight', 'Nine'];

export function countWord(count: number) {
    return numberWords[count] ?? String(count);
}

const paths = {
    cycle: 'M4 6h16v15H4z M8 3v6m8-6v6M4 11h16',
    next: 'M4 6h16v15H4z M8 3v6m8-6v6 M9 15h6m-2-2 2 2-2 2',
    history: 'M3 7h18v4H3z M5 11v9h14v-9 M10 15h4',
    ask: 'M4 4h16v15H8l-4 3z M10 9.2a2 2 0 1 1 3 1.7c-.6.4-1 .8-1 1.6 M12 15.4h.01',
    mine: 'M20 12a8 8 0 1 1-16 0 8 8 0 0 1 16 0',
    left: 'M4 12a8 8 0 1 0 2.4-5.7 M4 4v5h5 M12 8v4l3 2',
    move: 'M3 14h4l3-8 4 12 3-7h4',
    check: 'm4 12 5 5L20 6',
    x: 'M6 6l12 12M18 6 6 18',
    out: 'M12 5h7v7 M19 5 7 17',
    search: 'M17 11a6 6 0 1 1-12 0 6 6 0 0 1 12 0 M20 20l-4.5-4.5',
    talk: 'M4 4h16v15H8l-4 3z M8 9h8m-8 4h5',
    down: 'm5 9 7 7 7-7',
    up: 'm5 15 7-7 7 7',
} as const;

export type IconName = keyof typeof paths;

export function TaskIcon({ name, className = 'size-[19px]' }: { name: IconName; className?: string }) {
    return (
        <svg
            aria-hidden="true"
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            strokeWidth="1.65"
            strokeLinecap="round"
            strokeLinejoin="round"
            className={`shrink-0 ${className}`}
        >
            <path d={paths[name]} />
        </svg>
    );
}

export type Tone = 'soft' | 'warm' | 'good';

export function Tile({ icon, tone = 'soft' }: { icon: IconName; tone?: Tone }) {
    const toneClass = tone === 'warm' ? warmTile : tone === 'good' ? goodTile : softTile;
    return (
        <span className={`grid size-[34px] shrink-0 place-items-center rounded-lg ${toneClass}`}>
            <TaskIcon name={icon} />
        </span>
    );
}

export function Mono({ text }: { text: string }) {
    return (
        <span
            aria-hidden="true"
            className="grid size-[29px] shrink-0 place-items-center rounded-[7px] bg-neutral-100 text-[10px] font-semibold tracking-[0.02em] ring-1 ring-black/[0.08] ring-inset dark:bg-neutral-800 dark:ring-white/[0.09]"
        >
            {text}
        </span>
    );
}

export function DateBox({ date }: { date: string }) {
    return (
        <span className={`w-[35px] shrink-0 rounded-[7px] py-[5px] text-center leading-none ${softFill}`}>
            <small className={`mb-[3px] block text-[9px] font-semibold uppercase ${muted}`}>{weekday(date)}</small>
            <b className="text-[16px]">{dayOfMonth(date)}</b>
        </span>
    );
}

export function Label({ children, aside, warm }: { children: ReactNode; aside?: ReactNode; warm?: boolean }) {
    return (
        <h2
            className={`mx-px mb-[7px] flex items-center gap-2 text-[12px] font-semibold tracking-[0.07em] uppercase md:mb-[9px] ${muted}`}
        >
            {warm ? (
                <i className="inline-block size-[7px] shrink-0 rounded-full bg-[#86521d] dark:bg-[#eac18d]" />
            ) : null}
            {children}
            {aside ? (
                <span className="ml-auto text-[12px] font-normal tracking-normal normal-case tabular-nums">
                    {aside}
                </span>
            ) : null}
        </h2>
    );
}

export function Section({
    title,
    aside,
    warm,
    children,
}: {
    title: string;
    aside?: ReactNode;
    warm?: boolean;
    children: ReactNode;
}) {
    return (
        <section aria-label={title} className="mb-[22px] md:mb-[26px]">
            <Label aside={aside} warm={warm}>
                {title}
            </Label>
            <div className={`overflow-hidden ${card}`}>{children}</div>
        </section>
    );
}

export const insetFocus =
    'outline-none focus-visible:outline-2 focus-visible:outline-solid focus-visible:-outline-offset-2 focus-visible:outline-neutral-500 dark:focus-visible:outline-neutral-400';
export const rowBase = `flex w-full items-center gap-3 px-3 py-3 text-left md:px-[15px] md:py-[14px] ${insetFocus}`;
export const rowHover =
    'hover:bg-neutral-50 active:bg-neutral-100 dark:hover:bg-neutral-800/60 dark:active:bg-neutral-800';
export const itemDivider = `border-t first:border-t-0 ${hairline}`;

export function RowText({
    type,
    title,
    meta,
    warm,
}: {
    type?: string;
    title: string;
    meta: ReactNode;
    warm?: boolean;
}) {
    return (
        <span className="min-w-0 flex-1">
            {type ? (
                <span
                    className={`mb-[3px] block text-[11px] font-semibold tracking-[0.07em] uppercase ${warm ? warmText : muted}`}
                >
                    {type}
                </span>
            ) : null}
            <strong className="line-clamp-2 block text-[15px] leading-[1.35] font-[610] tracking-[-0.012em] [overflow-wrap:anywhere]">
                {title}
            </strong>
            <span className={`mt-0.5 block text-[13px] leading-[1.4] [overflow-wrap:anywhere] ${muted}`}>{meta}</span>
        </span>
    );
}

export function taskHref(task: { id: number }) {
    return `/tasks/${task.id}`;
}

export function TaskLink({
    task,
    children,
    className,
}: {
    task: { id: number };
    children: ReactNode;
    className: string;
}) {
    return (
        <Button render={<ScreenLink href={taskHref(task)} screen="Tasks/Show" change="enter" />} className={className}>
            {children}
            <ChevronRightIcon />
        </Button>
    );
}

export function viewHref(view: TasksView) {
    return view === 'this' ? '/tasks' : `/tasks?view=${view}`;
}

const tabs: [TasksView, string, IconName][] = [
    ['this', 'This cycle', 'cycle'],
    ['next', 'Next cycle', 'next'],
    ['history', 'History', 'history'],
];

export function TasksTabs({ active }: { active: TasksView }) {
    return (
        <nav
            aria-label="Tasks"
            className={`flex justify-between gap-0 border-b md:justify-start md:gap-[27px] ${hairline}`}
        >
            {tabs.map(([view, label, icon]) => (
                <Button
                    key={view}
                    render={<ScreenLink href={viewHref(view)} screen="Tasks/Index" change="swap" replace />}
                    aria-current={active === view ? 'page' : undefined}
                    className={`relative flex min-h-11 items-center gap-2 px-[5px] text-[14px] font-[550] outline-none md:px-0 ${focusRing} ${
                        active === view
                            ? 'text-neutral-900 after:absolute after:inset-x-0 after:-bottom-px after:h-0.5 after:bg-neutral-900 dark:text-neutral-100 dark:after:bg-neutral-100'
                            : `${muted} hover:text-neutral-700 dark:hover:text-neutral-200`
                    }`}
                >
                    <TaskIcon name={icon} className="size-[15px]" />
                    {label}
                </Button>
            ))}
        </nav>
    );
}

export function TasksHeader({ cycle }: { cycle?: CycleView }) {
    return (
        <div className="flex h-11 items-center justify-between gap-3">
            <BackButton label="OS" href="/" screen="Home" />
            {cycle ? (
                <span className={`text-[12px] whitespace-nowrap tabular-nums ${muted}`}>
                    Day {cycle.day + 1} of {cycle.days + 1}
                </span>
            ) : null}
        </div>
    );
}

export function Hero({ eyebrow, title, subtitle }: { eyebrow: string; title: string; subtitle?: string }) {
    return (
        <div className="pt-4 pb-4 md:pt-6 md:pb-[22px]">
            <p className={`mb-2 text-[12px] font-semibold tracking-[0.07em] uppercase ${muted}`}>{eyebrow}</p>
            <h1
                tabIndex={-1}
                className="text-[32px] leading-[1.13] font-[730] tracking-[-0.045em] text-balance outline-none md:text-[34px]"
            >
                {title}
            </h1>
            {subtitle ? <p className={`mt-[7px] text-[15px] leading-[1.44] ${muted}`}>{subtitle}</p> : null}
        </div>
    );
}
