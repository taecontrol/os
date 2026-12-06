import { Link, type InertiaLinkProps } from '@inertiajs/react';
import { Button } from '@ui-sdk/react/button';
import { Field, FieldDescription, FieldError, FieldLabel } from '@ui-sdk/react/field';
import { Input } from '@ui-sdk/react/input';
import { PasswordInput, PasswordInputControl, PasswordInputToggle } from '@ui-sdk/react/password-input';
import {
    Fragment,
    useEffect,
    useLayoutEffect,
    useRef,
    useState,
    type ComponentProps,
    type KeyboardEvent,
    type ReactNode,
} from 'react';
import { screenChange, useGlide, useShortViewport } from './motion';

const focusRing =
    'outline-none focus-visible:outline-2 focus-visible:outline-solid focus-visible:outline-offset-2 focus-visible:outline-neutral-900 dark:focus-visible:outline-neutral-100';

const pressable = 'transition-[transform,opacity] duration-150 active:scale-[0.985]';

export function Screen({ name, sheet, children }: { name: string; sheet?: boolean; children: ReactNode }) {
    const short = useShortViewport();
    const glide = useGlide<HTMLDivElement>();
    const main = useRef<HTMLElement>(null);
    useEffect(() => {
        main.current?.querySelector<HTMLElement>('h1')?.focus({ preventScroll: true });
    }, []);
    return (
        <main
            ref={main}
            data-screen={name}
            data-short={short ? '' : undefined}
            className="flex flex-col pt-[calc(var(--safe-top)+20px)] pr-[calc(var(--safe-right)+16px)] pb-[calc(var(--safe-bottom)+24px)] pl-[calc(var(--safe-left)+16px)] [view-transition-name:screen] short:pt-[calc(var(--safe-top)+12px)] roomy:min-h-svh roomy:justify-center roomy:pb-[12vh]"
        >
            <div
                className={`relative mx-auto w-full max-w-[380px] ${sheet ? 'roomy:max-w-[444px] roomy:rounded-[22px] roomy:bg-neutral-100/70 roomy:px-8 roomy:pt-9 roomy:pb-8 roomy:shadow-[0_30px_60px_-30px_oklch(0_0_0/0.25)] roomy:ring-1 roomy:ring-black/[0.05] dark:roomy:bg-neutral-900/50 dark:roomy:ring-white/[0.06]' : ''}`}
            >
                {sheet ? <Mark /> : null}
                <div ref={glide} className="relative">
                    {children}
                </div>
            </div>
        </main>
    );
}

function Mark() {
    return (
        <div
            aria-hidden="true"
            className="mx-auto grid size-12 animate-mark-in place-items-center rounded-[11px] bg-neutral-900 text-[17px] font-semibold tracking-[-0.02em] text-white shadow-[0_1px_2px_oklch(0_0_0/0.12)] short:hidden dark:bg-neutral-800 dark:text-neutral-100 dark:shadow-[inset_0_0_0_1px_oklch(1_0_0/0.08)]"
        >
            OS
        </div>
    );
}

export function Title({ children }: { children: ReactNode }) {
    return (
        <h1
            tabIndex={-1}
            className="mt-3 text-center text-[28px] leading-[34px] font-bold tracking-[-0.015em] text-balance outline-none short:mt-0 short:text-[22px] short:leading-[28px]"
        >
            {children}
        </h1>
    );
}

export function Group({
    invalid,
    children,
    className = '',
}: {
    invalid?: boolean;
    children: ReactNode;
    className?: string;
}) {
    return (
        <div
            data-group=""
            data-invalid={invalid ? '' : undefined}
            className={`grid grid-cols-[max-content_minmax(0,1fr)] overflow-hidden rounded-[10px] bg-white ring-1 ring-black/[0.07] data-invalid:ring-danger/60 dark:bg-neutral-900 dark:ring-white/[0.07] dark:data-invalid:ring-danger-dark/60 [&>*:has(input:focus-visible)+*]:before:hidden ${className}`}
        >
            {children}
        </div>
    );
}

