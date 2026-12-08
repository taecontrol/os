import { router, useForm } from '@inertiajs/react';
import { Button } from '@ui-sdk/react/button';
import { Input } from '@ui-sdk/react/input';
import { Menu, MenuContent, MenuItem, MenuTrigger } from '@ui-sdk/react/menu';
import { useEffect, useRef, useState, type KeyboardEvent } from 'react';
import { xsrfToken } from './csrf';
import { SafeMarkdown } from './markdown';
import { FieldError, NoteBody, TagEditor, TitleField, type NoteBodyHandle, type TagEditorHandle } from './note-form';
import {
    authorName,
    draftKey,
    headerStrong,
    headerText,
    markNotesListStale,
    stickyEditHeader,
    type NoteSpace,
    type ShownNote,
} from './notes';
import { ConfirmAlert } from './overlays';
import { ChevronDownIcon, Notice, focusRing, muted } from './ui';

type Problem = 'paused' | 'gone' | 'failed';

const savingProblems: Record<Problem, string> = {
    paused: 'Notes was paused on this OS, so nothing was saved. Your draft is still here.',
    gone: 'This note was deleted while you were editing it. Your draft is still here.',
    failed: 'Couldn’t save your changes. Check your connection and try again. Your draft is still here.',
};

function sameTags(left: string[], right: string[]) {
    const a = [...left].sort();
    const b = [...right].sort();
    return a.length === b.length && a.every((tag, index) => tag === b[index]);
}

