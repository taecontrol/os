import { Head, router, useForm, useRemember } from '@inertiajs/react';
import { Button } from '@ui-sdk/react/button';
import { Input } from '@ui-sdk/react/input';
import { Menu, MenuContent, MenuItem, MenuTrigger } from '@ui-sdk/react/menu';
import { useEffect, useRef, useState, type ChangeEvent, type KeyboardEvent } from 'react';
import { xsrfToken } from '../../components/csrf';
import { SafeMarkdown } from '../../components/markdown';
import {
    FieldError,
    NoteBody,
    TagEditor,
    TitleField,
    editHeader,
    headerStrong,
    headerText,
    preloadNoteEditor,
    stickyEditHeader,
    type NoteBodyHandle,
    type TagEditorHandle,
} from '../../components/note-form';
import {
    armNotesListScroll,
    authorName,
    bylineTime,
    clearPendingNotesOrigin,
    consumeNotesListStale,
    draftKey,
    formatFileSize,
    markNotesListStale,
    notesColumn,
    notesHref,
    notesMain,
    peekNotesOrigin,
    type NoteSpace,
    type NotesOrigin,
    type ShownAttachment,
    type ShownNote,
} from '../../components/notes';
import { ConfirmAlert } from '../../components/overlays';
import {
    BackButton,
    ChevronDownIcon,
    ChevronLeftIcon,
    Notice,
    ScreenLink,
    focusRing,
    muted,
} from '../../components/ui';

interface Props {
    account: number;
    note: ShownNote;
    attachments: ShownAttachment[];
    attachmentMaxBytes: number;
    tags?: string[];
    paused: boolean;
    checkedAt: string;
}

const propertyLink = `rounded-[4px] underline-offset-2 hover:underline ${focusRing}`;

const titleClasses =
    'mt-1 text-[clamp(24px,7.5vw,30px)] leading-[1.2] font-bold tracking-[-0.02em] text-balance [overflow-wrap:anywhere] outline-none';

type Problem = 'paused' | 'gone' | 'failed';

const savingProblems: Record<Problem, string> = {
    paused: 'Notes was paused on this OS, so nothing was saved. Your draft is still here.',
    gone: 'This note was deleted while you were editing it. Your draft is still here.',
    failed: 'Couldn’t save your changes. Check your connection and try again. Your draft is still here.',
};

export default function NotesShow(props: Props) {
    return <NoteScreen key={`${props.account}-${props.note.id}`} {...props} />;
}