const rowClass =
    "relative col-span-full grid grid-cols-subgrid items-center gap-x-4 px-4 first:rounded-t-[10px] last:rounded-b-[10px] not-first:before:pointer-events-none not-first:before:absolute not-first:before:top-0 not-first:before:right-0 not-first:before:left-4 not-first:before:h-px not-first:before:bg-neutral-200 has-[input:focus-visible]:before:hidden has-[input:focus-visible]:after:pointer-events-none has-[input:focus-visible]:after:absolute has-[input:focus-visible]:after:inset-0 has-[input:focus-visible]:after:z-10 has-[input:focus-visible]:after:rounded-[inherit] has-[input:focus-visible]:after:shadow-[inset_0_0_0_2px_var(--color-neutral-900)] has-[input:focus-visible]:after:outline-2 has-[input:focus-visible]:after:outline-solid has-[input:focus-visible]:after:-outline-offset-2 has-[input:focus-visible]:after:outline-transparent has-[input:focus-visible]:after:content-[''] data-invalid:has-[input:focus-visible]:after:shadow-[inset_0_0_0_2px_var(--color-danger)] dark:not-first:before:bg-neutral-800 dark:has-[input:focus-visible]:after:shadow-[inset_0_0_0_2px_var(--color-neutral-100)] dark:data-invalid:has-[input:focus-visible]:after:shadow-[inset_0_0_0_2px_var(--color-danger-dark)]";

const quietLabelClass = 'py-[11px] text-[16px] leading-[22px] font-medium text-neutral-900 dark:text-neutral-100';

const labelClass = `${quietLabelClass} data-invalid:text-danger dark:data-invalid:text-danger-dark`;

const inputBox =
    'h-11 w-full min-w-0 bg-transparent text-[16px] outline-none transition-opacity duration-150 [form[aria-busy=true]_&]:opacity-50';

const inputClass = `${inputBox} text-neutral-900 caret-neutral-900 dark:text-neutral-100 dark:caret-neutral-100`;

interface RowText {
    label: string;
    invalid?: string;
    hint?: string;
    hintAside?: ReactNode;
}

interface FormErrorLink {
    flagged?: boolean;
    describedBy?: string;
}

function RowNotes({ invalid, hint, hintAside }: Omit<RowText, 'label'>) {
    return (
        <div className="col-span-full flex flex-col gap-1 pb-2.5 text-[13px] leading-[18px] empty:hidden">
            {hint ? (
                <div className="flex items-center justify-between gap-3 text-neutral-500 dark:text-neutral-400">
                    <FieldDescription>{hint}</FieldDescription>
                    {hintAside}
                </div>
            ) : null}
            {invalid ? (
                <FieldError role="alert" className="animate-note-in text-danger dark:text-danger-dark">
                    {invalid}
                </FieldError>
            ) : null}
        </div>
    );
}

export function TextRow({
    label,
    invalid,
    hint,
    hintAside,
    flagged,
    describedBy,
    name,
    ...input
}: RowText & FormErrorLink & { name: string } & ComponentProps<typeof Input>) {
    const glide = useGlide<HTMLDivElement>();
    return (
        <Field ref={glide} name={name} invalid={invalid || flagged ? true : undefined} className={rowClass}>
            <FieldLabel className={flagged ? quietLabelClass : labelClass}>{label}</FieldLabel>
            <Input className={inputClass} aria-describedby={describedBy} {...input} />
            <RowNotes invalid={invalid} hint={hint} hintAside={hintAside} />
        </Field>
    );
}