export function NoteEditing({
    note,
    suggestions,
    onClose,
}: {
    note: ShownNote;
    suggestions: string[];
    onClose: () => void;
}) {
    const [startBody] = useState(note.body);
    const [base, setBase] = useState(note.version);
    const [bodyTouched, setBodyTouched] = useState(false);
    const [problem, setProblem] = useState<Problem | null>(null);
    const [copyProblem, setCopyProblem] = useState<'paused' | 'failed' | null>(null);
    const [copying, setCopying] = useState(false);
    const [survivingSpaces, setSurvivingSpaces] = useState<NoteSpace[] | null>(null);
    const [newSpaceName, setNewSpaceName] = useState('');
    const [creatingSpace, setCreatingSpace] = useState(false);
    const [spaceCreateError, setSpaceCreateError] = useState<string | null>(null);
    const [discarding, setDiscarding] = useState(false);
    const body = useRef<NoteBodyHandle | null>(null);
    const tagEditor = useRef<TagEditorHandle | null>(null);
    const copyKey = useRef(draftKey());
    const form = useForm({
        title: note.title,
        tags: note.tags,
        body: note.body,
        expected_version: note.version,
        space: note.space.id,
    });
    const errors = form.errors as Partial<Record<'title' | 'tags' | 'body' | 'expected_version' | 'space', string>>;
    const conflict = errors.expected_version !== undefined;

    function draftBody() {
        return bodyTouched && body.current !== null ? body.current.markdown() : startBody;
    }

    useEffect(() => {
        if (
            conflict &&
            note.editedBy.kind === 'you' &&
            note.title === form.data.title.normalize('NFC').trim() &&
            note.body === draftBody().replace(/\r\n?/g, '\n') &&
            sameTags(note.tags, form.data.tags)
        ) {
            markNotesListStale();
            router.flushAll();
            onClose();
        }
    }, [conflict, note.version]);

    async function loadSurvivingSpaces() {
        try {
            const response = await fetch('/notes/new', {
                credentials: 'same-origin',
                headers: {
                    Accept: 'application/json',
                    'X-Requested-With': 'XMLHttpRequest',
                },
            });
            if (!response.ok) return;
            const payload = (await response.json()) as { spaces?: NoteSpace[] };
            const listed = Array.isArray(payload.spaces) ? payload.spaces : [];
            setSurvivingSpaces(listed);
            if (!listed.some((item) => item.id === form.data.space)) {
                form.setData('space', listed[0]?.id ?? 0);
            }
        } catch {
            return;
        }
    }

    function failed(response: { status: number }) {
        if (response.status === 401 || response.status === 419) return true;
        if (response.status === 404) {
            setProblem('gone');
            setCopyProblem(null);
            void loadSurvivingSpaces();
            return false;
        }
        setProblem(response.status === 409 ? 'paused' : 'failed');
        return false;
    }

    function save(version: number) {
        if (form.processing || copying) return;
        const committed = tagEditor.current?.commit();
        if (committed && !committed.ok) return;
        const nextTags = committed ? committed.tags : form.data.tags;
        setProblem(null);
        setCopyProblem(null);
        form.transform((data) => {
            const payload: Record<string, unknown> = {
                title: data.title,
                tags: nextTags,
                expected_version: version,
            };
            if (bodyTouched) payload.body = draftBody();
            return payload;
        });
        form.patch(`/notes/${note.id}`, {
            preserveScroll: true,
            preserveState: 'errors',
            onSuccess: () => {
                markNotesListStale();
                router.flushAll();
            },
            onHttpException: failed,
            onNetworkError: () => {
                setProblem('failed');
                return false;
            },
        });
    }

    async function saveAsNew() {
        if (form.processing || copying) return;
        const committed = tagEditor.current?.commit();
        if (committed && !committed.ok) return;
        const nextTags = committed ? committed.tags : form.data.tags;
        setCopyProblem(null);
        form.clearErrors();
        setCopying(true);
        try {
            const response = await fetch('/notes', {
                method: 'POST',
                credentials: 'same-origin',
                headers: {
                    Accept: 'application/json',
                    'Content-Type': 'application/json',
                    'X-Requested-With': 'XMLHttpRequest',
                    'X-XSRF-TOKEN': xsrfToken(),
                },
                body: JSON.stringify({
                    space: form.data.space,
                    title: form.data.title,
                    tags: nextTags,
                    body: draftBody(),
                    submission_key: copyKey.current,
                }),
            });
            if (response.status === 401 || response.status === 419) {
                router.reload();
                return;
            }
            if (response.status === 409) {
                setCopyProblem('paused');
                return;
            }
            if (response.status === 422) {
                const payload = (await response.json()) as { errors?: Record<string, string[] | string> };
                for (const [field, value] of Object.entries(payload.errors ?? {})) {
                    const message = Array.isArray(value) ? value[0] : value;
                    if (message && (field === 'title' || field === 'body' || field === 'tags' || field === 'space')) {
                        form.setError(field, message);
                    }
                }
                if (payload.errors?.space !== undefined) void loadSurvivingSpaces();
                return;
            }
            if (!response.ok) {
                setCopyProblem('failed');
                return;
            }
            const created = (await response.json()) as { id: number };
            markNotesListStale();
            router.flushAll();
            router.visit(`/notes/${created.id}`);
        } catch {
            setCopyProblem('failed');
        } finally {
            setCopying(false);
        }
    }

    async function createSpace() {
        if (creatingSpace) return;
        setSpaceCreateError(null);
        setCreatingSpace(true);
        try {
            const response = await fetch('/spaces', {
                method: 'POST',
                credentials: 'same-origin',
                headers: {
                    Accept: 'application/json',
                    'Content-Type': 'application/json',
                    'X-Requested-With': 'XMLHttpRequest',
                    'X-XSRF-TOKEN': xsrfToken(),
                },
                body: JSON.stringify({ name: newSpaceName }),
            });
            if (response.status === 401 || response.status === 419) {
                router.reload();
                return;
            }
            if (response.status === 422) {
                const payload = (await response.json()) as { errors?: Record<string, string[] | string> };
                const raw = payload.errors?.name;
                const message = Array.isArray(raw) ? raw[0] : raw;
                setSpaceCreateError(message ?? 'Enter a name for this Space.');
                return;
            }
            if (!response.ok) {
                setSpaceCreateError('Couldn’t create that Space. Try again.');
                return;
            }
            const created = (await response.json()) as NoteSpace;
            setSurvivingSpaces([created]);
            form.setData('space', created.id);
            form.clearErrors('space');
            setNewSpaceName('');
        } catch {
            setSpaceCreateError('Couldn’t create that Space. Try again.');
        } finally {
            setCreatingSpace(false);
        }
    }

    function cancel() {
        if (form.isDirty || bodyTouched) setDiscarding(true);
        else onClose();
    }

    function onKeyDown(event: KeyboardEvent<HTMLDivElement>) {
        if ((event.metaKey || event.ctrlKey) && (event.key === 'Enter' || event.key.toLowerCase() === 's')) {
            event.preventDefault();
            event.stopPropagation();
            if (problem === 'gone') {
                if (!noSurvivingSpaces) void saveAsNew();
            } else {
                save(base);
            }
        }
    }

    const theirName = authorName(note.editedBy);
    const who = theirName === 'you' ? 'You' : theirName;
    const chosenSpace = survivingSpaces?.find((item) => item.id === form.data.space) ?? null;
    const noSurvivingSpaces = problem === 'gone' && survivingSpaces !== null && survivingSpaces.length === 0;

    return (
        <div data-editing="" onKeyDownCapture={onKeyDown}>
            <div className={stickyEditHeader}>
                <Button onClick={cancel} className={headerText}>
                    Cancel
                </Button>
                <Button
                    onClick={() => (problem === 'gone' ? void saveAsNew() : save(base))}
                    disabled={form.processing || copying || noSurvivingSpaces}
                    className={headerStrong}
                >
                    {form.processing || copying ? 'Saving…' : 'Save'}
                </Button>
            </div>
            {conflict ? (
                <div className="mt-2 mb-4">
                    <div
                        role="alert"
                        className="rounded-[10px] bg-[oklch(0.96_0.05_85)] px-3.5 py-3 text-[14px] leading-[19px] text-[oklch(0.38_0.08_70)] ring-1 ring-[oklch(0.85_0.1_85)] dark:bg-[oklch(0.27_0.05_80)] dark:text-[oklch(0.9_0.09_85)] dark:ring-[oklch(0.45_0.08_80)]"
                    >
                        <p className="text-pretty">
                            <strong className="font-semibold">{who}</strong> changed this note while you were editing
                            it. Your draft is still here.
                        </p>
                        <details className="mt-2">
                            <summary className={`cursor-default font-medium underline underline-offset-2 ${focusRing}`}>
                                See the saved version
                            </summary>
                            <div className="mt-2 rounded-lg bg-white p-3 text-neutral-900 ring-1 ring-black/[0.07] dark:bg-neutral-900 dark:text-neutral-100 dark:ring-white/[0.08]">
                                <p className="text-[16px] font-semibold [overflow-wrap:anywhere]">{note.title}</p>
                                {note.tags.length > 0 ? (
                                    <p className={`mt-1 flex flex-wrap gap-x-2 gap-y-0.5 text-[13px] ${muted}`}>
                                        {note.tags.map((tag) => (
                                            <span key={tag} className="[overflow-wrap:anywhere]">
                                                #{tag}
                                            </span>
                                        ))}
                                    </p>
                                ) : null}
                                {note.body.trim() !== '' ? (
                                    <div className="mt-2">
                                        <SafeMarkdown content={note.body} />
                                    </div>
                                ) : null}
                            </div>
                        </details>
                        <div className="mt-3 flex flex-wrap gap-2">
                            <Button
                                onClick={() => {
                                    setBase(note.version);
                                    save(note.version);
                                }}
                                disabled={form.processing}
                                className={`h-9 rounded-lg bg-neutral-900 px-3 text-[15px] font-semibold text-white hover:bg-neutral-800 dark:bg-neutral-100 dark:text-neutral-900 ${focusRing}`}
                            >
                                Save my draft
                            </Button>
                            <Button
                                onClick={onClose}
                                className={`h-9 rounded-lg bg-white px-3 text-[15px] font-semibold text-neutral-900 ring-1 ring-black/[0.09] hover:bg-neutral-50 dark:bg-neutral-900 dark:text-neutral-100 dark:ring-white/[0.1] ${focusRing}`}
                            >
                                Discard my draft
                            </Button>
                        </div>
                    </div>
                </div>
            ) : null}
            {problem !== null ? (
                <div className="mt-2 mb-4 space-y-2">
                    <Notice announce>{savingProblems[problem]}</Notice>
                    {copyProblem !== null ? <Notice announce>{savingProblems[copyProblem]}</Notice> : null}
                    {problem === 'gone' ? (
                        noSurvivingSpaces ? (
                            <form
                                onSubmit={(event) => {
                                    event.preventDefault();
                                    void createSpace();
                                }}
                                className="space-y-2 rounded-[14px] bg-white p-3 ring-1 ring-black/[0.08] dark:bg-neutral-900 dark:ring-white/[0.1]"
                            >
                                <p className={`text-[14px] leading-[19px] ${muted}`}>
                                    Create a Space here so you can save this draft as a new note.
                                </p>
                                <div className="flex flex-wrap items-center gap-2">
                                    <Input
                                        value={newSpaceName}
                                        onValueChange={(value) => {
                                            setNewSpaceName(value);
                                            setSpaceCreateError(null);
                                        }}
                                        placeholder="Personal, Work…"
                                        aria-label="New Space name"
                                        aria-invalid={spaceCreateError !== null || undefined}
                                        className={`h-9 min-w-[160px] flex-1 rounded-lg bg-neutral-100 px-3 text-[16px] text-neutral-900 outline-none placeholder:text-neutral-400 dark:bg-neutral-800 dark:text-neutral-100 dark:placeholder:text-neutral-500 ${focusRing}`}
                                    />
                                    <Button
                                        type="submit"
                                        disabled={creatingSpace}
                                        className={`h-9 rounded-lg bg-neutral-900 px-3 text-[15px] font-semibold text-white hover:bg-neutral-800 dark:bg-neutral-100 dark:text-neutral-900 ${focusRing}`}
                                    >
                                        {creatingSpace ? 'Creating…' : 'Create Space'}
                                    </Button>
                                </div>
                                {spaceCreateError !== null ? <FieldError>{spaceCreateError}</FieldError> : null}
                            </form>
                        ) : (
                            <Button
                                onClick={() => void saveAsNew()}
                                disabled={form.processing || copying}
                                className={`h-9 rounded-lg bg-neutral-900 px-3 text-[15px] font-semibold text-white hover:bg-neutral-800 dark:bg-neutral-100 dark:text-neutral-900 ${focusRing}`}
                            >
                                {copying ? 'Saving…' : 'Save as a new note'}
                            </Button>
                        )
                    ) : null}
                </div>
            ) : null}
            <article>
                <TitleField
                    value={form.data.title}
                    onChange={(value) => {
                        form.setData('title', value);
                        form.clearErrors('title');
                    }}
                    error={errors.title}
                    autoFocus
                />
                <TagEditor
                    ref={tagEditor}
                    tags={form.data.tags}
                    onChange={(next) => {
                        form.setData('tags', next);
                        form.clearErrors('tags');
                    }}
                    suggestions={suggestions}
                    error={errors.tags}
                    leading={
                        problem === 'gone' && survivingSpaces !== null && survivingSpaces.length > 0 ? (
                            <Menu
                                onAction={(value) => {
                                    form.setData('space', Number(value));
                                    form.clearErrors('space');
                                }}
                            >
                                <MenuTrigger
                                    aria-label={`Space: ${chosenSpace?.name ?? 'Choose a Space'}`}
                                    className={`mr-1.5 flex h-7 max-w-[60vw] items-center gap-1 rounded-md bg-white pr-1.5 pl-2.5 font-medium text-neutral-800 ring-1 ring-black/[0.09] select-none hover:bg-neutral-50 dark:bg-neutral-900 dark:text-neutral-200 dark:ring-white/[0.1] dark:hover:bg-neutral-800 ${focusRing}`}
                                >
                                    <span className="truncate">{chosenSpace?.name ?? 'Choose a Space'}</span>
                                    <ChevronDownIcon />
                                </MenuTrigger>
                                <MenuContent
                                    align="start"
                                    sideOffset={6}
                                    collisionPadding={16}
                                    className="z-50 max-h-[min(360px,var(--available-height))] max-w-[min(320px,calc(100vw-32px))] min-w-[200px] overflow-y-auto rounded-[12px] bg-white p-1.5 shadow-[0_8px_30px_rgb(0_0_0/0.14)] ring-1 ring-black/[0.07] outline-none dark:bg-neutral-900 dark:ring-white/[0.1]"
                                >
                                    {survivingSpaces.map((listed) => (
                                        <MenuItem
                                            key={listed.id}
                                            value={String(listed.id)}
                                            className="flex min-h-10 cursor-default items-center rounded-lg px-3 py-2 text-[15px] leading-[20px] text-neutral-900 [overflow-wrap:anywhere] outline-none select-none data-highlighted:bg-neutral-100 dark:text-neutral-100 dark:data-highlighted:bg-neutral-800"
                                        >
                                            {listed.name}
                                        </MenuItem>
                                    ))}
                                </MenuContent>
                            </Menu>
                        ) : (
                            <span className="mr-1.5 font-medium text-neutral-700 [overflow-wrap:anywhere] dark:text-neutral-300">
                                {note.space.name}
                            </span>
                        )
                    }
                />
                {errors.space !== undefined ? <FieldError>{errors.space}</FieldError> : null}
                <NoteBody
                    ref={body}
                    initial={startBody}
                    onChange={() => setBodyTouched(true)}
                    error={errors.body}
                    placeholder="Write in Markdown"
                />
            </article>
            <ConfirmAlert
                open={discarding}
                onOpenChange={setDiscarding}
                title="Discard your changes?"
                description="Your edits to this note won’t be saved."
                confirmLabel="Discard"
                onConfirm={onClose}
            />
        </div>
    );
}
