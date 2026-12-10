import { Link, type InertiaLinkProps } from '@inertiajs/react';
import { Button } from '@ui-sdk/react/button';
import { SwitchThumb } from '@ui-sdk/react/switch';
import { useEffect, useState, type ReactNode } from 'react';
import { clients, type ClientKey } from './clients';
import { moveName } from './list-motion';
import { screenChange, type ScreenChange } from './motion';
import { prefetchCache, prefetchScreen, resolveScreenWhenIdle } from './prefetch';

export type Status = 'active' | 'blocked' | 'revoked' | 'ended';

export const focusRing =
    'outline-none focus-visible:outline-2 focus-visible:outline-solid focus-visible:outline-offset-2 focus-visible:outline-neutral-900 dark:focus-visible:outline-neutral-100';

export const pressable = 'transition-[transform,opacity] duration-150 active:scale-[0.985]';

export const insetDivider =
    'relative not-first:before:pointer-events-none not-first:before:absolute not-first:before:top-0 not-first:before:right-0 not-first:before:h-px not-first:before:bg-neutral-200 dark:not-first:before:bg-neutral-800';

export const muted = 'text-neutral-500 dark:text-neutral-400';

export const caution = 'text-[oklch(0.5_0.12_60)] dark:text-[oklch(0.82_0.12_75)]';

export const card = 'rounded-[10px] bg-white ring-1 ring-black/[0.07] dark:bg-neutral-900 dark:ring-white/[0.07]';

export const secondaryButton = `flex h-11 w-full items-center justify-center rounded-lg bg-white text-[16px] font-semibold text-neutral-900 ring-1 ring-black/[0.09] select-none hover:bg-neutral-100 active:bg-neutral-200 dark:bg-neutral-900 dark:text-neutral-100 dark:ring-white/[0.1] dark:hover:bg-neutral-800 dark:active:bg-neutral-700 ${pressable} ${focusRing}`;

export const primaryButton = `flex h-11 w-full items-center justify-center gap-2 rounded-lg bg-neutral-900 text-[16px] font-semibold text-white select-none hover:bg-neutral-800 active:bg-neutral-700 data-busy:bg-neutral-700 dark:bg-neutral-100 dark:text-neutral-900 dark:hover:bg-white dark:active:bg-neutral-300 dark:data-busy:bg-neutral-300 ${pressable} ${focusRing}`;

export const quietButton = `flex h-11 w-full items-center justify-center rounded-lg text-[16px] font-semibold text-neutral-900 select-none hover:bg-neutral-200/60 active:bg-neutral-200 dark:text-neutral-100 dark:hover:bg-neutral-800 dark:active:bg-neutral-700 ${pressable} ${focusRing}`;

export const groupRowButton =
    'w-full text-left outline-none transition-colors duration-150 hover:bg-neutral-50 focus-visible:shadow-[inset_0_0_0_2px_var(--color-neutral-500)] active:bg-neutral-100 dark:hover:bg-neutral-800/60 dark:focus-visible:shadow-[inset_0_0_0_2px_var(--color-neutral-400)] dark:active:bg-neutral-800';

export function ClientTile({ client, size = 36, quiet }: { client: ClientKey; size?: number; quiet?: boolean }) {
    const meta = clients[client];
    return (
        <span
            aria-hidden="true"
            style={{
                width: size,
                height: size,
                fontSize: Math.round(size * 0.36),
                borderRadius: Math.round(size * 0.24),
            }}
            className={`grid shrink-0 place-items-center font-semibold tracking-[-0.02em] transition-colors duration-200 ${quiet ? 'bg-neutral-200 text-neutral-400 dark:bg-neutral-800 dark:text-neutral-500' : meta.tint}`}
        >
            {meta.monogram}
        </span>
    );
}

export function OsMark({ size = 36 }: { size?: number }) {
    return (
        <span
            aria-hidden="true"
            style={{
                width: size,
                height: size,
                fontSize: Math.round(size * 0.36),
                borderRadius: Math.round(size * 0.24),
            }}
            className="grid shrink-0 place-items-center bg-neutral-900 font-semibold tracking-[-0.02em] text-white dark:bg-neutral-800 dark:text-neutral-100 dark:shadow-[inset_0_0_0_1px_oklch(1_0_0/0.08)]"
        >
            OS
        </span>
    );
}

