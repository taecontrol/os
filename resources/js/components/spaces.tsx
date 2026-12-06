import { router } from '@inertiajs/react';
import {
    AlertDialog,
    AlertDialogBackdrop,
    AlertDialogClose,
    AlertDialogContent,
    AlertDialogDescription,
    AlertDialogTitle,
} from '@ui-sdk/react/alert-dialog';
import { Button } from '@ui-sdk/react/button';
import { Dialog, DialogBackdrop, DialogClose, DialogContent, DialogTitle } from '@ui-sdk/react/dialog';
import { Field, FieldDescription, FieldError, FieldLabel } from '@ui-sdk/react/field';
import { Input } from '@ui-sdk/react/input';
import { Switch, SwitchThumb } from '@ui-sdk/react/switch';
import { useEffect, useMemo, useRef, useState, type FormEvent, type ReactNode } from 'react';
import type { ClientKey } from './clients';
import { useMedia } from './list-motion';
import {
    ChevronLeftIcon,
    ChevronRightIcon,
    ClientTile,
    LockIcon,
    Notice,
    PlusIcon,
    Spinner,
    card,
    focusRing,
    groupRowButton,
    insetDivider,
    muted,
    primaryButton,
    quietButton,
    type Status,
} from './ui';

export interface SpaceListing {
    id: number;
    name: string;
}

export interface SpaceGrantRow {
    connectionId: number;
    spaceId: number;
    capability: string;
    mode: 'allow' | 'ask' | 'deny';
}

export interface SpaceCapability {
    key: string;
    title: string;
    on: boolean;
}

export interface SpaceAccess {
    connectionId: number;
    spaces: SpaceListing[];
    grants: SpaceGrantRow[];
    capabilities: SpaceCapability[];
}

export interface Holder {
    id: number;
    name: string;
    client: string;
    clientKey: ClientKey;
    liveness: Status;
}

export interface SpacesSummary {
    total: number;
    open: number;
    paused: boolean;
}

export const nameLimit = 64;
const counterFrom = 48;
const couldNotSave = 'Couldn’t save this change. Try again.';
const pausedNote = 'Spaces are paused on this OS. Your Spaces and permissions are kept.';

class MissingSpaceError extends Error {
    constructor() {
        super('This Space was deleted.');
    }
}

export function isMissingSpaceError(error: unknown) {
    return error instanceof MissingSpaceError;
}

export function hasEnded(liveness: Status) {
    return liveness === 'revoked' || liveness === 'ended';
}

function reaching(grant: SpaceGrantRow) {
    return grant.mode === 'allow' || grant.mode === 'ask';
}

export interface SpaceGrantIndex {
    keys: (connectionId: number, spaceId: number) => string[];
    holders: (spaceId: number) => Holder[];
    isOpen: (spaceId: number) => boolean;
}

export function indexSpaceGrants(
    grants: SpaceGrantRow[],
    connections: Holder[],
    capabilities: SpaceCapability[],
): SpaceGrantIndex {
    const byPair = new Map<string, string[]>();
    const spacesByConnection = new Map<number, Set<number>>();
    const openSpaces = new Set<number>();
    const on = new Set(capabilities.filter((capability) => capability.on).map((capability) => capability.key));
    const activeIds = new Set(
        connections.filter((connection) => connection.liveness === 'active').map((connection) => connection.id),
    );

    for (const grant of grants) {
        if (!reaching(grant)) continue;
        const pairKey = `${grant.connectionId}:${grant.spaceId}`;
        const list = byPair.get(pairKey);
        if (list) list.push(grant.capability);
        else byPair.set(pairKey, [grant.capability]);

        let connectionSpaces = spacesByConnection.get(grant.connectionId);
        if (!connectionSpaces) {
            connectionSpaces = new Set();
            spacesByConnection.set(grant.connectionId, connectionSpaces);
        }
        connectionSpaces.add(grant.spaceId);

        if (activeIds.has(grant.connectionId) && on.has(grant.capability)) {
            openSpaces.add(grant.spaceId);
        }
    }

    const holdersBySpace = new Map<number, Holder[]>();
    for (const connection of connections) {
        if (hasEnded(connection.liveness)) continue;
        const spaceIds = spacesByConnection.get(connection.id);
        if (!spaceIds) continue;
        for (const spaceId of spaceIds) {
            const list = holdersBySpace.get(spaceId);
            if (list) list.push(connection);
            else holdersBySpace.set(spaceId, [connection]);
        }
    }

    return {
        keys: (connectionId, spaceId) => byPair.get(`${connectionId}:${spaceId}`) ?? [],
        holders: (spaceId) => holdersBySpace.get(spaceId) ?? [],
        isOpen: (spaceId) => openSpaces.has(spaceId),
    };
}

function accessLabel(keys: string[], capabilities: SpaceCapability[]) {
    const held = capabilities.filter((capability) => keys.includes(capability.key));
    if (capabilities.length > 1 && held.length === capabilities.length) return 'Full access';
    if (held.length === 1) return held[0].title;
    return `${held.length} of ${capabilities.length}`;
}

export function allPaused(capabilities: SpaceCapability[]) {
    return capabilities.length > 0 && capabilities.every((capability) => !capability.on);
}

function xsrfToken() {
    const cookie = document.cookie.split('; ').find((entry) => entry.startsWith('XSRF-TOKEN='));
    return cookie ? decodeURIComponent(cookie.slice('XSRF-TOKEN='.length)) : '';
}