export function PasswordRow({
    label,
    invalid,
    hint,
    hintAside,
    flagged,
    describedBy,
    name,
    autoComplete,
    value,
    onValueChange,
    readOnly,
    visible,
    onVisibleChange,
    toggleLabel = 'Show password',
    enterKeyHint,
    passwordRules,
}: RowText &
    FormErrorLink & {
        name: string;
        autoComplete: 'current-password' | 'new-password';
        value: string;
        onValueChange: (value: string) => void;
        readOnly?: boolean;
        visible?: boolean;
        onVisibleChange?: (visible: boolean) => void;
        toggleLabel?: string;
        enterKeyHint?: 'next' | 'go';
        passwordRules?: string;
    }) {
    const glide = useGlide<HTMLDivElement>();
    return (
        <Field ref={glide} name={name} invalid={invalid || flagged ? true : undefined} className={rowClass}>
            <FieldLabel className={flagged ? quietLabelClass : labelClass}>{label}</FieldLabel>
            <PasswordInput
                autoComplete={autoComplete}
                value={value}
                onValueChange={(next) => onValueChange(next)}
                readOnly={readOnly}
                visible={visible}
                onVisibleChange={onVisibleChange ? (next) => onVisibleChange(next) : undefined}
                className="-mr-3 flex min-w-0 items-center"
            >
                <PasswordInputControl
                    className={inputClass}
                    enterKeyHint={enterKeyHint}
                    aria-describedby={describedBy}
                    {...(passwordRules ? { passwordrules: passwordRules } : null)}
                />
                <PasswordInputToggle
                    aria-label={toggleLabel}
                    className="grid size-11 shrink-0 place-items-center rounded-xl text-neutral-500 outline-none hover:text-neutral-700 focus-visible:outline-2 focus-visible:outline-solid focus-visible:-outline-offset-[6px] focus-visible:outline-neutral-900 data-visible:text-neutral-900 dark:text-neutral-400 dark:hover:text-neutral-200 dark:focus-visible:outline-neutral-100 dark:data-visible:text-neutral-100"
                >
                    {(state) => (state.visible ? <EyeOffIcon /> : <EyeIcon />)}
                </PasswordInputToggle>
            </PasswordInput>
            <RowNotes invalid={invalid} hint={hint} hintAside={hintAside} />
        </Field>
    );
}

export function ReadOnlyEmailRow({ email }: { email: string }) {
    const input = useRef<HTMLInputElement>(null);
    const [clipped, setClipped] = useState(false);
    useLayoutEffect(() => {
        const field = input.current;
        if (!field) return;
        const measure = () => setClipped(field.scrollWidth > field.clientWidth);
        measure();
        const observer = new ResizeObserver(measure);
        observer.observe(field);
        return () => observer.disconnect();
    }, [email]);
    return (
        <Field name="email" className={rowClass}>
            <FieldLabel className={labelClass}>Email</FieldLabel>
            <Input
                ref={input}
                type="email"
                readOnly
                autoComplete="username"
                value={email}
                title={email}
                className={`${inputBox} text-ellipsis text-neutral-500 dark:text-neutral-400`}
            />
            {clipped ? (
                <p
                    aria-hidden="true"
                    className="col-span-full pb-2.5 text-[13px] leading-[18px] [overflow-wrap:anywhere] text-neutral-500 short:hidden dark:text-neutral-400"
                >
                    <Breakable text={email} />
                </p>
            ) : null}
        </Field>
    );
}

export function LengthCount({ length, minimum, maximum }: { length: number; minimum: number; maximum: number }) {
    if (length === 0) return null;
    if (length > maximum) {
        return (
            <span aria-hidden="true" className="shrink-0 text-danger tabular-nums dark:text-danger-dark">
                {length} of {maximum}
            </span>
        );
    }
    if (length >= minimum) {
        return (
            <span aria-hidden="true" className="animate-note-in text-neutral-900 dark:text-neutral-100">
                <CheckIcon />
            </span>
        );
    }
    return (
        <span aria-hidden="true" className="shrink-0 tabular-nums">
            {length} of {minimum}
        </span>
    );
}

