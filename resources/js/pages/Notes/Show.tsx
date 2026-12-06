import { Head, useRemember } from '@inertiajs/react';
import { Button } from '@ui-sdk/react/button';
import { useEffect } from 'react';
import { SafeMarkdown } from '../../components/markdown';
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
import { BackButton, ChevronLeftIcon, Notice, ScreenLink, focusRing, muted } from '../../components/ui';

interface Props {
    account: number;
    note: ShownNote;
    paused: boolean;
    checkedAt: string;
}

const propertyLink = `rounded-[4px] underline-offset-2 hover:underline ${focusRing}`;

export default function NotesShow({ note, paused, checkedAt }: Props) {
    const now = new Date(checkedAt);
    const [origin] = useRemember<NotesOrigin | null>(peekNotesOrigin(note.id), `notes-origin-${note.id}`);

    useEffect(() => {
        clearPendingNotesOrigin();
    }, []);

    useEffect(() => {
        if (origin === null) return;
        const onPopState = () => armNotesListScroll(origin);
        window.addEventListener('popstate', onPopState);
        return () => window.removeEventListener('popstate', onPopState);
    }, [origin]);

    return (
        <>
            <Head title={note.title} />
            <main data-screen="note" className={notesMain}>
                <div className={notesColumn}>
                    {origin !== null ? (
                        <Button
                            render={<a href={origin.href} />}
                            onClick={(event) => {
                                if (
                                    event.metaKey ||
                                    event.ctrlKey ||
                                    event.shiftKey ||
                                    event.altKey ||
                                    event.button !== 0
                                ) {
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
                    ) : (
                        <BackButton label="Notes" href="/notes" screen="Notes/Index" />
                    )}
                    {paused ? (
                        <div className="mt-2 mb-4">
                            <Notice tone="quiet">Notes are paused on this OS. Your agents can’t reach them.</Notice>
                        </div>
                    ) : null}
                    <article>
                        <h1
                            tabIndex={-1}
                            className="mt-1 text-[clamp(24px,7.5vw,30px)] leading-[1.2] font-bold tracking-[-0.02em] text-balance [overflow-wrap:anywhere] outline-none"
                        >
                            {note.title}
                        </h1>
                        <p className="mt-2.5 flex flex-wrap gap-x-3 gap-y-1 text-[15px] leading-[20px]">
                            <ScreenLink
                                href={notesHref({ space: note.space.id })}
                                screen="Notes/Index"
                                change="leave"
                                onClick={clearPendingNotesOrigin}
                                className={`min-w-0 max-w-full font-medium text-neutral-700 [overflow-wrap:anywhere] dark:text-neutral-300 ${propertyLink}`}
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
                    </article>
                </div>
            </main>
        </>
    );
}