type JsonOutcome<T = unknown> =
    | { kind: 'ok'; data: T | null }
    | { kind: 'missing' }
    | { kind: 'paused' }
    | { kind: 'validation'; message: string }
    | { kind: 'auth' }
    | { kind: 'ambiguous' };

function firstValidationMessage(payload: unknown): string {
    if (typeof payload !== 'object' || payload === null) return couldNotSave;
    const record = payload as { errors?: Record<string, unknown>; message?: unknown };
    const errors = record.errors;
    if (errors && typeof errors === 'object') {
        for (const key of ['name', 'mode']) {
            const value = errors[key];
            if (typeof value === 'string' && value) return value;
            if (Array.isArray(value) && typeof value[0] === 'string' && value[0]) return value[0];
        }
    }
    if (typeof record.message === 'string' && record.message) return record.message;
    return couldNotSave;
}

async function sendJson<T = unknown>(
    method: 'POST' | 'PUT' | 'DELETE',
    url: string,
    body?: Record<string, string>,
): Promise<JsonOutcome<T>> {
    try {
        const response = await fetch(url, {
            method,
            credentials: 'same-origin',
            cache: 'no-store',
            headers: {
                Accept: 'application/json',
                'Content-Type': 'application/json',
                'X-Requested-With': 'XMLHttpRequest',
                'X-XSRF-TOKEN': xsrfToken(),
            },
            body: body ? JSON.stringify(body) : undefined,
        });
        if (response.status === 401 || response.status === 419) return { kind: 'auth' };
        if (response.status === 404) return { kind: 'missing' };
        if (response.status === 409) return { kind: 'paused' };
        if (response.status === 422) {
            const payload: unknown = await response.json().catch(() => null);
            return { kind: 'validation', message: firstValidationMessage(payload) };
        }
        if (response.ok) {
            if (response.status === 204) return { kind: 'ok', data: null };
            const data = (await response.json().catch(() => null)) as T | null;
            return { kind: 'ok', data };
        }
        return { kind: 'ambiguous' };
    } catch {
        return { kind: 'ambiguous' };
    }
}

export function reloadPageProps(only?: string[]) {
    return new Promise<boolean>((resolve) => {
        let settled = false;
        const done = (ok: boolean) => {
            if (settled) return;
            settled = true;
            resolve(ok);
        };
        router.reload({
            ...(only ? { only } : {}),
            onSuccess: () => {
                router.flushAll();
                done(true);
            },
            onCancel: () => done(false),
            onHttpException: (response: { status: number }) => {
                if (response.status === 401 || response.status === 419) return true;
                done(false);
                return false;
            },
            onNetworkError: () => {
                done(false);
                return false;
            },
        });
    });
}

export function visit(
    method: 'post' | 'put' | 'delete',
    url: string,
    data: Record<string, string> = {},
    extra: { replace?: boolean } = {},
) {
    return new Promise<void>((resolve, reject) => {
        let settled = false;
        const ok = () => {
            if (settled) return;
            settled = true;
            resolve();
        };
        const fail = (error: Error) => {
            if (settled) return;
            settled = true;
            reject(error);
        };
        const options = {
            preserveScroll: true,
            preserveState: true,
            replace: extra.replace,
            onSuccess: () => {
                router.flushAll();
                ok();
            },
            onError: (errors: Record<string, string>) => fail(new Error(errors.name ?? errors.mode ?? couldNotSave)),
            onHttpException: (response: { status: number }) => {
                if (response.status === 401 || response.status === 419) return true;
                if (response.status === 404) {
                    fail(new MissingSpaceError());
                    return false;
                }
                fail(new Error(couldNotSave));
                return false;
            },
            onNetworkError: () => {
                fail(new Error(couldNotSave));
                return false;
            },
            onCancel: () => fail(new Error(couldNotSave)),
        };
        if (method === 'delete') router.delete(url, options);
        else if (method === 'put') router.put(url, data, options);
        else router.post(url, data, options);
    });
}

function messageOf(error: unknown) {
    return error instanceof Error ? error.message : couldNotSave;
}

export function SpaceSheet({
    open,
    onOpenChange,
    onClosed,
    children,
}: {
    open: boolean;
    onOpenChange: (open: boolean) => void;
    onClosed?: () => void;
    children: ReactNode;
}) {
    const centered = useMedia('(min-width: 768px), (prefers-reduced-motion: reduce)');
    return (
        <Dialog
            open={open}
            presentation={centered ? 'dialog' : 'sheet'}
            onOpenChange={onOpenChange}
            onOpenChangeComplete={(next) => !next && onClosed?.()}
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
                <div className="min-h-0 flex-1 overflow-y-auto px-4 md:px-6">{children}</div>
            </DialogContent>
        </Dialog>
    );
}

export function SheetLabel({ children, aside }: { children: ReactNode; aside?: ReactNode }) {
    return (
        <div className="mt-5 mb-1.5 flex items-baseline justify-between gap-3 px-1">
            <p className={`text-[12px] font-medium tracking-[0.02em] uppercase ${muted}`}>{children}</p>
            {aside ? <span className={`text-[12px] tabular-nums ${muted}`}>{aside}</span> : null}
        </div>
    );
}

function StepHeading({ focus, className, children }: { focus: boolean; className: string; children: ReactNode }) {
    const heading = useRef<HTMLHeadingElement>(null);
    useEffect(() => {
        if (focus) heading.current?.focus({ preventScroll: true });
    }, [focus]);
    return (
        <DialogTitle ref={heading} tabIndex={-1} className={`outline-none ${className}`}>
            {children}
        </DialogTitle>
    );
}