export function Page({ name, top, children }: { name: string; top?: ReactNode; children: ReactNode }) {
    return (
        <main
            data-screen={name}
            className="px-[calc(var(--safe-left)+16px)] pt-[calc(var(--safe-top)+12px)] pb-[calc(var(--safe-bottom)+32px)] [view-transition-name:screen] roomy:pt-[max(7vh,32px)]"
        >
            <div className="mx-auto w-full max-w-[420px] roomy:max-w-[480px]">
                {top ?? <div className="h-2" />}
                {children}
            </div>
        </main>
    );
}

export function LargeTitle({ children }: { children: ReactNode }) {
    return (
        <h1
            tabIndex={-1}
            className="text-[clamp(26px,9vw,34px)] leading-[1.2] font-bold tracking-[-0.02em] outline-none"
        >
            {children}
        </h1>
    );
}

export function SectionLabel({ children, aside, move }: { children: ReactNode; aside?: ReactNode; move?: string }) {
    return (
        <div
            data-move={move ? '' : undefined}
            style={move ? moveName(move) : undefined}
            className="mt-7 mb-1.5 flex items-baseline justify-between gap-3 px-4"
        >
            <h2 className={`text-[13px] leading-[18px] font-medium tracking-[0.01em] uppercase ${muted}`}>
                {children}
            </h2>
            {aside}
        </div>
    );
}

export function GroupNote({ children, move }: { children: ReactNode; move?: string }) {
    return (
        <p
            data-move={move ? '' : undefined}
            style={move ? moveName(move) : undefined}
            className={`mt-1.5 px-4 text-[13px] leading-[18px] text-pretty ${muted}`}
        >
            {children}
        </p>
    );
}

export function ScreenLink({
    href,
    screen,
    change,
    onPointerEnter,
    onPointerDown,
    onFocus,
    ...props
}: Omit<InertiaLinkProps, 'href' | 'prefetch' | 'viewTransition' | 'cacheFor'> & {
    href: string;
    screen: string;
    change: ScreenChange;
}) {
    useEffect(() => resolveScreenWhenIdle(screen), [screen]);
    const intent = () => prefetchScreen(href, screen);
    return (
        <Link
            {...props}
            href={href}
            prefetch
            cacheFor={prefetchCache.cacheFor}
            viewTransition={screenChange(change)}
            onPointerEnter={(event) => {
                onPointerEnter?.(event);
                intent();
            }}
            onPointerDown={(event) => {
                onPointerDown?.(event);
                intent();
            }}
            onFocus={(event) => {
                onFocus?.(event);
                intent();
            }}
        />
    );
}

export function BackButton({ label, href, screen }: { label: string; href: string; screen: string }) {
    return (
        <Button
            render={<ScreenLink href={href} screen={screen} change="leave" />}
            className={`-ml-2 flex h-11 max-w-full min-w-0 items-center gap-0.5 rounded-lg pr-2 text-[17px] text-neutral-600 hover:text-neutral-900 dark:text-neutral-300 dark:hover:text-white ${focusRing}`}
        >
            <ChevronLeftIcon />
            <span className="truncate">{label}</span>
        </Button>
    );
}

export function Fade({
    on,
    tag: Tag = 'span',
    className = '',
    children,
}: {
    on: string;
    tag?: 'span' | 'div';
    className?: string;
    children: ReactNode;
}) {
    const [first] = useState(on);
    const [changed, setChanged] = useState(false);
    if (on !== first && !changed) setChanged(true);
    return (
        <Tag key={on} className={`${changed ? 'animate-fade-in' : ''} ${className}`}>
            {children}
        </Tag>
    );
}

const pillWords: Record<Status, string> = {
    active: 'Active',
    blocked: 'Blocked',
    revoked: 'Revoked',
    ended: 'Expired',
};

const pillTone: Record<Status, string> = {
    active: 'bg-[oklch(0.95_0.05_150)] text-[oklch(0.42_0.11_150)] dark:bg-[oklch(0.3_0.06_150)] dark:text-[oklch(0.85_0.12_150)]',
    blocked:
        'bg-[oklch(0.95_0.06_85)] text-[oklch(0.42_0.09_70)] dark:bg-[oklch(0.3_0.05_80)] dark:text-[oklch(0.88_0.1_85)]',
    revoked: 'bg-neutral-200 text-neutral-600 dark:bg-neutral-800 dark:text-neutral-400',
    ended: 'bg-neutral-200 text-neutral-600 dark:bg-neutral-800 dark:text-neutral-400',
};

