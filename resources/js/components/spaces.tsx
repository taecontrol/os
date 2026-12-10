import { router } from '@inertiajs/react';
import { Button } from '@ui-sdk/react/button';
import { DialogClose } from '@ui-sdk/react/dialog';
import { Switch } from '@ui-sdk/react/switch';
import { useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { sessionRefused, xsrfToken } from './csrf';
import { ConfirmAlert, ResponsiveSheet } from './overlays';
import {
    BackRow,
    DangerButton,
    NameForm,
    Problem,
    SheetLabel,
    StepHeading,
    couldNotSave,
    isMissing,
    messageOf,
    visit,
} from './sheet-steps';
import {
    allPaused,
    fetchSpaceAccess,
    hasEnded,
    indexSpaceGrants,
    takeConnectionAccess,
    type Holder,
    type SpaceAccess,
    type SpaceCapability,
    type SpaceGrantIndex,
    type SpaceListing,
} from './space-grants';
import {
    ChevronRightIcon,
    ClientTile,
    LockIcon,
    Notice,
    PlusIcon,
    Spinner,
    SwitchTrack,
    card,
    focusRing,
    groupRowButton,
    insetDivider,
    muted,
    quietButton,
} from './ui';

const pausedNote = 'Spaces are paused on this OS. Your Spaces and permissions are kept.';

function accessLabel(keys: string[], capabilities: SpaceCapability[]) {
    const held = capabilities.filter((capability) => keys.includes(capability.key));
    if (capabilities.length > 1 && held.length === capabilities.length) return 'Full access';
    if (held.length === 1) return held[0].title;
    return `${held.length} of ${capabilities.length}`;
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
        if (sessionRefused(response)) return { kind: 'auth' };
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

function reloadPageProps(only?: string[]) {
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
            onHttpException: (response: { status: number; headers: Record<string, string> }) => {
                if (sessionRefused(response)) return true;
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
                <span className="col-start-1 row-start-1">
                    <SwitchTrack />
                </span>
                {busy ? (
                    <span className="col-start-1 row-start-1 grid -translate-x-[9px] text-neutral-500 transition-transform duration-200 group-aria-checked:translate-x-[9px] dark:text-neutral-400">
                        <Spinner />
                    </span>
                ) : null}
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

function PairEditor({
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
        <ConfirmAlert
            open={open}
            onOpenChange={onOpenChange}
            title={`Delete “${space.name}”?`}
            description="Permanently deletes everything in this Space and removes agent access. Inbox history is kept."
            confirmLabel="Delete"
            onConfirm={onDelete}
        />
    );
}

type SpaceStep = { kind: 'detail' } | { kind: 'rename' } | { kind: 'pick' } | { kind: 'pair'; connectionId: number };

function SpaceDetail({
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
                placeholder="Personal, Work…"
                submitLabel="Save"
                backLabel={space.name}
                focus
                onSubmit={(name) =>
                    visit('put', `/spaces/${space.id}`, { name }).then(
                        () => go({ kind: 'detail' }),
                        (error: unknown) => {
                            if (isMissing(error)) {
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
                            if (isMissing(error)) {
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

type ConnectionStep = { kind: 'pick' } | { kind: 'create' } | { kind: 'pair'; spaceId: number };

export function useConnectionSpaces(connection: Holder, refreshKey?: string) {
    const [access, setAccess] = useState<SpaceAccess | null>(null);
    const [failed, setFailed] = useState(false);
    const [step, setStep] = useState<ConnectionStep | null>(null);
    const [returned, setReturned] = useState(false);
    const [notice, setNotice] = useState<string | null>(null);
    const id = connection.id;

    async function load(): Promise<boolean> {
        try {
            const read = await fetchSpaceAccess(id);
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
        takeConnectionAccess(id).then(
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
    }, [id, refreshKey]);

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
                    placeholder="Personal, Work…"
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

    return { section, step: stepView, recent: access?.recent ?? [] };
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
    if (!access && !failed) return <SpaceAccessSkeleton />;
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

function SpaceAccessSkeleton() {
    const bar = 'inline-block animate-pulse rounded-full bg-neutral-200 align-middle dark:bg-neutral-800';
    return (
        <div aria-hidden="true">
            <div className="mt-5 mb-1.5 px-1">
                <p className="text-[12px]">
                    <span className={`${bar} h-2 w-24`} />
                </p>
            </div>
            <div className={`overflow-hidden ${card} dark:bg-neutral-950/60`}>
                <div className="flex min-h-12 items-center px-4 py-2">
                    <span className={`${bar} h-3 w-36`} />
                </div>
            </div>
        </div>
    );
}

export function NewSpaceSheet({ open, onOpenChange }: { open: boolean; onOpenChange: (open: boolean) => void }) {
    return (
        <ResponsiveSheet open={open} onOpenChange={onOpenChange}>
            <NameForm
                title="New Space"
                initial=""
                hint="Starts closed to all connections."
                placeholder="Personal, Work…"
                submitLabel="Create Space"
                focus={false}
                onSubmit={(name) => visit('post', '/spaces', { name }).then(() => onOpenChange(false))}
                onCancel={() => onOpenChange(false)}
            />
        </ResponsiveSheet>
    );
}

export function SpaceDetailSheet({
    open,
    space,
    index,
    capabilities,
    connections,
    onHide,
    onMissing,
    onDeleted,
}: {
    open: boolean;
    space: SpaceListing | undefined;
    index: SpaceGrantIndex;
    capabilities: SpaceCapability[];
    connections: Holder[];
    onHide: () => void;
    onMissing: () => void;
    onDeleted: () => void;
}) {
    const [held, setHeld] = useState(space);
    if (space && space !== held) setHeld(space);
    const shown = space ?? held;
    return (
        <ResponsiveSheet open={open} onOpenChange={(next) => !next && onHide()} onClosed={() => setHeld(undefined)}>
            {shown ? (
                <SpaceDetail
                    key={shown.id}
                    space={shown}
                    index={index}
                    capabilities={capabilities}
                    connections={connections}
                    onMissing={onMissing}
                    onDeleted={onDeleted}
                />
            ) : null}
        </ResponsiveSheet>
    );
}