function BackRow({ label, onBack }: { label: string; onBack: () => void }) {
    return (
        <Button
            onClick={onBack}
            className={`mt-2 -ml-2 flex h-11 max-w-full items-center gap-0.5 rounded-lg pr-2 text-[16px] text-neutral-600 hover:text-neutral-900 dark:text-neutral-300 dark:hover:text-white ${focusRing}`}
        >
            <ChevronLeftIcon />
            <span className="truncate">{label}</span>
        </Button>
    );
}

function ActionRow({ onClick, children }: { onClick: () => void; children: ReactNode }) {
    return (
        <Button
            onClick={onClick}
            className={`${groupRowButton} ${insetDivider} flex min-h-12 items-center gap-3 px-4 py-2 not-first:before:left-4`}
        >
            <span className="grid size-7 shrink-0 place-items-center rounded-[7px] bg-neutral-200/80 text-neutral-700 dark:bg-neutral-800 dark:text-neutral-200">
                <PlusIcon />
            </span>
            <span className="flex-1 text-[16px] font-medium">{children}</span>
            <ChevronRightIcon />
        </Button>
    );
}

function EmptyRow({ children }: { children: ReactNode }) {
    return (
        <div className={`${insetDivider} flex min-h-12 items-center gap-3 px-4 py-2 not-first:before:left-4 ${muted}`}>
            <LockIcon />
            <span className="text-[15px]">{children}</span>
        </div>
    );
}

function DangerButton({
    onClick,
    disabled,
    children,
}: {
    onClick: () => void;
    disabled?: boolean;
    children: ReactNode;
}) {
    return (
        <Button
            onClick={onClick}
            disabled={disabled}
            className={`mt-4 h-11 w-full rounded-[10px] bg-white text-[16px] font-medium text-danger ring-1 ring-black/[0.07] transition-colors duration-150 hover:bg-neutral-50 active:bg-neutral-100 disabled:opacity-50 dark:bg-neutral-950/60 dark:text-danger-dark dark:ring-white/[0.07] dark:hover:bg-neutral-950 ${focusRing}`}
        >
            {children}
        </Button>
    );
}

function Problem({ message }: { message: string | null }) {
    if (!message) return null;
    return (
        <div className="mt-3 animate-note-in">
            <Notice announce>{message}</Notice>
        </div>
    );
}

function PausedCard() {
    return (
        <div className={`px-4 py-3 ${card} dark:bg-neutral-950/60`}>
            <p className="text-[15px] leading-[20px] font-medium">Turned off on this OS</p>
            <p className={`mt-0.5 text-[13px] leading-[18px] ${muted}`}>{pausedNote}</p>
        </div>
    );
}

export function ToggleRow({
    title,
    label,
    checked,
    busy,
    disabled,
    note,
    onChange,
}: {
    title: string;
    label: string;
    checked: boolean;
    busy: boolean;
    disabled: boolean;
    note?: string;
    onChange: (checked: boolean) => void;
}) {
    return (
        <div className={`${insetDivider} flex items-center gap-3 px-4 py-2 not-first:before:left-4`}>
            <span className="min-w-0 flex-1">
                <span className="block text-[16px] leading-[21px] font-medium">{title}</span>
                {note ? <span className={`block text-[13px] leading-[18px] ${muted}`}>{note}</span> : null}
            </span>
            {busy ? <Spinner /> : null}
            <Switch
                checked={checked}
                disabled={disabled}
                aria-disabled={busy || undefined}
                onCheckedChange={(next) => {
                    if (!busy && !disabled) onChange(next);
                }}
                aria-label={label}
                className={`group grid min-h-11 min-w-12 cursor-pointer place-items-center rounded-md aria-disabled:cursor-wait disabled:cursor-not-allowed disabled:opacity-50 ${focusRing}`}
            >
                <span className="flex h-[28px] w-[46px] items-center rounded-full bg-[#898989] p-[3px] transition-colors duration-200 group-aria-checked:bg-[#187848] dark:bg-[#636363] dark:group-aria-checked:bg-[#258c56]">
                    <SwitchThumb className="size-[22px] rounded-full bg-white shadow-[0_1px_3px_#0003] transition-transform duration-200 group-aria-checked:translate-x-[18px]" />
                </span>
            </Switch>
        </div>
    );
}

type SyncState = 'idle' | 'confirming' | 'unconfirmed';

const pairQueues = new Map<string, Promise<void>>();

function enqueuePair(key: string, work: () => Promise<void>) {
    const previous = pairQueues.get(key) ?? Promise.resolve();
    const next = previous.catch(() => undefined).then(work);
    pairQueues.set(key, next);
    void next.finally(() => {
        if (pairQueues.get(key) === next) pairQueues.delete(key);
    });
}

