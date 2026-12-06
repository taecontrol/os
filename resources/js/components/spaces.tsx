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
import { DialogClose, DialogTitle } from '@ui-sdk/react/dialog';
import { Field, FieldDescription, FieldError, FieldLabel } from '@ui-sdk/react/field';
import { Input } from '@ui-sdk/react/input';
import { Switch, SwitchThumb } from '@ui-sdk/react/switch';
import { useEffect, useRef, useState, type FormEvent, type ReactNode } from 'react';
import type { ClientKey } from './clients';
import {
    ChevronLeftIcon,
    ChevronRightIcon,
    ClientTile,
    LockIcon,
    Notice,
    PlusIcon,
    ScreenLink,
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
}

export const nameLimit = 64;
const counterFrom = 48;
const couldNotSave = 'Couldn’t save this change. Try again.';
const pausedNote = 'Spaces are paused on this OS. Your Spaces and permissions are kept.';

export function hasEnded(liveness: Status) {
    return liveness === 'revoked' || liveness === 'ended';
}

function reaching(grant: SpaceGrantRow) {
    return grant.mode === 'allow' || grant.mode === 'ask';
}

export function grantedKeys(grants: SpaceGrantRow[], connectionId: number, spaceId: number) {
    return grants
        .filter((grant) => grant.connectionId === connectionId && grant.spaceId === spaceId && reaching(grant))
        .map((grant) => grant.capability);
}

export function accessLabel(keys: string[], capabilities: SpaceCapability[]) {
    const held = capabilities.filter((capability) => keys.includes(capability.key));
    if (capabilities.length > 1 && held.length === capabilities.length) return 'Full access';
    if (held.length === 1) return held[0].title;
    return `${held.length} of ${capabilities.length}`;
}

export function holdersOf(spaceId: number, grants: SpaceGrantRow[], connections: Holder[]) {
    return connections.filter(
        (connection) => !hasEnded(connection.liveness) && grantedKeys(grants, connection.id, spaceId).length > 0,
    );
}

export function isOpen(
    spaceId: number,
    grants: SpaceGrantRow[],
    connections: Holder[],
    capabilities: SpaceCapability[],
) {
    const on = new Set(capabilities.filter((capability) => capability.on).map((capability) => capability.key));
    return connections.some(
        (connection) =>
            connection.liveness === 'active' && grantedKeys(grants, connection.id, spaceId).some((key) => on.has(key)),
    );
}

export function allPaused(capabilities: SpaceCapability[]) {
    return capabilities.length > 0 && capabilities.every((capability) => !capability.on);
}

export function visit(method: 'post' | 'put' | 'delete', url: string, data: Record<string, string> = {}) {
    return new Promise<void>((resolve, reject) => {
        const options = {
            preserveScroll: true,
            preserveState: true,
            onSuccess: () => {
                router.flushAll();
                resolve();
            },
            onError: (errors: Record<string, string>) => reject(new Error(errors.name ?? errors.mode ?? couldNotSave)),
            onHttpException: (response: { status: number }) => {
                if (response.status === 401 || response.status === 419) return true;
                reject(new Error(couldNotSave));
                return false;
            },
            onNetworkError: () => {
                reject(new Error(couldNotSave));
                return false;
            },
            onFinish: () => resolve(),
        };
        if (method === 'delete') router.delete(url, options);
        else if (method === 'put') router.put(url, data, options);
        else router.post(url, data, options);
    });
}