export function FormError({ id, announcement, children }: { id: string; announcement?: string; children: ReactNode }) {
    return (
        <>
            <p
                id={id}
                role={announcement ? undefined : 'alert'}
                className="mt-2 flex animate-note-in gap-1.5 px-4 text-[13px] leading-[18px] text-danger dark:text-danger-dark"
            >
                <AlertIcon />
                <span className="tabular-nums">{children}</span>
            </p>
            {announcement ? (
                <p role="alert" className="sr-only">
                    {announcement}
                </p>
            ) : null}
        </>
    );
}

export function Glide({ children, className }: { children: ReactNode; className?: string }) {
    const glide = useGlide<HTMLDivElement>();
    return (
        <div ref={glide} className={className}>
            {children}
        </div>
    );
}

export function SheetForm({ children, ref, ...form }: ComponentProps<'form'>) {
    const own = useRef<HTMLFormElement>(null);
    useEffect(() => {
        const element = own.current;
        return element ? keepSubmitAboveKeyboard(element) : undefined;
    }, []);
    return (
        <form
            ref={(element) => {
                own.current = element;
                if (typeof ref === 'function') ref(element);
                else if (ref) ref.current = element;
            }}
            noValidate
            onKeyDown={moveToNextEmptyFieldOnEnter}
            {...form}
        >
            {children}
        </form>
    );
}

function moveToNextEmptyFieldOnEnter(event: KeyboardEvent<HTMLFormElement>) {
    const field = event.target;
    if (event.key !== 'Enter' || event.nativeEvent.isComposing || !(field instanceof HTMLInputElement)) return;
    const editable = [...event.currentTarget.querySelectorAll<HTMLInputElement>('input:not([readonly])')];
    const next = editable.slice(editable.indexOf(field) + 1).find((input) => input.value === '');
    if (!next) return;
    event.preventDefault();
    next.focus();
}

export function focusField(form: HTMLFormElement | null, name: string) {
    const field = form?.elements.namedItem(name);
    if (field instanceof HTMLInputElement) field.focus();
}

function keepSubmitAboveKeyboard(form: HTMLFormElement) {
    const margin = 12;
    function keep() {
        const active = document.activeElement;
        const submit = form.querySelector<HTMLElement>('button[type=submit]');
        if (!submit || !(active instanceof HTMLElement) || !form.contains(active)) return;
        const viewport = window.visualViewport;
        const visibleTop = viewport?.offsetTop ?? 0;
        const visibleBottom = visibleTop + (viewport?.height ?? window.innerHeight);
        const hidden = submit.getBoundingClientRect().bottom + margin - visibleBottom;
        if (hidden <= 0) return;
        const field = active.closest<HTMLElement>('[data-slot=field]') ?? active;
        const safeTop = parseFloat(getComputedStyle(document.documentElement).getPropertyValue('--safe-top')) || 0;
        const room = field.getBoundingClientRect().top - visibleTop - safeTop;
        window.scrollBy({ top: Math.min(hidden, Math.max(room, 0)) });
    }
    const later = () => requestAnimationFrame(keep);
    form.addEventListener('focusin', later);
    window.addEventListener('resize', later);
    window.visualViewport?.addEventListener('resize', later);
    return () => {
        form.removeEventListener('focusin', later);
        window.removeEventListener('resize', later);
        window.visualViewport?.removeEventListener('resize', later);
    };
}

export function Breakable({ text }: { text: string }) {
    const pieces = text.split(/(?<=[@.-])/);
    return (
        <>
            {pieces.map((piece, index) => (
                <Fragment key={index}>
                    {index > 0 ? <wbr /> : null}
                    {piece}
                </Fragment>
            ))}
        </>
    );
}