export function PairEditor({
    space,
    connection,
    capabilities,
    granted,
    context,
    backLabel,
    focus,
    onSynced,
    onMissing,
    onBack,
}: {
    space: SpaceListing;
    connection: Holder;
    capabilities: SpaceCapability[];
    granted: string[];
    context: 'space' | 'connection';
    backLabel: string;
    focus: boolean;
    onSynced: () => Promise<boolean>;
    onMissing: () => void;
    onBack: () => void;
}) {
    const [pending, setPending] = useState<Record<string, boolean>>({});
    const [sync, setSync] = useState<SyncState>('idle');
    const [problem, setProblem] = useState<string | null>(null);
    const [removing, setRemoving] = useState(false);
    const mounted = useRef(true);
    const ended = hasEnded(connection.liveness);
    const paused = allPaused(capabilities);
    const path = `/connections/${connection.id}/spaces/${space.id}`;
    const queueKey = `${connection.id}:${space.id}`;

    useEffect(() => {
        mounted.current = true;
        return () => {
            mounted.current = false;
        };
    }, []);

    async function reconcile(): Promise<boolean> {
        if (mounted.current) setSync('confirming');
        const ok = await onSynced();
        if (!mounted.current) return ok;
        if (ok) {
            setPending({});
            setSync('idle');
            return true;
        }
        setSync('unconfirmed');
        return false;
    }

    function change(capability: string, on: boolean) {
        if (sync !== 'idle' || removing || ended) return;
        setProblem(null);
        setPending((current) => ({ ...current, [capability]: on }));

        enqueuePair(queueKey, async () => {
            const outcome = await sendJson(
                on ? 'PUT' : 'DELETE',
                `${path}/grants/${capability}`,
                on ? { mode: 'allow' } : undefined,
            );
            if (outcome.kind === 'auth') {
                window.location.reload();
                return;
            }
            if (outcome.kind === 'missing') {
                onMissing();
                return;
            }
            if (outcome.kind === 'paused') {
                router.flushAll();
                await reconcile();
                return;
            }
            if (outcome.kind === 'validation') {
                if (!mounted.current) return;
                setProblem(outcome.message);
                setPending((current) => {
                    const next = { ...current };
                    delete next[capability];
                    return next;
                });
                return;
            }
            if (outcome.kind === 'ok') {
                router.flushAll();
                const ok = await onSynced();
                if (!mounted.current) return;
                if (ok) {
                    setPending((current) => {
                        const next = { ...current };
                        delete next[capability];
                        return next;
                    });
                } else {
                    setSync('unconfirmed');
                }
                return;
            }
            await reconcile();
        });
    }

    function remove() {
        if (sync !== 'idle' || removing || ended) return;
        setProblem(null);
        setRemoving(true);

        enqueuePair(queueKey, async () => {
            const outcome = await sendJson('DELETE', path);
            if (mounted.current) setRemoving(false);
            if (outcome.kind === 'auth') {
                window.location.reload();
                return;
            }
            if (outcome.kind === 'missing') {
                onMissing();
                return;
            }
            if (outcome.kind === 'paused') {
                router.flushAll();
                await reconcile();
                return;
            }
            if (outcome.kind === 'validation') {
                if (mounted.current) setProblem(outcome.message);
                return;
            }
            if (outcome.kind === 'ok') {
                router.flushAll();
                const ok = await onSynced();
                if (!mounted.current) return;
                if (ok) onBack();
                else setSync('unconfirmed');
                return;
            }
            await reconcile();
        });
    }

    return (
        <div className="mx-auto max-w-[420px]">
            <BackRow label={backLabel} onBack={onBack} />
            <div className="mt-2 flex items-center gap-3">
                {context === 'space' ? (
                    <ClientTile client={connection.clientKey} size={44} quiet={connection.liveness !== 'active'} />
                ) : null}
                <div className="min-w-0 flex-1">
                    <StepHeading
                        focus={focus}
                        className="text-[20px] leading-[25px] font-semibold [overflow-wrap:anywhere]"
                    >
                        {context === 'space' ? connection.name : space.name}
                    </StepHeading>
                    <p className={`mt-0.5 text-[14px] leading-[19px] [overflow-wrap:anywhere] ${muted}`}>
                        {context === 'space' ? 'in ' : 'for '}
                        <span className="font-medium text-neutral-900 dark:text-neutral-100">
                            {context === 'space' ? space.name : connection.name}
                        </span>
                    </p>
                </div>
            </div>
            {connection.liveness === 'blocked' ? (
                <div className="mt-4">
                    <Notice tone="quiet">{connection.client} is blocked. Changes apply once it’s allowed again.</Notice>
                </div>
            ) : null}
            <SheetLabel>Permissions</SheetLabel>
            {paused ? (
                <PausedCard />
            ) : (
                <div className={`overflow-hidden ${card} dark:bg-neutral-950/60`}>
                    {capabilities.map((capability) => (
                        <ToggleRow
                            key={capability.key}
                            title={capability.title}
                            label={`${capability.title} in ${space.name} for ${connection.name}`}
                            checked={pending[capability.key] ?? granted.includes(capability.key)}
                            busy={capability.key in pending || sync === 'confirming'}
                            disabled={ended || removing || !capability.on || sync !== 'idle'}
                            note={
                                sync === 'unconfirmed'
                                    ? 'Status unknown'
                                    : capability.on
                                      ? undefined
                                      : 'Turned off on this OS'
                            }
                            onChange={(on) => change(capability.key, on)}
                        />
                    ))}
                </div>
            )}
            {sync === 'unconfirmed' ? (
                <div className="mt-3 flex flex-wrap items-center gap-2 rounded-[10px] bg-[oklch(0.97_0.035_85)] px-3 py-2.5 text-[14px] leading-[19px] text-[oklch(0.4_0.08_70)] dark:bg-[oklch(0.25_0.04_80)] dark:text-[oklch(0.88_0.08_85)]">
                    <p role="alert" className="min-w-0 flex-1 text-pretty">
                        Couldn’t confirm whether this changed. Check again when OS is reachable.
                    </p>
                    <Button
                        onClick={() => void reconcile()}
                        className={`min-h-11 rounded-lg bg-black/[0.07] px-3.5 text-[14px] font-semibold hover:bg-black/[0.12] dark:bg-white/[0.12] dark:hover:bg-white/[0.18] ${focusRing}`}
                    >
                        Check again
                    </Button>
                </div>
            ) : null}
            <Problem message={problem} />
            {granted.length > 0 && !ended && !paused && sync === 'idle' ? (
                <DangerButton onClick={remove} disabled={removing}>
                    {removing ? 'Removing…' : 'Remove access'}
                </DangerButton>
            ) : null}
            <Button type="button" onClick={onBack} className={`${quietButton} mt-2`}>
                Done
            </Button>
        </div>
    );
}