export function StatusPill({ status }: { status: Status }) {
    return (
        <span
            className={`inline-flex h-[22px] items-center gap-1.5 rounded-full px-2 text-[13px] font-medium transition-colors duration-200 ${pillTone[status]}`}
        >
            {status === 'active' ? (
                <span className="size-1.5 rounded-full bg-current" />
            ) : (
                <span className="h-px w-2 bg-current" />
            )}
            <Fade on={status}>{pillWords[status]}</Fade>
        </span>
    );
}

export function Notice({
    children,
    tone = 'banner',
    announce = false,
}: {
    children: ReactNode;
    tone?: 'banner' | 'quiet';
    announce?: boolean;
}) {
    return (
        <div
            role={announce ? 'alert' : 'note'}
            className={`flex gap-2.5 rounded-[10px] px-3.5 py-3 text-[14px] leading-[19px] ${
                tone === 'banner'
                    ? 'bg-[oklch(0.96_0.05_85)] text-[oklch(0.38_0.08_70)] ring-1 ring-[oklch(0.85_0.1_85)] dark:bg-[oklch(0.27_0.05_80)] dark:text-[oklch(0.9_0.09_85)] dark:ring-[oklch(0.45_0.08_80)]'
                    : 'bg-[oklch(0.97_0.035_85)] text-[oklch(0.4_0.08_70)] dark:bg-[oklch(0.25_0.04_80)] dark:text-[oklch(0.88_0.08_85)]'
            }`}
        >
            <WarningIcon />
            <p className="min-w-0 text-pretty">{children}</p>
        </div>
    );
}

type CopyResult = 'copied' | 'failed';

const copyResultShownFor: Record<CopyResult, number> = { copied: 1600, failed: 4000 };

async function copyToClipboard(text: string): Promise<CopyResult> {
    try {
        await navigator.clipboard.writeText(text);
        return 'copied';
    } catch {
        return 'failed';
    }
}

export function CopyButton({ text, label = 'Copy', compact }: { text: string; label?: string; compact?: boolean }) {
    const [result, setResult] = useState<CopyResult | null>(null);
    return (
        <Button
            onClick={() => {
                void copyToClipboard(text).then((outcome) => {
                    setResult(outcome);
                    window.setTimeout(() => setResult(null), copyResultShownFor[outcome]);
                });
            }}
            aria-label={
                result === 'copied'
                    ? 'Copied'
                    : result === 'failed'
                      ? 'Couldn’t copy. Select the text and copy it yourself.'
                      : `${label} ${text}`
            }
            className={`flex shrink-0 items-center justify-center gap-1.5 rounded-lg text-[15px] font-semibold ring-1 ring-black/[0.09] transition-colors duration-150 hover:bg-neutral-100 active:bg-neutral-200 dark:ring-white/[0.1] dark:hover:bg-neutral-800 ${compact ? 'size-9' : 'h-9 min-w-[86px] px-3'} ${result === 'failed' ? caution : 'text-neutral-900 dark:text-neutral-100'} ${focusRing}`}
        >
            <Fade on={result ?? 'ready'} className="flex items-center gap-1.5">
                {result === 'copied' ? <CheckIcon /> : result === 'failed' ? <WarningIcon /> : <CopyIcon />}
                {compact ? null : result === 'copied' ? 'Copied' : result === 'failed' ? 'Select to copy' : label}
            </Fade>
        </Button>
    );
}

export function CodeLine({ text }: { text: string }) {
    return (
        <div className="mt-2 flex flex-wrap items-center justify-end gap-2 rounded-lg bg-neutral-100 py-1.5 pr-1.5 pl-3 dark:bg-neutral-800/70">
            <code className="min-w-0 flex-1 basis-[130px] font-mono text-[13px] leading-[18px] [overflow-wrap:anywhere]">
                {text}
            </code>
            <CopyButton text={text} compact />
        </div>
    );
}