function messageOf(error: unknown) {
    return error instanceof Error ? error.message : couldNotSave;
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

function DangerButton({ onClick, children }: { onClick: () => void; children: ReactNode }) {
    return (
        <Button
            onClick={onClick}
            className={`mt-4 h-11 w-full rounded-[10px] bg-white text-[16px] font-medium text-danger ring-1 ring-black/[0.07] transition-colors duration-150 hover:bg-neutral-50 active:bg-neutral-100 dark:bg-neutral-950/60 dark:text-danger-dark dark:ring-white/[0.07] dark:hover:bg-neutral-950 ${focusRing}`}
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
                    if (!busy) onChange(next);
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

export function PairEditor({
    space,
    connection,
    capabilities,
    granted,
    context,
    backLabel,
    focus,
    apply,
    onRemove,
    onBack,
}: {
    space: SpaceListing;
    connection: Holder;
    capabilities: SpaceCapability[];
    granted: string[];
    context: 'space' | 'connection';
    backLabel: string;
    focus: boolean;
    apply: (capability: string, on: boolean) => Promise<void>;
    onRemove: () => Promise<void>;
    onBack: () => void;
}) {
    const [pending, setPending] = useState<Record<string, boolean>>({});
    const [problem, setProblem] = useState<string | null>(null);
    const [removing, setRemoving] = useState(false);
    const ended = hasEnded(connection.liveness);

    function change(capability: string, on: boolean) {
        setProblem(null);
        setPending((current) => ({ ...current, [capability]: on }));
        apply(capability, on)
            .catch((error: unknown) => setProblem(messageOf(error)))
            .finally(() =>
                setPending((current) => {
                    const next = { ...current };
                    delete next[capability];
                    return next;
                }),
            );
    }

    function remove() {
        setProblem(null);
        setRemoving(true);
        onRemove()
            .catch((error: unknown) => setProblem(messageOf(error)))
            .finally(() => setRemoving(false));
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
            <div className={`overflow-hidden ${card} dark:bg-neutral-950/60`}>
                {capabilities.map((capability) => (
                    <ToggleRow
                        key={capability.key}
                        title={capability.title}
                        label={`${capability.title} in ${space.name} for ${connection.name}`}
                        checked={pending[capability.key] ?? granted.includes(capability.key)}
                        busy={capability.key in pending}
                        disabled={ended || removing}
                        note={capability.on ? undefined : 'Turned off on this OS'}
                        onChange={(on) => change(capability.key, on)}
                    />
                ))}
            </div>
            <Problem message={problem} />
            {granted.length > 0 && !ended ? (
                <DangerButton onClick={remove}>{removing ? 'Removing…' : 'Remove access'}</DangerButton>
            ) : null}
            <DialogClose className={`${quietButton} mt-2`}>Done</DialogClose>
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
    grants,
    capabilities,
    connections,
}: {
    space: SpaceListing;
    grants: SpaceGrantRow[];
    capabilities: SpaceCapability[];
    connections: Holder[];
}) {
    const [step, setStep] = useState<SpaceStep>({ kind: 'detail' });
    const [moved, setMoved] = useState(false);
    const [deleting, setDeleting] = useState(false);
    const [problem, setProblem] = useState<string | null>(null);
    const go = (next: SpaceStep) => {
        setMoved(true);
        setStep(next);
    };
    const holders = holdersOf(space.id, grants, connections);
    const candidates = connections.filter(
        (connection) => !hasEnded(connection.liveness) && !holders.some((holder) => holder.id === connection.id),
    );

    if (step.kind === 'rename') {
        return (
            <NameForm
                title="Rename Space"
                initial={space.name}
                hint="Existing access stays intact."
                submitLabel="Save"
                backLabel={space.name}
                focus
                onSubmit={(name) => visit('put', `/spaces/${space.id}`, { name }).then(() => go({ kind: 'detail' }))}
                onCancel={() => go({ kind: 'detail' })}
            />
        );
    }

    if (step.kind === 'pick') {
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
                <DialogClose className={`${quietButton} mt-4`}>Done</DialogClose>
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
                    granted={grantedKeys(grants, connection.id, space.id)}
                    context="space"
                    backLabel={space.name}
                    focus
                    apply={(capability, on) =>
                        visit(
                            on ? 'put' : 'delete',
                            `/connections/${connection.id}/spaces/${space.id}/grants/${capability}`,
                            on ? { mode: 'allow' } : {},
                        )
                    }
                    onRemove={() =>
                        visit('delete', `/connections/${connection.id}/spaces/${space.id}`).then(() =>
                            go({ kind: 'detail' }),
                        )
                    }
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
                    className={`flex h-9 shrink-0 items-center rounded-full bg-neutral-200/80 px-3.5 text-[15px] font-medium text-neutral-900 hover:bg-neutral-200 active:bg-neutral-300 dark:bg-neutral-800 dark:text-neutral-100 dark:hover:bg-neutral-700 ${focusRing}`}
                >
                    Rename
                </Button>
            </div>
            {allPaused(capabilities) ? (
                <div className="mt-4">
                    <Notice tone="quiet">{pausedNote}</Notice>
                </div>
            ) : null}
            {capabilities.length > 0 ? (
                <>
                    <SheetLabel>Who has access</SheetLabel>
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
                                    {accessLabel(grantedKeys(grants, holder.id, space.id), capabilities)}
                                </span>
                                <ChevronRightIcon />
                            </Button>
                        ))}
                        {candidates.length > 0 ? (
                            <ActionRow onClick={() => go({ kind: 'pick' })}>Give a connection access</ActionRow>
                        ) : null}
                    </div>
                    {connections.every((connection) => hasEnded(connection.liveness)) ? (
                        <p className={`mt-1.5 px-1 text-[13px] leading-[18px] ${muted}`}>Connect an agent first.</p>
                    ) : null}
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
                    visit('delete', `/spaces/${space.id}`).catch((error: unknown) => setProblem(messageOf(error)));
                }}
            />
        </div>
    );
}

const accessCache = new Map<number, { at: number; read: Promise<SpaceAccess> }>();
const accessFreshFor = 10_000;

function fetchAccess(connectionId: number) {
    const read = fetch(`/connections/${connectionId}/spaces`, {
        headers: { Accept: 'application/json' },
        credentials: 'same-origin',
    }).then((response) => {
        if (!response.ok) throw new Error('Couldn’t load Space access.');
        return response.json() as Promise<SpaceAccess>;
    });
    accessCache.set(connectionId, { at: performance.now(), read });
    read.catch(() => accessCache.delete(connectionId));
    return read;
}