export function NameForm({
    title,
    initial,
    hint,
    submitLabel,
    backLabel,
    focus,
    onSubmit,
    onCancel,
}: {
    title: string;
    initial: string;
    hint: string;
    submitLabel: string;
    backLabel?: string;
    focus: boolean;
    onSubmit: (name: string) => Promise<void>;
    onCancel: () => void;
}) {
    const [name, setName] = useState(initial);
    const [problem, setProblem] = useState<string | null>(null);
    const [saving, setSaving] = useState(false);
    const length = Array.from(name.normalize('NFC').trim().replace(/\s+/g, ' ')).length;

    function submit(event: FormEvent<HTMLFormElement>) {
        event.preventDefault();
        if (saving) return;
        setSaving(true);
        setProblem(null);
        onSubmit(name)
            .catch((error: unknown) => setProblem(messageOf(error)))
            .finally(() => setSaving(false));
    }

    return (
        <form noValidate onSubmit={submit} className="mx-auto max-w-[420px]">
            {backLabel ? <BackRow label={backLabel} onBack={onCancel} /> : <div className="h-2" />}
            <StepHeading focus={focus} className="mt-2 text-[20px] leading-[25px] font-semibold">
                {title}
            </StepHeading>
            <Field name="name" invalid={problem ? true : undefined} className="mt-4">
                <FieldLabel className="sr-only">Name</FieldLabel>
                <Input
                    value={name}
                    onChange={(event) => setName(event.currentTarget.value)}
                    placeholder="Personal, Work…"
                    autoComplete="off"
                    autoFocus
                    enterKeyHint="done"
                    className="h-12 w-full rounded-[10px] bg-white px-3.5 text-[16px] text-neutral-900 ring-1 ring-black/[0.12] outline-none focus-visible:ring-2 focus-visible:ring-neutral-900 data-invalid:ring-danger/70 dark:bg-neutral-950/60 dark:text-neutral-100 dark:ring-white/[0.12] dark:focus-visible:ring-neutral-100"
                />
                <div
                    className={`mt-1.5 flex items-start justify-between gap-3 px-1 text-[13px] leading-[18px] ${muted}`}
                >
                    <FieldDescription>{hint}</FieldDescription>
                    {length >= counterFrom ? (
                        <span
                            aria-hidden="true"
                            className={`shrink-0 tabular-nums ${length > nameLimit ? 'text-danger dark:text-danger-dark' : ''}`}
                        >
                            {length}/{nameLimit}
                        </span>
                    ) : null}
                </div>
                {problem ? (
                    <FieldError
                        role="alert"
                        className="mt-1 animate-note-in px-1 text-[13px] leading-[18px] text-danger dark:text-danger-dark"
                    >
                        {problem}
                    </FieldError>
                ) : null}
            </Field>
            <Button
                type="submit"
                disabled={saving}
                focusableWhenDisabled
                data-busy={saving ? '' : undefined}
                className={`${primaryButton} mt-5`}
            >
                {saving ? <Spinner /> : null}
                {submitLabel}
            </Button>
            <Button type="button" onClick={onCancel} className={`${quietButton} mt-2`}>
                Cancel
            </Button>
        </form>
    );
}

function DeleteSpaceAlert({
    space,
    open,
    onOpenChange,
    onDelete,
}: {
    space: SpaceListing;
    open: boolean;
    onOpenChange: (open: boolean) => void;
    onDelete: () => void;
}) {
    return (
        <AlertDialog open={open} onOpenChange={onOpenChange}>
            <AlertDialogBackdrop className="fixed inset-0 bg-black/40" />
            <AlertDialogContent className="fixed top-1/2 left-1/2 w-[min(300px,calc(100vw-32px))] -translate-x-1/2 -translate-y-1/2 overflow-hidden rounded-[14px] bg-white text-center shadow-[0_20px_50px_-12px_oklch(0_0_0/0.35)] dark:bg-neutral-900 dark:ring-1 dark:ring-white/[0.08]">
                <div className="px-5 pt-5 pb-4">
                    <AlertDialogTitle className="text-[17px] leading-[22px] font-semibold text-balance [overflow-wrap:anywhere]">
                        Delete “{space.name}”?
                    </AlertDialogTitle>
                    <AlertDialogDescription className={`mt-1.5 text-[14px] leading-[19px] text-pretty ${muted}`}>
                        Permanently deletes everything in this Space and removes agent access. Inbox history is kept.
                    </AlertDialogDescription>
                </div>
                <div className="grid grid-cols-2 border-t border-neutral-200 dark:border-neutral-800">
                    <AlertDialogClose className="h-12 text-[17px] text-neutral-900 outline-none hover:bg-neutral-50 focus-visible:bg-neutral-100 dark:text-neutral-100 dark:hover:bg-neutral-800 dark:focus-visible:bg-neutral-800">
                        Cancel
                    </AlertDialogClose>
                    <AlertDialogClose
                        value="confirm"
                        onClick={onDelete}
                        className="h-12 border-l border-neutral-200 text-[17px] font-semibold text-danger outline-none hover:bg-neutral-50 focus-visible:bg-neutral-100 dark:border-neutral-800 dark:text-danger-dark dark:hover:bg-neutral-800 dark:focus-visible:bg-neutral-800"
                    >
                        Delete
                    </AlertDialogClose>
                </div>
            </AlertDialogContent>
        </AlertDialog>
    );
}

