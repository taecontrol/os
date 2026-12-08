import { Head, router, useForm } from '@inertiajs/react';
import { Button } from '@ui-sdk/react/button';
import { Menu, MenuContent, MenuItem, MenuTrigger } from '@ui-sdk/react/menu';
import { useRef, useState, type KeyboardEvent } from 'react';
import {
    FieldError,
    NoteBody,
    TagEditor,
    TitleField,
    type NoteBodyHandle,
    type TagEditorHandle,
} from '../../components/note-form';
import {
    draftKey,
    editHeader,
    headerStrong,
    headerText,
    notesColumn,
    notesMain,
    stickyEditHeader,
    type NoteSpace,
} from '../../components/notes';
import { screenChange } from '../../components/motion';
import { ConfirmAlert } from '../../components/overlays';
import {
    BackButton,
    ChevronDownIcon,
    LargeTitle,
    Notice,
    ScreenLink,
    card,
    focusRing,
    muted,
    primaryButton,
} from '../../components/ui';
import { sessionRefused } from '../../components/csrf';

interface Props {
    account: number;
    space: number | null;
    spaces: NoteSpace[];
    tags: string[];
    paused: boolean;
}

type Problem = 'paused' | 'failed';

const problems: Record<Problem, string> = {
    paused: 'Notes was paused on this OS, so the note wasn’t saved. Your draft is still here.',
    failed: 'Couldn’t save the note. Check your connection and try again. Your draft is still here.',
};

export default function NotesNew(props: Props) {
    return <NewNoteScreen key={props.account} {...props} />;
}

function NewNoteScreen({ space, spaces, tags, paused }: Props) {
    if (paused || spaces.length === 0 || space === null) {
        return (
            <>
                <Head title="New note" />
                <main data-screen="new-note" className={notesMain}>
                    <div className={notesColumn}>
                        <div className={editHeader}>
                            <BackButton label="Notes" href="/notes" screen="Notes/Index" />
                        </div>
                        <LargeTitle>New note</LargeTitle>
                        {paused ? (
                            <div className="mt-4">
                                <Notice>Notes are paused on this OS, so you can’t add notes right now.</Notice>
                            </div>
                        ) : (
                            <div className={`mt-6 px-4 py-6 text-center ${card}`}>
                                <h2 className="text-[16px] font-semibold">Create a Space first</h2>
                                <p className={`mt-1 text-[14px] leading-[19px] text-pretty ${muted}`}>
                                    Every note lives in a Space.
                                </p>
                                <Button
                                    render={<ScreenLink href="/spaces" screen="Spaces" change="enter" />}
                                    className={`${primaryButton} mx-auto mt-4 !w-auto px-5`}
                                >
                                    Go to Spaces
                                </Button>
                            </div>
                        )}
                    </div>
                </main>
            </>
        );
    }

    return <NewNoteForm space={space} spaces={spaces} tags={tags} />;
}