function NoteScreen({ note, attachments, attachmentMaxBytes, tags, paused, checkedAt }: Props) {
    const now = new Date(checkedAt);
    const [editing, setEditing] = useState(false);
    const [deleting, setDeleting] = useState(false);
    const [deleteProblem, setDeleteProblem] = useState<string | null>(null);
    const editButton = useRef<HTMLButtonElement | null>(null);
    const moreButton = useRef<HTMLButtonElement | null>(null);

    function startEditing() {
        preloadNoteEditor();
        setDeleteProblem(null);
        setEditing(true);
        router.reload({ only: ['tags'], async: true });
    }

    function stopEditing() {
        setEditing(false);
        window.requestAnimationFrame(() => editButton.current?.focus({ preventScroll: true }));
    }

    function remove() {
        setDeleteProblem(null);
        router.delete(`/notes/${note.id}`, {
            data: { expected_version: note.version },
            preserveScroll: true,
            onSuccess: () => router.flushAll(),
            onError: (errors: Record<string, string>) =>
                setDeleteProblem(errors.expected_version ?? 'Couldn’t delete this note. Try again.'),
            onHttpException: (response: { status: number }) => {
                if (response.status === 401 || response.status === 419) return true;
                if (response.status === 404) {
                    markNotesListStale();
                    router.flushAll();
                    router.visit('/notes', { replace: true });
                    return false;
                }
                setDeleteProblem(
                    response.status === 409
                        ? 'Notes was paused on this OS, so nothing was deleted.'
                        : 'Couldn’t delete this note. Try again.',
                );
                return false;
            },
            onNetworkError: () => {
                setDeleteProblem('Couldn’t delete this note. Check your connection and try again.');
                return false;
            },
        });
    }

    const byline = (
        <footer
            className={`mt-8 space-y-0.5 border-t border-neutral-200 pt-4 text-[14px] leading-[20px] dark:border-neutral-800 ${muted}`}
        >
            {note.edited ? (
                <p data-testid="edited-by">
                    Edited by {authorName(note.editedBy)} ·{' '}
                    <time dateTime={note.updatedAt}>{bylineTime(note.updatedAt, now)}</time>
                </p>
            ) : null}
            <p data-testid="created-by">
                Created by {authorName(note.createdBy)} ·{' '}
                <time dateTime={note.createdAt}>{bylineTime(note.createdAt, now)}</time>
            </p>
        </footer>
    );

    return (
        <>
            <Head title={note.title} />
            <main data-screen="note" className={notesMain}>
                <div className={notesColumn}>
                    {editing ? (
                        <NoteEditing note={note} suggestions={tags ?? []} onClose={stopEditing} />
                    ) : (
                        <>
                            <div className={editHeader}>
                                <BackToNotes noteId={note.id} />
                                {paused ? null : (
                                    <span className="flex items-center gap-1">
                                        <Menu
                                            onAction={(value) => {
                                                if (value === 'delete') setDeleting(true);
                                            }}
                                        >
                                            <MenuTrigger
                                                ref={moreButton}
                                                aria-label="More"
                                                className={`grid size-11 place-items-center rounded-lg text-neutral-600 hover:text-neutral-900 data-open:bg-neutral-200/60 dark:text-neutral-300 dark:hover:text-white dark:data-open:bg-neutral-800 ${focusRing}`}
                                            >
                                                <MoreIcon />
                                            </MenuTrigger>
                                            <MenuContent
                                                align="end"
                                                sideOffset={4}
                                                collisionPadding={16}
                                                className="z-50 min-w-[200px] rounded-[12px] bg-white p-1.5 shadow-[0_8px_30px_rgb(0_0_0/0.14)] ring-1 ring-black/[0.07] outline-none dark:bg-neutral-900 dark:ring-white/[0.1]"
                                            >
                                                <MenuItem
                                                    value="delete"
                                                    className="flex min-h-10 cursor-default items-center rounded-lg px-3 py-2 text-[15px] leading-[20px] text-danger outline-none select-none data-highlighted:bg-neutral-100 dark:text-danger-dark dark:data-highlighted:bg-neutral-800"
                                                >
                                                    Delete note
                                                </MenuItem>
                                            </MenuContent>
                                        </Menu>
                                        <Button
                                            ref={editButton}
                                            onClick={startEditing}
                                            onPointerEnter={preloadNoteEditor}
                                            onPointerDown={preloadNoteEditor}
                                            onFocus={preloadNoteEditor}
                                            className={headerStrong}
                                        >
                                            Edit
                                        </Button>
                                    </span>
                                )}
                            </div>
                            {paused ? (
                                <div className="mt-2 mb-4">
                                    <Notice tone="quiet">
                                        Notes are paused on this OS. Your agents can’t reach them.
                                    </Notice>
                                </div>
                            ) : null}
                            {deleteProblem !== null ? (
                                <div className="mt-2 mb-4">
                                    <Notice announce>{deleteProblem}</Notice>
                                </div>
                            ) : null}
                            <article>
                                <h1 tabIndex={-1} className={titleClasses}>
                                    {note.title}
                                </h1>
                                <p className="mt-2.5 flex flex-wrap gap-x-3 gap-y-1 text-[15px] leading-[20px]">
                                    <ScreenLink
                                        href={notesHref({ space: note.space.id })}
                                        screen="Notes/Index"
                                        change="leave"
                                        onClick={clearPendingNotesOrigin}
                                        className={`max-w-full min-w-0 font-medium text-neutral-700 [overflow-wrap:anywhere] dark:text-neutral-300 ${propertyLink}`}
                                    >
                                        {note.space.name}
                                    </ScreenLink>
                                    {note.tags.map((tag) => (
                                        <ScreenLink
                                            key={tag}
                                            href={notesHref({ tag })}
                                            screen="Notes/Index"
                                            change="leave"
                                            onClick={clearPendingNotesOrigin}
                                            className={`[overflow-wrap:anywhere] ${muted} ${propertyLink}`}
                                        >
                                            #{tag}
                                        </ScreenLink>
                                    ))}
                                </p>
                                {note.body.trim() !== '' ? (
                                    <div className="mt-6">
                                        <SafeMarkdown content={note.body} />
                                    </div>
                                ) : null}
                            </article>
                        </>
                    )}
                    <AttachmentsSection
                        noteId={note.id}
                        attachments={attachments}
                        maxBytes={attachmentMaxBytes}
                        paused={paused}
                        now={now}
                    />
                    {byline}
                </div>
            </main>
            <ConfirmAlert
                open={deleting}
                onOpenChange={setDeleting}
                title="Delete this note?"
                description="This permanently deletes the note. There is no trash."
                confirmLabel="Delete"
                onConfirm={remove}
                finalFocus={() => moreButton.current}
            />
        </>
    );
}