type SpaceStep = { kind: 'detail' } | { kind: 'rename' } | { kind: 'pick' } | { kind: 'pair'; connectionId: number };

export function SpaceDetail({
    space,
    index,
    capabilities,
    connections,
    onMissing,
    onDeleted,
}: {
    space: SpaceListing;
    index: SpaceGrantIndex;
    capabilities: SpaceCapability[];
    connections: Holder[];
    onMissing: () => void;
    onDeleted: () => void;
}) {
    const [step, setStep] = useState<SpaceStep>({ kind: 'detail' });
    const [moved, setMoved] = useState(false);
    const [deleting, setDeleting] = useState(false);
    const [problem, setProblem] = useState<string | null>(null);
    const go = (next: SpaceStep) => {
        setMoved(true);
        setStep(next);
    };
    const holders = index.holders(space.id);
    const holderIds = new Set(holders.map((holder) => holder.id));
    const candidates = connections.filter(
        (connection) => !hasEnded(connection.liveness) && !holderIds.has(connection.id),
    );
    const paused = allPaused(capabilities);

    if (step.kind === 'rename') {
        return (
            <NameForm
                title="Rename Space"
                initial={space.name}
                hint="Existing access stays intact."
                submitLabel="Save"
                backLabel={space.name}
                focus
                onSubmit={(name) =>
                    visit('put', `/spaces/${space.id}`, { name }).then(
                        () => go({ kind: 'detail' }),
                        (error: unknown) => {
                            if (isMissingSpaceError(error)) {
                                onMissing();
                                return;
                            }
                            throw error;
                        },
                    )
                }
                onCancel={() => go({ kind: 'detail' })}
            />
        );
    }

    if (step.kind === 'pick' && !paused) {
        return (
            <div className="mx-auto max-w-[420px]">
                <BackRow label={space.name} onBack={() => go({ kind: 'detail' })} />
                <StepHeading focus className="mt-2 text-[20px] leading-[25px] font-semibold">
                    Choose a connection
                </StepHeading>
                <div className={`mt-4 overflow-hidden ${card} dark:bg-neutral-950/60`}>
                    {candidates.map((connection) => (
                        <Button
                            key={connection.id}
                            onClick={() => go({ kind: 'pair', connectionId: connection.id })}
                            className={`${groupRowButton} ${insetDivider} flex min-h-14 items-center gap-3 px-4 py-2 not-first:before:left-[64px]`}
                        >
                            <ClientTile client={connection.clientKey} quiet={connection.liveness !== 'active'} />
                            <span className="min-w-0 flex-1">
                                <span className="block text-[16px] leading-[21px] font-medium [overflow-wrap:anywhere]">
                                    {connection.name}
                                </span>
                                {connection.liveness === 'blocked' ? (
                                    <span className={`block text-[13px] leading-[18px] ${muted}`}>Blocked</span>
                                ) : null}
                            </span>
                            <ChevronRightIcon />
                        </Button>
                    ))}
                </div>
                <p className={`mt-1.5 px-1 text-[13px] leading-[18px] ${muted}`}>Ended connections aren’t shown.</p>
                <Button type="button" onClick={() => go({ kind: 'detail' })} className={`${quietButton} mt-4`}>
                    Cancel
                </Button>
            </div>
        );
    }

    if (step.kind === 'pair') {
        const connection = connections.find((candidate) => candidate.id === step.connectionId);
        if (connection) {
            return (
                <PairEditor
                    space={space}
                    connection={connection}
                    capabilities={capabilities}
                    granted={index.keys(connection.id, space.id)}
                    context="space"
                    backLabel={space.name}
                    focus
                    onSynced={() => reloadPageProps(['spaces', 'grants', 'capabilities', 'connections', 'checkedAt'])}
                    onMissing={onMissing}
                    onBack={() => go({ kind: 'detail' })}
                />
            );
        }
    }

    return (
        <div className="mx-auto max-w-[420px]">
            <div className="mt-4 flex items-center gap-3">
                <StepHeading
                    focus={moved}
                    className="min-w-0 flex-1 text-[20px] leading-[25px] font-semibold [overflow-wrap:anywhere]"
                >
                    {space.name}
                </StepHeading>
                <Button
                    onClick={() => go({ kind: 'rename' })}
                    className={`-my-1.5 -mr-1.5 flex min-h-11 shrink-0 items-center rounded-full px-1.5 ${focusRing}`}
                >
                    <span className="flex h-8 items-center rounded-full bg-neutral-200/80 px-3.5 text-[14px] font-medium text-neutral-900 hover:bg-neutral-200 active:bg-neutral-300 dark:bg-neutral-800 dark:text-neutral-100 dark:hover:bg-neutral-700">
                        Rename
                    </span>
                </Button>
            </div>
            {capabilities.length > 0 ? (
                <>
                    <SheetLabel>Who has access</SheetLabel>
                    {paused ? (
                        <PausedCard />
                    ) : (
                        <>
                            <div className={`overflow-hidden ${card} dark:bg-neutral-950/60`}>
                                {holders.length === 0 ? <EmptyRow>No connections</EmptyRow> : null}
                                {holders.map((holder) => (
                                    <Button
                                        key={holder.id}
                                        onClick={() => go({ kind: 'pair', connectionId: holder.id })}
                                        className={`${groupRowButton} ${insetDivider} flex min-h-14 items-center gap-3 px-4 py-2 not-first:before:left-[64px]`}
                                    >
                                        <ClientTile client={holder.clientKey} quiet={holder.liveness !== 'active'} />
                                        <span className="min-w-0 flex-1 text-[16px] leading-[21px] font-medium [overflow-wrap:anywhere]">
                                            {holder.name}
                                            {holder.liveness === 'blocked' ? (
                                                <span className={`font-normal ${muted}`}> (blocked)</span>
                                            ) : null}
                                        </span>
                                        <span className={`shrink-0 text-[15px] ${muted}`}>
                                            {accessLabel(index.keys(holder.id, space.id), capabilities)}
                                        </span>
                                        <ChevronRightIcon />
                                    </Button>
                                ))}
                                {candidates.length > 0 ? (
                                    <ActionRow onClick={() => go({ kind: 'pick' })}>Give a connection access</ActionRow>
                                ) : null}
                            </div>
                            {connections.every((connection) => hasEnded(connection.liveness)) ? (
                                <p className={`mt-1.5 px-1 text-[13px] leading-[18px] ${muted}`}>
                                    Connect an agent first.
                                </p>
                            ) : null}
                        </>
                    )}
                </>
            ) : null}
            <Problem message={problem} />
            <DangerButton onClick={() => setDeleting(true)}>Delete Space</DangerButton>
            <DialogClose className={`${quietButton} mt-2`}>Done</DialogClose>
            <DeleteSpaceAlert
                space={space}
                open={deleting}
                onOpenChange={setDeleting}
                onDelete={() => {
                    setProblem(null);
                    visit('delete', `/spaces/${space.id}`, {}, { replace: true }).then(
                        () => onDeleted(),
                        (error: unknown) => {
                            if (isMissingSpaceError(error)) {
                                onMissing();
                                return;
                            }
                            setProblem(messageOf(error));
                        },
                    );
                }}
            />
        </div>
    );
}

