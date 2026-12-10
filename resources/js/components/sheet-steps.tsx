import { router } from '@inertiajs/react';
import { Button } from '@ui-sdk/react/button';
import { DialogTitle } from '@ui-sdk/react/dialog';
import { Field, FieldDescription, FieldError, FieldLabel } from '@ui-sdk/react/field';
import { Input } from '@ui-sdk/react/input';
import { useEffect, useRef, useState, type FormEvent, type ReactNode } from 'react';
import { sessionRefused } from './csrf';
import { ChevronLeftIcon, Notice, Spinner, focusRing, muted, primaryButton, quietButton } from './ui';

const nameLimit = 64;
const counterFrom = 48;
export const couldNotSave = 'Couldn’t save this change. Try again.';
const reloadedAfterDoubt = 'Couldn’t confirm this change, so OS reloaded what it has. Check it before trying again.';
const unconfirmed = 'Couldn’t confirm whether this changed. Check again when OS is reachable.';

class MissingRecordError extends Error {
    constructor() {
        super('This was deleted.');
    }
}

export function isMissing(error: unknown) {
    return error instanceof MissingRecordError;
}

type Reload = 'reloaded' | 'missing' | 'unconfirmed';

export function reloadPageProps(only?: string[]) {
    return new Promise<Reload>((resolve) => {
        let settled = false;
        const done = (outcome: Reload) => {
            if (settled) return;
            settled = true;
            resolve(outcome);
        };
        router.reload({
            ...(only ? { only } : {}),
            onSuccess: () => {
                router.flushAll();
                done('reloaded');
            },
            onError: () => done('reloaded'),
            onCancel: () => done('unconfirmed'),
            onHttpException: (response: { status: number; headers: Record<string, string> }) => {
                if (sessionRefused(response)) return true;
                done(response.status === 404 ? 'missing' : 'unconfirmed');
                return false;
            },
            onNetworkError: () => {
                done('unconfirmed');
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
        const doubt = () => {
            void reloadPageProps().then((outcome) => {
                if (outcome === 'missing') fail(new MissingRecordError());
                else fail(new Error(outcome === 'reloaded' ? reloadedAfterDoubt : unconfirmed));
            });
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
            onHttpException: (response: { status: number; headers: Record<string, string> }) => {
                if (sessionRefused(response)) return true;
                if (response.status === 404) {
                    fail(new MissingRecordError());
                    return false;
                }
                doubt();
                return false;
            },
            onNetworkError: () => {
                doubt();
                return false;
            },
            onCancel: () => fail(new Error(couldNotSave)),
        };
        if (method === 'delete') router.delete(url, options);
        else if (method === 'put') router.put(url, data, options);
        else router.post(url, data, options);
    });
}

export function messageOf(error: unknown) {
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

export function StepHeading({
    focus,
    className,
    children,
}: {
    focus: boolean;
    className: string;
    children: ReactNode;
}) {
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

export function BackRow({ label, onBack }: { label: string; onBack: () => void }) {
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

export function DangerButton({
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

export function Problem({ message }: { message: string | null }) {
    if (!message) return null;
    return (
        <div className="mt-3 animate-note-in">
            <Notice announce>{message}</Notice>
        </div>
    );
}

export function NameForm({
    title,
    initial,
    hint,
    placeholder,
    submitLabel,
    backLabel,
    focus,
    onSubmit,
    onCancel,
}: {
    title: string;
    initial: string;
    hint: string;
    placeholder: string;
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
                    placeholder={placeholder}
                    autoComplete="off"
                    autoFocus
                    enterKeyHint="done"
                    className="h-12 w-full rounded-[10px] bg-white px-3.5 text-[16px] text-neutral-900 ring-1 ring-black/[0.12] outline-none focus-visible:ring-2 focus-visible:ring-neutral-900 focus-visible:outline-2 focus-visible:outline-solid focus-visible:-outline-offset-2 focus-visible:outline-transparent data-invalid:ring-danger/70 data-invalid:focus-visible:ring-danger dark:bg-neutral-950/60 dark:text-neutral-100 dark:ring-white/[0.12] dark:focus-visible:ring-neutral-100 dark:data-invalid:ring-danger-dark/70 dark:data-invalid:focus-visible:ring-danger-dark"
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
