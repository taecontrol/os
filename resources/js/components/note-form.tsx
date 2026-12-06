import { Button } from '@ui-sdk/react/button';
import { Input } from '@ui-sdk/react/input';
import { Textarea } from '@ui-sdk/react/textarea';
import { Suspense, lazy, useId, useImperativeHandle, useRef, useState, type ReactNode, type Ref } from 'react';
import { SafeMarkdown } from './markdown';
import { focusRing, muted } from './ui';

export interface NoteBodyHandle {
    markdown: () => string;
    focus: () => void;
}

export interface TagEditorHandle {
    commit: () => { ok: boolean; tags: string[] };
}

const loadEditor = () => import('./note-editor');

const NoteBodyEditor = lazy(loadEditor);

export function preloadNoteEditor() {
    void loadEditor();
}

export const tagsMax = 16;
const tagPattern = /^[\p{L}\p{Nd}_-]{1,32}$/u;

export function tagFrom(raw: string) {
    return raw.trim().replace(/^#+/, '').normalize('NFC').toLowerCase().normalize('NFC');
}

export function tagProblem(tag: string, tags: string[]) {
    if (!tagPattern.test(tag)) return 'Use up to 32 letters, digits, hyphens, or underscores, with no spaces.';
    if (tags.includes(tag)) return `#${tag} is already on this note.`;
    if (tags.length >= tagsMax) return `A note can have up to ${tagsMax} tags.`;
    return null;
}

export const editHeader = 'flex h-11 items-center justify-between gap-3';

export const stickyEditHeader = `${editHeader} sticky top-0 z-20 -mx-[16px] box-content bg-neutral-50 px-[16px] mt-[calc(var(--safe-top)*-1)] pt-[var(--safe-top)] dark:bg-neutral-950`;

const headerButton = `-mx-2 flex h-11 items-center rounded-lg px-2 text-[17px] disabled:opacity-50 ${focusRing}`;

export const headerText = `${headerButton} text-neutral-700 hover:text-neutral-900 dark:text-neutral-300 dark:hover:text-white`;

export const headerStrong = `${headerButton} font-semibold text-neutral-900 hover:text-neutral-700 dark:text-neutral-100 dark:hover:text-white`;

export function TitleField({
    value,
    onChange,
    error,
    autoFocus,
}: {
    value: string;
    onChange: (value: string) => void;
    error?: string;
    autoFocus?: boolean;
}) {
    return (
        <>
            <Textarea
                autoResize
                rows={1}
                value={value}
                onValueChange={(next) => onChange(next.replace(/[\r\n]+/g, ' '))}
                onKeyDown={(event) => {
                    if (event.key === 'Enter') event.preventDefault();
                }}
                maxLength={200}
                placeholder="Title"
                aria-label="Title"
                aria-invalid={error ? true : undefined}
                aria-describedby={error ? 'note-title-error' : undefined}
                autoFocus={autoFocus}
                enterKeyHint="next"
                className="mt-1 block w-full resize-none overflow-hidden bg-transparent p-0 text-[clamp(24px,7.5vw,30px)] leading-[1.2] font-bold tracking-[-0.02em] [overflow-wrap:anywhere] text-neutral-900 outline-none placeholder:text-neutral-300 dark:text-neutral-100 dark:placeholder:text-neutral-600"
            />
            {error ? <FieldError id="note-title-error">{error}</FieldError> : null}
        </>
    );
}

export function FieldError({ id, children }: { id?: string; children: ReactNode }) {
    return (
        <p id={id} role="alert" className="mt-1.5 text-[14px] leading-[19px] text-danger dark:text-danger-dark">
            {children}
        </p>
    );
}

export function TagEditor({
    tags,
    onChange,
    suggestions,
    error,
    leading,
    ref,
}: {
    tags: string[];
    onChange: (tags: string[]) => void;
    suggestions: string[];
    error?: string;
    leading?: ReactNode;
    ref?: Ref<TagEditorHandle>;
}) {
    const [pending, setPending] = useState('');
    const [problem, setProblem] = useState<string | null>(null);
    const inputBox = useRef<HTMLLabelElement | null>(null);
    const listId = useId();
    const problemId = useId();

    function apply(raw: string): { ok: boolean; tags: string[]; remaining: string } {
        const candidates = raw
            .split(/[\s,]+/)
            .map(tagFrom)
            .filter((tag) => tag !== '');
        let next = tags;
        for (let index = 0; index < candidates.length; index++) {
            const tag = candidates[index] ?? '';
            const found = tagProblem(tag, next);
            if (found !== null) {
                setProblem(found);
                onChange(next);
                return { ok: false, tags: next, remaining: candidates.slice(index).join(' ') };
            }
            next = [...next, tag];
        }
        setProblem(null);
        onChange(next);
        return { ok: true, tags: next, remaining: '' };
    }

    useImperativeHandle(
        ref,
        () => ({
            commit: () => {
                if (pending.trim() === '') return { ok: true, tags };
                const result = apply(pending);
                setPending(result.remaining);
                if (!result.ok) {
                    inputBox.current?.querySelector('input')?.focus();
                }
                return { ok: result.ok, tags: result.tags };
            },
        }),
        [pending, tags],
    );

    function remove(tag: string) {
        setProblem(null);
        onChange(tags.filter((current) => current !== tag));
    }

    const shownProblem = problem ?? error ?? null;
    const choices = suggestions.filter((tag) => !tags.includes(tag));

    return (
        <>
            <div className="mt-2.5 flex flex-wrap items-center gap-x-1.5 gap-y-1.5 text-[15px] leading-[20px]">
                {leading}
                {tags.map((tag) => (
                    <span
                        key={tag}
                        data-tag={tag}
                        className="flex h-7 items-center rounded-md bg-neutral-200/70 pl-2 text-neutral-700 dark:bg-neutral-800 dark:text-neutral-300"
                    >
                        #{tag}
                        <Button
                            onClick={() => remove(tag)}
                            aria-label={`Remove tag ${tag}`}
                            className={`relative grid h-7 w-7 place-items-center rounded-md text-neutral-500 after:absolute after:-inset-1.5 hover:text-neutral-900 dark:hover:text-white ${focusRing}`}
                        >
                            <svg
                                aria-hidden="true"
                                viewBox="0 0 16 16"
                                className="size-3.5"
                                fill="none"
                                stroke="currentColor"
                                strokeWidth={2}
                                strokeLinecap="round"
                            >
                                <path d="m4.5 4.5 7 7M11.5 4.5l-7 7" />
                            </svg>
                        </Button>
                    </span>
                ))}
                {tags.length < tagsMax || pending !== '' ? (
                    <label
                        ref={inputBox}
                        className="flex h-7 items-center rounded-md px-2 text-neutral-400 ring-1 ring-black/[0.09] focus-within:ring-2 focus-within:ring-neutral-900 dark:text-neutral-500 dark:ring-white/[0.12] dark:focus-within:ring-neutral-100"
                    >
                        #
                        <Input
                            value={pending}
                            onValueChange={(value) => {
                                setProblem(null);
                                if (/[\s,]/.test(value)) {
                                    const result = apply(value);
                                    setPending(result.remaining);
                                    return;
                                }
                                setPending(value);
                            }}
                            onKeyDown={(event) => {
                                if (event.key === 'Enter') {
                                    event.preventDefault();
                                    if (pending.trim() !== '') setPending(apply(pending).remaining);
                                }
                                if (event.key === 'Backspace' && pending === '' && tags.length > 0) {
                                    remove(tags[tags.length - 1] ?? '');
                                }
                            }}
                            onBlur={() => {
                                if (pending.trim() !== '') setPending(apply(pending).remaining);
                            }}
                            list={choices.length > 0 ? listId : undefined}
                            placeholder="tag"
                            aria-label="Add tag"
                            aria-invalid={shownProblem !== null || undefined}
                            aria-describedby={shownProblem !== null ? problemId : undefined}
                            autoComplete="off"
                            autoCapitalize="none"
                            spellCheck={false}
                            enterKeyHint="done"
                            maxLength={33}
                            className="w-[9ch] min-w-0 bg-transparent text-[16px] text-neutral-900 outline-none placeholder:text-neutral-400 dark:text-neutral-100 dark:placeholder:text-neutral-500"
                        />
                    </label>
                ) : null}
                {choices.length > 0 ? (
                    <datalist id={listId}>
                        {choices.map((tag) => (
                            <option key={tag} value={tag} />
                        ))}
                    </datalist>
                ) : null}
            </div>
            {shownProblem !== null ? <FieldError id={problemId}>{shownProblem}</FieldError> : null}
        </>
    );
}

export function NoteBody({
    initial,
    onChange,
    error,
    placeholder,
    ref,
}: {
    initial: string;
    onChange: () => void;
    error?: string;
    placeholder: string;
    ref?: Ref<NoteBodyHandle>;
}) {
    return (
        <>
            <Suspense fallback={<BodyFallback initial={initial} />}>
                <NoteBodyEditor
                    ref={ref}
                    initial={initial}
                    label="Note text"
                    placeholder={placeholder}
                    invalid={error !== undefined}
                    describedBy={error ? 'note-body-error' : undefined}
                    onChange={onChange}
                />
            </Suspense>
            {error ? <FieldError id="note-body-error">{error}</FieldError> : null}
        </>
    );
}

function BodyFallback({ initial }: { initial: string }) {
    return (
        <div aria-busy="true" className="mt-3">
            <div className="h-11 py-1">
                <div className="h-full rounded-[10px] bg-white ring-1 ring-black/[0.07] dark:bg-neutral-900 dark:ring-white/[0.08]" />
            </div>
            <div className="mt-3 min-h-[30vh]">
                {initial.trim() !== '' ? <SafeMarkdown content={initial} /> : <p className={muted}>Loading editor…</p>}
            </div>
        </div>
    );
}