async function fetchAccess(connectionId: number): Promise<SpaceAccess> {
    const response = await fetch(`/connections/${connectionId}/spaces`, {
        headers: { Accept: 'application/json' },
        credentials: 'same-origin',
        cache: 'no-store',
    });
    if (!response.ok) throw new Error('Couldn’t load Space access.');
    return (await response.json()) as SpaceAccess;
}

type ConnectionStep = { kind: 'pick' } | { kind: 'create' } | { kind: 'pair'; spaceId: number };

export function useConnectionSpaces(connection: Holder) {
    const [access, setAccess] = useState<SpaceAccess | null>(null);
    const [failed, setFailed] = useState(false);
    const [step, setStep] = useState<ConnectionStep | null>(null);
    const [returned, setReturned] = useState(false);
    const [notice, setNotice] = useState<string | null>(null);
    const id = connection.id;

    async function load(): Promise<boolean> {
        try {
            const read = await fetchAccess(id);
            setAccess(read);
            setFailed(false);
            return true;
        } catch {
            setFailed(true);
            return false;
        }
    }

    useEffect(() => {
        let current = true;
        fetchAccess(id).then(
            (read) => {
                if (!current) return;
                setAccess(read);
                setFailed(false);
            },
            () => current && setFailed(true),
        );
        return () => {
            current = false;
        };
    }, [id]);

    const back = () => {
        setReturned(true);
        setStep(null);
    };

    const handleMissing = () => {
        setNotice('This Space was deleted.');
        setStep(null);
        router.flushAll();
        void load();
    };

    const index = useMemo(
        () => (access ? indexSpaceGrants(access.grants, [connection], access.capabilities) : null),
        [access, connection],
    );

    let stepView: ReactNode = null;
    if (step && access && index) {
        const reached = access.spaces.filter((space) => index.keys(id, space.id).length > 0);
        if (step.kind === 'create') {
            stepView = (
                <NameForm
                    title="New Space"
                    initial=""
                    hint="Starts closed to all connections."
                    submitLabel="Create Space"
                    backLabel={connection.name}
                    focus
                    onSubmit={async (name) => {
                        const outcome = await sendJson<SpaceListing>('POST', '/spaces', { name });
                        if (outcome.kind === 'auth') {
                            window.location.reload();
                            return;
                        }
                        if (outcome.kind === 'validation') throw new Error(outcome.message);
                        if (outcome.kind !== 'ok' || !outcome.data) throw new Error(couldNotSave);
                        router.flushAll();
                        const created = outcome.data;
                        const loaded = await load();
                        if (!loaded) {
                            setAccess((current) =>
                                current ? { ...current, spaces: [...current.spaces, created] } : current,
                            );
                        }
                        setNotice(null);
                        setStep({ kind: 'pair', spaceId: created.id });
                    }}
                    onCancel={back}
                />
            );
        } else if (step.kind === 'pick') {
            const reachedIds = new Set(reached.map((held) => held.id));
            const open = access.spaces.filter((space) => !reachedIds.has(space.id));
            stepView = (
                <div className="mx-auto max-w-[420px]">
                    <BackRow label={connection.name} onBack={back} />
                    <StepHeading focus className="mt-2 text-[20px] leading-[25px] font-semibold">
                        Choose a Space
                    </StepHeading>
                    <div className={`mt-4 overflow-hidden ${card} dark:bg-neutral-950/60`}>
                        {open.map((space) => (
                            <Button
                                key={space.id}
                                onClick={() => setStep({ kind: 'pair', spaceId: space.id })}
                                className={`${groupRowButton} ${insetDivider} flex min-h-12 items-center gap-3 px-4 py-2 not-first:before:left-4`}
                            >
                                <span className="min-w-0 flex-1 text-[16px] font-medium [overflow-wrap:anywhere]">
                                    {space.name}
                                </span>
                                <ChevronRightIcon />
                            </Button>
                        ))}
                    </div>
                    <Button type="button" onClick={back} className={`${quietButton} mt-4`}>
                        Cancel
                    </Button>
                </div>
            );
        } else {
            const space = access.spaces.find((candidate) => candidate.id === step.spaceId);
            if (space) {
                stepView = (
                    <PairEditor
                        space={space}
                        connection={connection}
                        capabilities={access.capabilities}
                        granted={index.keys(id, space.id)}
                        context="connection"
                        backLabel={connection.name}
                        focus
                        onSynced={load}
                        onMissing={handleMissing}
                        onBack={back}
                    />
                );
            }
        }
    }

    const section = (
        <ConnectionSpaceSection
            connection={connection}
            access={access}
            index={index}
            failed={failed}
            notice={notice}
            focusReturn={returned}
            onRetry={() => void load()}
            onCreate={() => {
                setNotice(null);
                setStep({ kind: 'create' });
            }}
            onPick={() => {
                setNotice(null);
                setStep({ kind: 'pick' });
            }}
            onOpen={(spaceId) => {
                setNotice(null);
                setStep({ kind: 'pair', spaceId });
            }}
        />
    );

    return { section, step: stepView };
}

