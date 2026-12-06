import { Head } from '@inertiajs/react';
import { SafeMarkdown } from '../../components/markdown';
import { authorName, bylineTime, notesColumn, notesHref, notesMain, type ShownNote } from '../../components/notes';
import { BackButton, Notice, ScreenLink, focusRing, muted } from '../../components/ui';

interface Props {
    account: number;
    note: ShownNote;
    paused: boolean;
    checkedAt: string;
}

const propertyLink = `rounded-[4px] underline-offset-2 hover:underline ${focusRing}`;

export default function NotesShow({ note, paused, checkedAt }: Props) {
    const now = new Date(checkedAt);
    return (
        <>
            <Head title={note.title} />
            <main data-screen="note" className={notesMain}>
                <div className={notesColumn}>
                    <BackButton label="Notes" href="/notes" screen="Notes/Index" />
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
                                className={`font-medium text-neutral-700 dark:text-neutral-300 ${propertyLink}`}
                            >
                                {note.space.name}
                            </ScreenLink>
                            {note.tags.map((tag) => (
                                <ScreenLink
                                    key={tag}
                                    href={notesHref({ tag })}
                                    screen="Notes/Index"
                                    change="leave"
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