export function prefetchSpaceAccess(connectionId: number) {
    const cached = accessCache.get(connectionId);
    if (cached && performance.now() - cached.at < accessFreshFor) return;
    void fetchAccess(connectionId).catch(() => undefined);
}

function readAccess(connectionId: number, fresh: boolean) {
    const cached = accessCache.get(connectionId);
    if (!fresh && cached && performance.now() - cached.at < accessFreshFor) return cached.read;
    return fetchAccess(connectionId);
}

type ConnectionStep = { kind: 'pick' } | { kind: 'pair'; spaceId: number };

export function useConnectionSpaces(connection: Holder) {
    const [access, setAccess] = useState<SpaceAccess | null>(null);
    const [failed, setFailed] = useState(false);
    const [step, setStep] = useState<ConnectionStep | null>(null);
    const [returned, setReturned] = useState(false);
    const id = connection.id;

    function load(fresh: boolean) {
        return readAccess(id, fresh).then(
            (read) => {
                setAccess(read);
                setFailed(false);
            },
            () => setFailed(true),
        );
    }

    useEffect(() => {
        let current = true;
        readAccess(id, false).then(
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

    let stepView: ReactNode = null;
    if (step && access) {
        const reached = access.spaces.filter((space) => grantedKeys(access.grants, id, space.id).length > 0);
        if (step.kind === 'pick') {
            const open = access.spaces.filter((space) => !reached.some((held) => held.id === space.id));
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
                    <DialogClose className={`${quietButton} mt-4`}>Done</DialogClose>
                </div>
            );
        } else {
            const space = access.spaces.find((candidate) => candidate.id === step.spaceId);
            if (space) {
                const path = `/connections/${id}/spaces/${space.id}`;
                stepView = (
                    <PairEditor
                        space={space}
                        connection={connection}
                        capabilities={access.capabilities}
                        granted={grantedKeys(access.grants, id, space.id)}
                        context="connection"
                        backLabel={connection.name}
                        focus
                        apply={(capability, on) =>
                            visit(
                                on ? 'put' : 'delete',
                                `${path}/grants/${capability}`,
                                on ? { mode: 'allow' } : {},
                            ).finally(() => load(true))
                        }
                        onRemove={() =>
                            visit('delete', path)
                                .finally(() => load(true))
                                .then(back)
                        }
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
            failed={failed}
            focusReturn={returned}
            onRetry={() => void load(true)}
            onPick={() => setStep({ kind: 'pick' })}
            onOpen={(spaceId) => setStep({ kind: 'pair', spaceId })}
        />
    );

    return { section, step: stepView };
}

function ConnectionSpaceSection({
    connection,
    access,
    failed,
    focusReturn,
    onRetry,
    onPick,
    onOpen,
}: {
    connection: Holder;
    access: SpaceAccess | null;
    failed: boolean;
    focusReturn: boolean;
    onRetry: () => void;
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
                        className={`min-h-9 rounded-lg bg-black/[0.07] px-3 text-[14px] font-semibold hover:bg-black/[0.12] dark:bg-white/[0.12] dark:hover:bg-white/[0.18] ${focusRing}`}
                    >
                        Try again
                    </Button>
                </div>
            </>
        );
    }
    if (!access || access.capabilities.length === 0) return null;
    const ended = hasEnded(connection.liveness);
    const reached = access.spaces.filter((space) => grantedKeys(access.grants, connection.id, space.id).length > 0);
    const paused = allPaused(access.capabilities);
    return (
        <div ref={label}>
            <SheetLabel aside={ended || paused ? undefined : `${reached.length} of ${access.spaces.length}`}>
                Space access
            </SheetLabel>
            {ended ? (
                <p className={`px-1 text-[13px] leading-[18px] ${muted}`}>Ended connections can’t access Spaces.</p>
            ) : paused ? (
                <div className={`px-4 py-3 ${card} dark:bg-neutral-950/60`}>
                    <p className="text-[15px] leading-[20px] font-medium">Turned off on this OS</p>
                    <p className={`mt-0.5 text-[13px] leading-[18px] ${muted}`}>{pausedNote}</p>
                </div>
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
                                    {accessLabel(
                                        grantedKeys(access.grants, connection.id, space.id),
                                        access.capabilities,
                                    )}
                                </span>
                                <ChevronRightIcon />
                            </Button>
                        ))}
                        {access.spaces.length === 0 ? (
                            <Button
                                render={<ScreenLink href="/spaces" screen="Spaces" change="enter" />}
                                className={`${groupRowButton} ${insetDivider} flex min-h-12 items-center gap-3 px-4 py-2 not-first:before:left-4`}
                            >
                                <span className="grid size-7 shrink-0 place-items-center rounded-[7px] bg-neutral-200/80 text-neutral-700 dark:bg-neutral-800 dark:text-neutral-200">
                                    <PlusIcon />
                                </span>
                                <span className="flex-1 text-[16px] font-medium">Create a Space</span>
                                <ChevronRightIcon />
                            </Button>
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