function BackToNotes({ noteId }: { noteId: number }) {
    const [origin] = useRemember<NotesOrigin | null>(peekNotesOrigin(noteId), `notes-origin-${noteId}`);

    useEffect(() => {
        clearPendingNotesOrigin();
    }, []);

    useEffect(() => {
        if (origin === null) return;
        const onPopState = () => armNotesListScroll(origin);
        window.addEventListener('popstate', onPopState);
        return () => window.removeEventListener('popstate', onPopState);
    }, [origin]);

    if (origin === null) return <BackButton label="Notes" href="/notes" screen="Notes/Index" />;

    return (
        <Button
            render={<a href={origin.href} />}
            onClick={(event) => {
                if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey || event.button !== 0) {
                    return;
                }
                event.preventDefault();
                if (consumeNotesListStale()) {
                    router.visit(origin.href);
                    return;
                }
                armNotesListScroll(origin);
                window.history.back();
            }}
            className={`-ml-2 flex h-11 items-center gap-0.5 rounded-lg pr-2 text-[17px] text-neutral-600 hover:text-neutral-900 dark:text-neutral-300 dark:hover:text-white ${focusRing}`}
        >
            <ChevronLeftIcon />
            Notes
        </Button>
    );
}

function sameTags(left: string[], right: string[]) {
    const a = [...left].sort();
    const b = [...right].sort();
    return a.length === b.length && a.every((tag, index) => tag === b[index]);
}