function Icon({
    size = 'size-5',
    box = 20,
    width = 1.6,
    children,
}: {
    size?: string;
    box?: number;
    width?: number;
    children: ReactNode;
}) {
    return (
        <svg
            aria-hidden="true"
            viewBox={`0 0 ${box} ${box}`}
            className={`shrink-0 ${size}`}
            fill="none"
            stroke="currentColor"
            strokeWidth={width}
            strokeLinecap="round"
            strokeLinejoin="round"
        >
            {children}
        </svg>
    );
}

export function ChevronRightIcon({ className = '' }: { className?: string }) {
    return (
        <Icon box={16} width={2} size={`size-4 text-neutral-400 dark:text-neutral-500 ${className}`}>
            <path d="m6 3.5 4.5 4.5L6 12.5" />
        </Icon>
    );
}

export function ChevronLeftIcon() {
    return (
        <Icon width={2} size="size-6">
            <path d="m12.5 4.5-5.5 5.5 5.5 5.5" />
        </Icon>
    );
}

export function ChevronDownIcon() {
    return (
        <span data-chevron="" className="flex">
            <Icon box={16} width={2} size="size-4 text-neutral-400 dark:text-neutral-500">
                <path d="m4 6 4 4 4-4" />
            </Icon>
        </span>
    );
}

export function CheckIcon() {
    return (
        <Icon box={16} width={2} size="size-4">
            <path d="m3.5 8.5 3 3 6-7" />
        </Icon>
    );
}

export function CopyIcon() {
    return (
        <Icon box={16} width={1.5} size="size-4">
            <rect x="5.25" y="5.25" width="8" height="8" rx="1.75" />
            <path d="M10.75 5.25V4a1.75 1.75 0 0 0-1.75-1.75H4A1.75 1.75 0 0 0 2.25 4v5c0 .97.78 1.75 1.75 1.75h1.25" />
        </Icon>
    );
}

export function WarningIcon() {
    return (
        <Icon box={16} size="mt-0.5 size-4">
            <path d="M7.13 2.5a1 1 0 0 1 1.74 0l5.5 9.75a1 1 0 0 1-.87 1.5H2.5a1 1 0 0 1-.87-1.5Z" />
            <path d="M8 6.25v3" />
            <circle cx="8" cy="11.4" r="0.4" fill="currentColor" />
        </Icon>
    );
}

export function PlusIcon() {
    return (
        <Icon width={2} size="size-[18px]">
            <path d="M10 4.5v11M4.5 10h11" />
        </Icon>
    );
}

export function PersonIcon() {
    return (
        <Icon>
            <circle cx="10" cy="7" r="3.25" />
            <path d="M3.75 16.5a6.25 6.25 0 0 1 12.5 0" />
        </Icon>
    );
}

export function ReturnIcon() {
    return (
        <Icon>
            <path d="M8 6.5 4.5 10 8 13.5" />
            <path d="M4.5 10h7.25a3.75 3.75 0 0 0 0-7.5H10" />
        </Icon>
    );
}

export function LockIcon() {
    return (
        <Icon>
            <rect x="4.25" y="8.75" width="11.5" height="8" rx="2" />
            <path d="M6.75 8.75V6.5a3.25 3.25 0 0 1 6.5 0v2.25" />
        </Icon>
    );
}

export function SwitchTrack() {
    return (
        <span className="flex h-[28px] w-[46px] items-center rounded-full bg-[#898989] p-[3px] transition-colors duration-200 group-aria-checked:bg-[#187848] dark:bg-[#636363] dark:group-aria-checked:bg-[#258c56]">
            <SwitchThumb className="size-[22px] rounded-full bg-white shadow-[0_1px_3px_#0003] transition-transform duration-200 group-aria-checked:translate-x-[18px]" />
        </span>
    );
}

export function Spinner() {
    return (
        <svg aria-hidden="true" viewBox="0 0 16 16" className="size-4 animate-spin">
            <circle cx="8" cy="8" r="6.5" fill="none" stroke="currentColor" strokeOpacity="0.3" strokeWidth="2" />
            <path
                d="M8 1.5a6.5 6.5 0 0 1 6.5 6.5"
                fill="none"
                stroke="currentColor"
                strokeWidth="2"
                strokeLinecap="round"
            />
        </svg>
    );
}
