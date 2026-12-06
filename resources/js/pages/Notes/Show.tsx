import { Head, router, useForm, useRemember } from '@inertiajs/react';
import { Button } from '@ui-sdk/react/button';
import { Menu, MenuContent, MenuItem, MenuTrigger } from '@ui-sdk/react/menu';
import { useEffect, useRef, useState, type KeyboardEvent, type ReactNode } from 'react';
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
} from '../../components/note-form';
import {
    armNotesListScroll,
    authorName,
    bylineTime,
    clearPendingNotesOrigin,
    notesColumn,
    notesHref,
    notesMain,
    peekNotesOrigin,
    type NotesOrigin,
    type ShownNote,
} from '../../components/notes';
import { ConfirmAlert } from '../../components/overlays';
import { BackButton, ChevronLeftIcon, Notice, ScreenLink, focusRing, muted } from '../../components/ui';

interface Props {
    account: number;
    note: ShownNote;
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

function NoteScreen({ note, tags, paused, checkedAt }: Props) {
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
                setDeleteProblem(
                    response.status === 409
                        ? 'Notes was paused on this OS, so nothing was deleted.'
                        : response.status === 404
                          ? 'This note was already deleted.'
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
                        <NoteEditing note={note} suggestions={tags ?? []} byline={byline} onClose={stopEditing} />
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
                                {byline}
                            </article>
                        </>
                    )}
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

function NoteEditing({
    note,
    suggestions,
    byline,
    onClose,
}: {
    note: ShownNote;
    suggestions: string[];
    byline: ReactNode;
    onClose: () => void;
}) {
    const [startBody] = useState(note.body);
    const [base, setBase] = useState(note.version);
    const [bodyTouched, setBodyTouched] = useState(false);
    const [problem, setProblem] = useState<Problem | null>(null);
    const [discarding, setDiscarding] = useState(false);
    const body = useRef<NoteBodyHandle | null>(null);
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

    function failed(response: { status: number }) {
        if (response.status === 401 || response.status === 419) return true;
        setProblem(response.status === 409 ? 'paused' : response.status === 404 ? 'gone' : 'failed');
        return false;
    }

    function save(version: number) {
        if (form.processing) return;
        setProblem(null);
        form.transform((data) => ({
            title: data.title,
            tags: data.tags,
            body: draftBody(),
            expected_version: version,
        }));
        form.patch(`/notes/${note.id}`, {
            preserveScroll: true,
            preserveState: 'errors',
            onSuccess: () => router.flushAll(),
            onHttpException: failed,
            onNetworkError: () => {
                setProblem('failed');
                return false;
            },
        });
    }

    function saveAsNew() {
        if (form.processing) return;
        setProblem(null);
        form.transform((data) => ({
            space: data.space,
            title: data.title,
            tags: data.tags,
            body: draftBody(),
        }));
        form.post('/notes', {
            onSuccess: () => router.flushAll(),
            onHttpException: (response: { status: number }) => {
                if (response.status === 401 || response.status === 419) return true;
                setProblem(response.status === 409 ? 'paused' : 'failed');
                return false;
            },
            onNetworkError: () => {
                setProblem('failed');
                return false;
            },
        });
    }

    function cancel() {
        if (form.isDirty || bodyTouched) setDiscarding(true);
        else onClose();
    }

    function onKeyDown(event: KeyboardEvent<HTMLDivElement>) {
        if ((event.metaKey || event.ctrlKey) && (event.key === 'Enter' || event.key.toLowerCase() === 's')) {
            event.preventDefault();
            save(base);
        }
    }

    const theirName = authorName(note.editedBy);
    const who = theirName === 'you' ? 'You' : theirName;

    return (
        <div data-editing="" onKeyDown={onKeyDown}>
            <div className={stickyEditHeader}>
                <Button onClick={cancel} className={headerText}>
                    Cancel
                </Button>
                <Button onClick={() => save(base)} disabled={form.processing} className={headerStrong}>
                    {form.processing ? 'Saving…' : 'Save'}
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
                    {problem === 'gone' ? (
                        <Button
                            onClick={saveAsNew}
                            disabled={form.processing}
                            className={`h-9 rounded-lg bg-neutral-900 px-3 text-[15px] font-semibold text-white hover:bg-neutral-800 dark:bg-neutral-100 dark:text-neutral-900 ${focusRing}`}
                        >
                            Save as a new note
                        </Button>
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
                    tags={form.data.tags}
                    onChange={(next) => {
                        form.setData('tags', next);
                        form.clearErrors('tags');
                    }}
                    suggestions={suggestions}
                    error={errors.tags}
                    leading={
                        <span className="mr-1.5 font-medium text-neutral-700 [overflow-wrap:anywhere] dark:text-neutral-300">
                            {note.space.name}
                        </span>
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
                {byline}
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

function MoreIcon() {
    return (
        <svg aria-hidden="true" viewBox="0 0 20 20" className="size-5" fill="currentColor">
            <circle cx="4.5" cy="10" r="1.5" />
            <circle cx="10" cy="10" r="1.5" />
            <circle cx="15.5" cy="10" r="1.5" />
        </svg>
    );
}