function NoteEditing({ note, suggestions, onClose }: { note: ShownNote; suggestions: string[]; onClose: () => void }) {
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

function oversizedMessage(size: number, maxBytes: number) {
    const limitLabel = formatFileSize(maxBytes);
    const fileLabel = formatFileSize(size);
    const sameDisplay =
        Number.parseFloat(fileLabel) === Number.parseFloat(limitLabel) && fileLabel.slice(-2) === limitLabel.slice(-2);
    if (sameDisplay || size - maxBytes < 1024) {
        return `Files can be up to ${limitLabel}. This file is ${formatFileSize(size - maxBytes)} over the limit.`;
    }
    return `Files can be up to ${limitLabel}. This file is ${fileLabel}.`;
}

function readValidationError(responseText: string) {
    try {
        const parsed = JSON.parse(responseText) as {
            errors?: Record<string, string | string[]>;
            message?: string;
        };
        const fileError = parsed.errors?.file;
        if (Array.isArray(fileError) && typeof fileError[0] === 'string') return fileError[0];
        if (typeof fileError === 'string') return fileError;
        if (typeof parsed.message === 'string' && parsed.message !== '') return parsed.message;
    } catch {
        return null;
    }
    return null;
}

function AttachmentsSection({
    noteId,
    attachments,
    maxBytes,
    paused,
    now,
}: {
    noteId: number;
    attachments: ShownAttachment[];
    maxBytes: number;
    paused: boolean;
    now: Date;
}) {
    const fileInput = useRef<HTMLInputElement | null>(null);
    const attachButton = useRef<HTMLButtonElement | null>(null);
    const removeTrigger = useRef<HTMLElement | null>(null);
    const pendingKey = useRef<string | null>(null);
    const pendingFile = useRef<File | null>(null);
    const activeUpload = useRef<XMLHttpRequest | null>(null);
    const [uploading, setUploading] = useState(false);
    const [progress, setProgress] = useState<number | null>(null);
    const [problem, setProblem] = useState<string | null>(null);
    const [announcement, setAnnouncement] = useState('');
    const [removing, setRemoving] = useState<ShownAttachment | null>(null);
    const [busyRemoveId, setBusyRemoveId] = useState<number | null>(null);

    useEffect(() => {
        return () => {
            activeUpload.current?.abort();
            activeUpload.current = null;
        };
    }, []);

    if (paused && attachments.length === 0) return null;

    function resetInput() {
        if (fileInput.current !== null) fileInput.current.value = '';
    }

    function leaveMissingNote() {
        markNotesListStale();
        router.flushAll();
        router.visit('/notes', { replace: true });
    }

    function restoreAttachFocusIfLost() {
        window.requestAnimationFrame(() => {
            const active = document.activeElement;
            if (active === null || active === document.body) {
                attachButton.current?.focus();
            }
        });
    }

    function reloadAttachments(callbacks?: {
        headers?: Record<string, string>;
        onLoaded?: (state: { attachments: ShownAttachment[]; confirmedUpload: string | null }) => void;
        onUnreachable?: () => void;
    }) {
        const only =
            callbacks?.headers !== undefined
                ? ['attachments', 'paused', 'checkedAt', 'confirmedUpload']
                : ['attachments', 'paused', 'checkedAt'];
        router.reload({
            only,
            headers: callbacks?.headers,
            onSuccess: (page) => {
                const props = page.props as {
                    attachments?: ShownAttachment[];
                    confirmedUpload?: string | null;
                };
                callbacks?.onLoaded?.({
                    attachments: props.attachments ?? [],
                    confirmedUpload: props.confirmedUpload ?? null,
                });
            },
            onHttpException: (response: { status: number }) => {
                if (response.status === 401 || response.status === 419) return true;
                if (response.status === 404) {
                    leaveMissingNote();
                    return false;
                }
                callbacks?.onUnreachable?.();
                return false;
            },
            onNetworkError: () => {
                callbacks?.onUnreachable?.();
                return false;
            },
        });
    }

    function recoverUpload(submissionKey: string) {
        setProblem('Couldn’t confirm whether this file attached. Checking OS…');
        reloadAttachments({
            headers: { 'X-Upload-Key': submissionKey },
            onLoaded: ({ confirmedUpload }) => {
                if (confirmedUpload !== null) {
                    pendingKey.current = null;
                    pendingFile.current = null;
                    resetInput();
                    router.flushAll();
                    setProblem(null);
                    setAnnouncement(`Attached ${confirmedUpload}.`);
                    restoreAttachFocusIfLost();
                    return;
                }
                setProblem('Couldn’t attach this file. Try again.');
            },
            onUnreachable: () => {
                setProblem('Couldn’t confirm whether this file attached. Check your connection and try again.');
            },
        });
    }

    function sendFile(file: File, submissionKey: string) {
        setProblem(null);
        setAnnouncement('');
        setUploading(true);
        setProgress(null);

        const xhr = new XMLHttpRequest();
        activeUpload.current = xhr;
        const formData = new FormData();
        formData.append('file', file);
        formData.append('filename', file.name);
        formData.append('submission_key', submissionKey);

        let settled = false;
        function finishUpload() {
            if (settled) return false;
            settled = true;
            if (activeUpload.current === xhr) activeUpload.current = null;
            setUploading(false);
            setProgress(null);
            return true;
        }

        function handleUnconfirmed() {
            if (!finishUpload()) return;
            recoverUpload(submissionKey);
        }

        xhr.open('POST', `/notes/${noteId}/attachments`);
        xhr.setRequestHeader('Accept', 'application/json');
        xhr.setRequestHeader('X-Requested-With', 'XMLHttpRequest');
        xhr.setRequestHeader('X-XSRF-TOKEN', xsrfToken());

        xhr.upload.onprogress = (event) => {
            if (event.lengthComputable && event.total > 0) {
                setProgress(Math.round((event.loaded / event.total) * 100));
            }
        };

        xhr.onload = () => {
            if (!finishUpload()) return;
            if (xhr.status >= 200 && xhr.status < 300) {
                pendingKey.current = null;
                pendingFile.current = null;
                resetInput();
                router.flushAll();
                reloadAttachments({
                    headers: { 'X-Upload-Key': submissionKey },
                    onLoaded: ({ confirmedUpload }) => {
                        setAnnouncement(`Attached ${confirmedUpload ?? file.name}.`);
                        restoreAttachFocusIfLost();
                    },
                    onUnreachable: () => {
                        setProblem('Attached the file, but OS couldn’t refresh the list. Reload to check.');
                    },
                });
                return;
            }
            if (xhr.status === 401 || xhr.status === 419) {
                window.location.reload();
                return;
            }
            resetInput();
            if (xhr.status === 413) {
                pendingKey.current = null;
                pendingFile.current = null;
                setProblem(oversizedMessage(file.size, maxBytes));
                return;
            }
            if (xhr.status === 422) {
                pendingKey.current = null;
                pendingFile.current = null;
                setProblem(readValidationError(xhr.responseText) ?? 'Couldn’t attach this file. Try again.');
                return;
            }
            if (xhr.status === 409) {
                pendingKey.current = null;
                pendingFile.current = null;
                setProblem('Notes was paused on this OS, so nothing was attached.');
                reloadAttachments();
                return;
            }
            if (xhr.status === 404) {
                pendingKey.current = null;
                pendingFile.current = null;
                leaveMissingNote();
                return;
            }
            recoverUpload(submissionKey);
        };

        xhr.onerror = handleUnconfirmed;
        xhr.ontimeout = handleUnconfirmed;
        xhr.onabort = handleUnconfirmed;
        xhr.send(formData);
    }

    function onFileChange(event: ChangeEvent<HTMLInputElement>) {
        const chosen = event.target.files?.[0];
        if (!chosen) return;
        if (chosen.size > maxBytes) {
            resetInput();
            setProblem(oversizedMessage(chosen.size, maxBytes));
            return;
        }
        const key = draftKey();
        pendingKey.current = key;
        pendingFile.current = chosen;
        sendFile(chosen, key);
    }

    function retryPending() {
        if (pendingFile.current === null || pendingKey.current === null || uploading) return;
        sendFile(pendingFile.current, pendingKey.current);
    }

    function recoverRemove(target: ShownAttachment) {
        setProblem('Couldn’t confirm whether this attachment was removed. Checking OS…');
        reloadAttachments({
            onLoaded: ({ attachments: next }) => {
                const stillPresent = next.some((item) => item.id === target.id);
                if (!stillPresent) {
                    router.flushAll();
                    setProblem(null);
                    setAnnouncement(`Removed ${target.filename}.`);
                    restoreAttachFocusIfLost();
                    return;
                }
                setProblem('Couldn’t remove this attachment. Try again.');
            },
            onUnreachable: () => {
                setProblem(
                    'Couldn’t confirm whether this attachment was removed. Check your connection and try again.',
                );
            },
        });
    }

    function confirmRemove() {
        const target = removing;
        if (target === null) return;
        setProblem(null);
        setAnnouncement('');
        setBusyRemoveId(target.id);
        setRemoving(null);
        void fetch(`/notes/${noteId}/attachments/${target.id}`, {
            method: 'DELETE',
            credentials: 'same-origin',
            headers: {
                Accept: 'application/json',
                'X-Requested-With': 'XMLHttpRequest',
                'X-XSRF-TOKEN': xsrfToken(),
            },
        })
            .then((response) => {
                setBusyRemoveId(null);
                if (response.ok) {
                    router.flushAll();
                    reloadAttachments({
                        onLoaded: () => {
                            setAnnouncement(`Removed ${target.filename}.`);
                            restoreAttachFocusIfLost();
                        },
                        onUnreachable: () => {
                            setProblem('Removed the attachment, but OS couldn’t refresh the list. Reload to check.');
                        },
                    });
                    return;
                }
                if (response.status === 401 || response.status === 419) {
                    window.location.reload();
                    return;
                }
                if (response.status === 404) {
                    reloadAttachments({
                        onLoaded: () => {
                            router.flushAll();
                            setAnnouncement(`Removed ${target.filename}.`);
                            restoreAttachFocusIfLost();
                        },
                        onUnreachable: () => {
                            setProblem(
                                'Couldn’t confirm whether this attachment was removed. Check your connection and try again.',
                            );
                        },
                    });
                    return;
                }
                if (response.status === 409) {
                    setProblem('Notes was paused on this OS, so nothing was removed.');
                    reloadAttachments();
                    return;
                }
                recoverRemove(target);
            })
            .catch(() => {
                setBusyRemoveId(null);
                recoverRemove(target);
            });
    }

    return (
        <section
            aria-label="Attachments"
            data-testid="note-attachments"
            className="mt-8 border-t border-neutral-200 pt-5 dark:border-neutral-800"
        >
            <p role="status" aria-live="polite" className="sr-only">
                {announcement}
            </p>
            <div className="flex flex-wrap items-center justify-between gap-2">
                <h2 className="text-[14px] font-semibold tracking-[-0.01em] text-neutral-700 dark:text-neutral-300">
                    Attachments{attachments.length > 0 ? ` (${attachments.length})` : ''}
                </h2>
                {paused ? null : (
                    <div className="flex items-center gap-2">
                        <input
                            ref={fileInput}
                            type="file"
                            tabIndex={-1}
                            aria-hidden="true"
                            data-testid="attachment-input"
                            className="sr-only"
                            disabled={uploading}
                            onChange={onFileChange}
                        />
                        {pendingFile.current !== null && !uploading ? (
                            <Button
                                type="button"
                                onClick={retryPending}
                                className={`min-h-10 rounded-lg border border-neutral-300 px-3 text-[14px] font-medium text-neutral-800 hover:bg-neutral-100 dark:border-neutral-700 dark:text-neutral-200 dark:hover:bg-neutral-800 ${focusRing}`}
                            >
                                Retry upload
                            </Button>
                        ) : null}
                        <Button
                            ref={attachButton}
                            type="button"
                            disabled={uploading}
                            onClick={() => fileInput.current?.click()}
                            className={`min-h-10 rounded-lg border border-neutral-300 px-3 text-[14px] font-medium text-neutral-900 hover:bg-neutral-100 disabled:opacity-50 dark:border-neutral-700 dark:text-neutral-100 dark:hover:bg-neutral-800 ${focusRing}`}
                        >
                            {uploading ? (progress !== null ? `Uploading ${progress}%…` : 'Uploading…') : 'Attach file'}
                        </Button>
                    </div>
                )}
            </div>
            {problem !== null ? (
                <div className="mt-3">
                    <Notice announce>{problem}</Notice>
                </div>
            ) : null}
            {attachments.length > 0 ? (
                <ul className="mt-3 divide-y divide-neutral-200 dark:divide-neutral-800">
                    {attachments.map((item) => (
                        <li
                            key={item.id}
                            data-testid={`attachment-${item.id}`}
                            className="flex flex-wrap items-center justify-between gap-2 py-2.5"
                        >
                            <div className="min-w-0 flex-1">
                                <a
                                    href={`/notes/${noteId}/attachments/${item.id}`}
                                    download={item.filename}
                                    className={`inline-block max-w-full rounded-[4px] text-[15px] leading-[22px] font-medium text-neutral-900 underline-offset-2 [overflow-wrap:anywhere] hover:underline dark:text-neutral-100 ${focusRing}`}
                                >
                                    {item.filename}
                                </a>
                                <p className={`text-[13px] leading-[18px] ${muted}`}>
                                    {formatFileSize(item.sizeBytes)} · {authorName(item.addedBy)} ·{' '}
                                    <time dateTime={item.createdAt}>{bylineTime(item.createdAt, now)}</time>
                                </p>
                            </div>
                            {paused ? null : (
                                <Button
                                    type="button"
                                    disabled={busyRemoveId === item.id}
                                    onClick={(event) => {
                                        removeTrigger.current = event.currentTarget;
                                        setRemoving(item);
                                    }}
                                    aria-label={`Remove ${item.filename}`}
                                    className={`min-h-10 shrink-0 rounded-lg px-2.5 text-[14px] text-danger hover:bg-neutral-100 disabled:opacity-50 dark:text-danger-dark dark:hover:bg-neutral-800 ${focusRing}`}
                                >
                                    Remove
                                </Button>
                            )}
                        </li>
                    ))}
                </ul>
            ) : (
                <p className={`mt-2 text-[14px] leading-[20px] ${muted}`}>
                    No files attached yet. Up to {formatFileSize(maxBytes)} per file.
                </p>
            )}
            <ConfirmAlert
                open={removing !== null}
                onOpenChange={(open) => {
                    if (!open) setRemoving(null);
                }}
                title="Remove this attachment?"
                description={
                    removing !== null ? `This permanently removes ${removing.filename}. There is no trash.` : ''
                }
                confirmLabel="Remove"
                onConfirm={confirmRemove}
                finalFocus={() => (removeTrigger.current?.isConnected ? removeTrigger.current : attachButton.current)}
            />
        </section>
    );
}

function MoreIcon() {
    return (
        <svg aria-hidden="true" viewBox="0 0 20 20" className="size-5" fill="currentColor">
            <circle cx="4.5" cy="10" r="1.5" />
            <circle cx="10" cy="10" r="1.5" />
            <circle cx="15.5" cy="10" r="1.5" />
        </svg>
    );
}