export function PrimaryButton({
    busy,
    busyLabel,
    waiting,
    children,
}: {
    busy?: boolean;
    busyLabel: string;
    waiting?: boolean;
    children: ReactNode;
}) {
    return (
        <Button
            type="submit"
            disabled={busy || waiting}
            focusableWhenDisabled
            pendingAnnouncement=""
            data-busy={busy ? '' : undefined}
            data-waiting={waiting ? '' : undefined}
            aria-busy={busy ? true : undefined}
            className={`mt-4 flex h-11 w-full items-center justify-center gap-2 rounded-lg bg-neutral-900 text-[16px] font-semibold text-white select-none hover:bg-neutral-800 active:bg-neutral-700 data-busy:bg-neutral-700 data-waiting:opacity-40 dark:bg-neutral-100 dark:text-neutral-900 dark:hover:bg-white dark:active:bg-neutral-300 dark:data-busy:bg-neutral-300 ${pressable} data-busy:active:scale-100 data-waiting:active:scale-100 ${focusRing}`}
        >
            <Spinner />
            {busy ? busyLabel : children}
        </Button>
    );
}

export function SecondaryLink({
    href,
    onBefore,
    children,
}: {
    href: string;
    onBefore?: InertiaLinkProps['onBefore'];
    children: ReactNode;
}) {
    return (
        <Button
            render={<Link href={href} onBefore={onBefore} viewTransition={screenChange('swap')} />}
            className={`flex h-11 w-full items-center justify-center rounded-lg bg-white text-[16px] font-semibold text-neutral-900 ring-1 ring-black/[0.09] select-none hover:bg-neutral-100 active:bg-neutral-200 dark:bg-neutral-900 dark:text-neutral-100 dark:ring-white/[0.1] dark:hover:bg-neutral-800 dark:active:bg-neutral-700 ${pressable} ${focusRing}`}
        >
            {children}
        </Button>
    );
}

export function Footnote({ children }: { children: ReactNode }) {
    return (
        <p className="mt-4 px-4 text-center text-[13px] leading-[18px] text-balance text-neutral-500 dark:text-neutral-400">
            {children}
        </p>
    );
}

function Spinner() {
    return (
        <svg data-show="busy" aria-hidden="true" viewBox="0 0 16 16" className="size-4 animate-spin">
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

function AlertIcon() {
    return (
        <svg
            aria-hidden="true"
            viewBox="0 0 16 16"
            className="mt-px size-4 shrink-0"
            fill="none"
            stroke="currentColor"
            strokeWidth="1.5"
            strokeLinecap="round"
        >
            <circle cx="8" cy="8" r="6.25" />
            <path d="M8 4.75v3.75" />
            <circle cx="8" cy="11" r="0.5" fill="currentColor" />
        </svg>
    );
}

function CheckIcon() {
    return (
        <svg
            aria-hidden="true"
            viewBox="0 0 16 16"
            className="size-4"
            fill="none"
            stroke="currentColor"
            strokeWidth="1.75"
            strokeLinecap="round"
            strokeLinejoin="round"
        >
            <path d="m3.5 8.5 3 3 6-7" />
        </svg>
    );
}

function EyeIcon() {
    return (
        <svg
            aria-hidden="true"
            viewBox="0 0 20 20"
            className="size-5"
            fill="none"
            stroke="currentColor"
            strokeWidth="1.5"
            strokeLinecap="round"
            strokeLinejoin="round"
        >
            <path d="M1.75 10S4.75 4.25 10 4.25 18.25 10 18.25 10 15.25 15.75 10 15.75 1.75 10 1.75 10Z" />
            <circle cx="10" cy="10" r="2.75" />
        </svg>
    );
}

function EyeOffIcon() {
    return (
        <svg
            aria-hidden="true"
            viewBox="0 0 20 20"
            className="size-5"
            fill="none"
            stroke="currentColor"
            strokeWidth="1.5"
            strokeLinecap="round"
            strokeLinejoin="round"
        >
            <path d="M8.2 4.45A8 8 0 0 1 10 4.25c5.25 0 8.25 5.75 8.25 5.75a14 14 0 0 1-2.3 3.05M5.4 5.45C3 7 1.75 10 1.75 10S4.75 15.75 10 15.75a7.7 7.7 0 0 0 4.1-1.2" />
            <path d="M8.05 8.05a2.75 2.75 0 0 0 3.9 3.9" />
            <path d="m2.5 2.5 15 15" />
        </svg>
    );
}