function ConnectionSpaceSection({
    connection,
    access,
    index,
    failed,
    notice,
    focusReturn,
    onRetry,
    onCreate,
    onPick,
    onOpen,
}: {
    connection: Holder;
    access: SpaceAccess | null;
    index: SpaceGrantIndex | null;
    failed: boolean;
    notice: string | null;
    focusReturn: boolean;
    onRetry: () => void;
    onCreate: () => void;
    onPick: () => void;
    onOpen: (spaceId: number) => void;
}) {
    const label = useRef<HTMLDivElement>(null);
    useEffect(() => {
        if (focusReturn) label.current?.scrollIntoView({ block: 'nearest' });
    }, [focusReturn]);
    if (failed && !access) {
        return (
            <>
                <SheetLabel>Space access</SheetLabel>
                <div className="flex flex-wrap items-center gap-2 rounded-[10px] bg-[oklch(0.97_0.035_85)] px-3 py-2.5 text-[14px] leading-[19px] text-[oklch(0.4_0.08_70)] dark:bg-[oklch(0.25_0.04_80)] dark:text-[oklch(0.88_0.08_85)]">
                    <p role="alert" className="min-w-0 flex-1">
                        Couldn’t load Space access.
                    </p>
                    <Button
                        onClick={onRetry}
                        className={`min-h-11 rounded-lg bg-black/[0.07] px-3.5 text-[14px] font-semibold hover:bg-black/[0.12] dark:bg-white/[0.12] dark:hover:bg-white/[0.18] ${focusRing}`}
                    >
                        Try again
                    </Button>
                </div>
            </>
        );
    }
    if (!access || !index || access.capabilities.length === 0) return null;
    const ended = hasEnded(connection.liveness);
    const reached = access.spaces.filter((space) => index.keys(connection.id, space.id).length > 0);
    const paused = allPaused(access.capabilities);
    return (
        <div ref={label}>
            <SheetLabel aside={ended || paused ? undefined : `${reached.length} of ${access.spaces.length}`}>
                Space access
            </SheetLabel>
            {notice ? (
                <div className="mb-3 animate-note-in">
                    <Notice tone="quiet" announce>
                        {notice}
                    </Notice>
                </div>
            ) : null}
            {ended ? (
                <p className={`px-1 text-[13px] leading-[18px] ${muted}`}>Ended connections can’t access Spaces.</p>
            ) : paused ? (
                <PausedCard />
            ) : (
                <>
                    <div className={`overflow-hidden ${card} dark:bg-neutral-950/60`}>
                        {reached.length === 0 ? <EmptyRow>No Spaces</EmptyRow> : null}
                        {reached.map((space) => (
                            <Button
                                key={space.id}
                                onClick={() => onOpen(space.id)}
                                className={`${groupRowButton} ${insetDivider} flex min-h-12 items-center gap-3 px-4 py-2 not-first:before:left-4`}
                            >
                                <span className="min-w-0 flex-1 text-[16px] font-medium [overflow-wrap:anywhere]">
                                    {space.name}
                                </span>
                                <span className={`shrink-0 text-[15px] ${muted}`}>
                                    {accessLabel(index.keys(connection.id, space.id), access.capabilities)}
                                </span>
                                <ChevronRightIcon />
                            </Button>
                        ))}
                        {access.spaces.length === 0 ? (
                            <ActionRow onClick={onCreate}>Create a Space</ActionRow>
                        ) : reached.length < access.spaces.length ? (
                            <ActionRow onClick={onPick}>Give access to a Space</ActionRow>
                        ) : null}
                    </div>
                    {connection.liveness === 'blocked' ? (
                        <p className={`mt-1.5 px-1 text-[13px] leading-[18px] ${muted}`}>
                            Changes apply once {connection.client} is allowed again.
                        </p>
                    ) : null}
                </>
            )}
        </div>
    );
}