function NewNoteForm({ space, spaces, tags }: { space: number; spaces: NoteSpace[]; tags: string[] }) {
    const form = useForm({ space, title: '', tags: [] as string[], body: '' });
    const body = useRef<NoteBodyHandle | null>(null);
    const tagEditor = useRef<TagEditorHandle | null>(null);
    const submissionKey = useRef(draftKey());
    const [bodyTouched, setBodyTouched] = useState(false);
    const [problem, setProblem] = useState<Problem | null>(null);
    const [discarding, setDiscarding] = useState(false);
    const errors = form.errors as Partial<Record<'space' | 'title' | 'tags' | 'body', string>>;
    const chosen = spaces.find((listed) => listed.id === form.data.space);

    function save() {
        if (form.processing) return;
        const committed = tagEditor.current?.commit();
        if (committed && !committed.ok) return;
        const nextTags = committed ? committed.tags : form.data.tags;
        setProblem(null);
        form.transform((data) => ({
            ...data,
            tags: nextTags,
            body: bodyTouched && body.current !== null ? body.current.markdown() : '',
            submission_key: submissionKey.current,
        }));
        form.post('/notes', {
            onSuccess: () => router.flushAll(),
            onHttpException: (response: { status: number; headers: Record<string, string> }) => {
                if (sessionRefused(response)) return true;
                setProblem(response.status === 409 ? 'paused' : 'failed');
                return false;
            },
            onNetworkError: () => {
                setProblem('failed');
                return false;
            },
        });
    }

    function leave() {
        router.visit('/notes', { viewTransition: screenChange('leave') });
    }

    function cancel() {
        if (form.data.title.trim() !== '' || form.data.tags.length > 0 || bodyTouched) setDiscarding(true);
        else leave();
    }

    function onKeyDown(event: KeyboardEvent<HTMLDivElement>) {
        if ((event.metaKey || event.ctrlKey) && (event.key === 'Enter' || event.key.toLowerCase() === 's')) {
            event.preventDefault();
            event.stopPropagation();
            save();
        }
    }

    return (
        <>
            <Head title="New note" />
            <main data-screen="new-note" className={notesMain}>
                <div className={notesColumn} data-editing="" onKeyDownCapture={onKeyDown}>
                    <div className={stickyEditHeader}>
                        <Button onClick={cancel} className={headerText}>
                            Cancel
                        </Button>
                        <Button onClick={save} disabled={form.processing} className={headerStrong}>
                            {form.processing ? 'Saving…' : 'Save'}
                        </Button>
                    </div>
                    {problem !== null ? (
                        <div className="mt-2 mb-4">
                            <Notice announce>{problems[problem]}</Notice>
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
                            suggestions={tags}
                            error={errors.tags}
                            leading={
                                <Menu
                                    onAction={(value) => {
                                        form.setData('space', Number(value));
                                        form.clearErrors('space');
                                    }}
                                >
                                    <MenuTrigger
                                        aria-label={`Space: ${chosen?.name ?? 'Choose a Space'}`}
                                        className={`mr-1.5 flex h-7 max-w-[60vw] items-center gap-1 rounded-md bg-white pr-1.5 pl-2.5 font-medium text-neutral-800 ring-1 ring-black/[0.09] select-none hover:bg-neutral-50 dark:bg-neutral-900 dark:text-neutral-200 dark:ring-white/[0.1] dark:hover:bg-neutral-800 ${focusRing}`}
                                    >
                                        <span className="truncate">{chosen?.name ?? 'Choose a Space'}</span>
                                        <ChevronDownIcon />
                                    </MenuTrigger>
                                    <MenuContent
                                        align="start"
                                        sideOffset={6}
                                        collisionPadding={16}
                                        className="z-50 max-h-[min(360px,var(--available-height))] max-w-[min(320px,calc(100vw-32px))] min-w-[200px] overflow-y-auto rounded-[12px] bg-white p-1.5 shadow-[0_8px_30px_rgb(0_0_0/0.14)] ring-1 ring-black/[0.07] outline-none dark:bg-neutral-900 dark:ring-white/[0.1]"
                                    >
                                        {spaces.map((listed) => (
                                            <MenuItem
                                                key={listed.id}
                                                value={String(listed.id)}
                                                className="flex min-h-10 cursor-default items-center gap-3 rounded-lg px-3 py-2 text-[15px] leading-[20px] text-neutral-900 [overflow-wrap:anywhere] outline-none select-none data-highlighted:bg-neutral-100 dark:text-neutral-100 dark:data-highlighted:bg-neutral-800"
                                            >
                                                <span className="flex-1">{listed.name}</span>
                                                {listed.id === form.data.space ? <CheckMark /> : null}
                                            </MenuItem>
                                        ))}
                                    </MenuContent>
                                </Menu>
                            }
                        />
                        {errors.space !== undefined ? <FieldError>{errors.space}</FieldError> : null}
                        <NoteBody
                            ref={body}
                            initial=""
                            onChange={() => setBodyTouched(true)}
                            error={errors.body}
                            placeholder="Write in Markdown"
                        />
                    </article>
                </div>
            </main>
            <ConfirmAlert
                open={discarding}
                onOpenChange={setDiscarding}
                title="Discard this note?"
                description="What you wrote won’t be saved."
                confirmLabel="Discard"
                onConfirm={leave}
            />
        </>
    );
}

function CheckMark() {
    return (
        <svg
            aria-hidden="true"
            viewBox="0 0 16 16"
            className="size-4"
            fill="none"
            stroke="currentColor"
            strokeWidth={2}
            strokeLinecap="round"
            strokeLinejoin="round"
        >
            <path d="m3.5 8.5 3 3 6-7" />
        </svg>
    );
}
