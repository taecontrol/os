import { Head, router } from '@inertiajs/react';
import { Button } from '@ui-sdk/react/button';
import { Input, InputClear, InputGroup } from '@ui-sdk/react/input';
import { Menu, MenuContent, MenuItem, MenuTrigger } from '@ui-sdk/react/menu';
import { useEffect, useMemo, useRef, useState } from 'react';
import { useNow, type Now } from '../../components/clock';
import {
    Highlight,
    containsAll,
    dayGroup,
    notesColumn,
    notesMain,
    preloadNoteEditor,
    rememberNotesList,
    rowTime,
    searchTerms,
    type DayGroup,
    type ListedNote,
    type NoteFilters,
    type NoteSpace,
} from '../../components/notes';
import {
    BackButton,
    ChevronDownIcon,
    ChevronRightIcon,
    LargeTitle,
    Notice,
    PlusIcon,
    ScreenLink,
    SectionLabel,
    card,
    focusRing,
    insetDivider,
    muted,
    primaryButton,
    quietButton,
    secondaryButton,
} from '../../components/ui';
import { sessionRefused } from '../../components/csrf';

interface Props {
    account: number;
    notes: ListedNote[];
    nextCursor: string | null;
    total: number;
    spaces: NoteSpace[];
    tags: string[];
    filters: NoteFilters;
    paused: boolean;
    checkedAt: string;
}

const searchDelay = 250;
const groupOrder: DayGroup[] = ['Today', 'Yesterday', 'Earlier'];

function parameters(filters: NoteFilters) {
    const result: Record<string, string | number> = {};
    if (filters.query.trim() !== '') result.query = filters.query;
    if (filters.space !== null) result.space = filters.space;
    if (filters.tag !== null) result.tag = filters.tag;
    return result;
}

export default function NotesIndex(props: Props) {
    return <NotesScreen key={props.account} {...props} />;
}

function NotesScreen({ notes, nextCursor, total, spaces, tags, filters, paused, checkedAt }: Props) {
    const [query, setQuery] = useState(filters.query);
    const [filterFailed, setFilterFailed] = useState(false);
    const [loadingMore, setLoadingMore] = useState(false);
    const [loadMoreFailed, setLoadMoreFailed] = useState(false);
    const draftRef = useRef<NoteFilters>(filters);
    const pending = useRef<number | null>(null);
    const searchBox = useRef<HTMLDivElement | null>(null);
    const now = useNow(checkedAt);
    const terms = useMemo(() => searchTerms(filters.query), [filters.query]);

    useEffect(() => {
        if (pending.current !== null) return;
        draftRef.current = filters;
        setQuery(filters.query);
    }, [filters.query, filters.space, filters.tag]);

    useEffect(() => {
        function cancelPending() {
            if (pending.current === null) return;
            window.clearTimeout(pending.current);
            pending.current = null;
        }
        window.addEventListener('popstate', cancelPending);
        return () => {
            window.removeEventListener('popstate', cancelPending);
            cancelPending();
        };
    }, []);

    function applyFilters(next: NoteFilters) {
        setFilterFailed(false);
        router.get('/notes', parameters(next), {
            only: ['notes', 'nextCursor', 'spaces', 'tags', 'filters', 'paused', 'checkedAt'],
            preserveState: true,
            preserveScroll: true,
            replace: true,
            onHttpException: (response: { status: number; headers: Record<string, string> }) => {
                if (sessionRefused(response)) return true;
                draftRef.current = { ...filters, query: draftRef.current.query };
                setFilterFailed(true);
                return false;
            },
            onNetworkError: () => {
                draftRef.current = { ...filters, query: draftRef.current.query };
                setFilterFailed(true);
                return false;
            },
        });
    }

    function search(next: string) {
        draftRef.current = { ...draftRef.current, query: next };
        setQuery(next);
        if (pending.current !== null) window.clearTimeout(pending.current);
        pending.current = window.setTimeout(() => {
            pending.current = null;
            applyFilters(draftRef.current);
        }, searchDelay);
    }

    function choose(change: Partial<NoteFilters>) {
        if (pending.current !== null) {
            window.clearTimeout(pending.current);
            pending.current = null;
        }
        const updated = { ...draftRef.current, ...change };
        draftRef.current = updated;
        if (change.query !== undefined) setQuery(change.query);
        applyFilters(updated);
    }

    function clearAll() {
        choose({ query: '', space: null, tag: null });
        searchBox.current?.querySelector('input')?.focus();
    }

    function loadMore() {
        if (nextCursor === null || loadingMore) return;
        setLoadingMore(true);
        setLoadMoreFailed(false);
        let succeeded = false;
        router.get(
            '/notes',
            { ...parameters(filters), cursor: nextCursor },
            {
                only: ['notes', 'nextCursor', 'spaces', 'tags', 'filters', 'paused', 'checkedAt'],
                preserveState: true,
                preserveScroll: true,
                preserveUrl: true,
                onSuccess: () => {
                    succeeded = true;
                },
                onHttpException: (response: { status: number; headers: Record<string, string> }) => {
                    if (sessionRefused(response)) return true;
                    setLoadMoreFailed(true);
                    return false;
                },
                onNetworkError: () => {
                    setLoadMoreFailed(true);
                    return false;
                },
                onFinish: () => {
                    setLoadingMore(false);
                    if (succeeded) {
                        router.replace({
                            url: `${window.location.pathname}${window.location.search}`,
                            preserveScroll: true,
                            preserveState: true,
                        });
                    }
                },
            },
        );
    }

    const groups = useMemo(
        () =>
            groupOrder
                .map((label) => ({ label, items: notes.filter((note) => dayGroup(note.updatedAt, now) === label) }))
                .filter((group) => group.items.length > 0),
        [notes, now],
    );
    const activeSpace = spaces.find((space) => space.id === filters.space) ?? null;
    const shownSpace = activeSpace?.name ?? (filters.space !== null ? 'Unavailable Space' : null);
    const canWrite = !paused && spaces.length > 0;
    const newNoteHref = activeSpace !== null ? `/notes/new?space=${activeSpace.id}` : '/notes/new';

    return (
        <>
            <Head title="Notes" />
            <main data-screen="notes" className={notesMain}>
                <div className={notesColumn}>
                    <div className="flex h-11 items-center justify-between gap-3">
                        <BackButton label="OS" href="/" screen="Home" />
                        {canWrite && total > 0 ? (
                            <Button
                                render={
                                    <ScreenLink
                                        href={newNoteHref}
                                        screen="Notes/New"
                                        change="enter"
                                        onPointerEnter={preloadNoteEditor}
                                        onPointerDown={preloadNoteEditor}
                                        onFocus={preloadNoteEditor}
                                    />
                                }
                                className={`-mr-2 flex h-11 items-center gap-1 rounded-lg px-2 text-[17px] font-semibold text-neutral-900 hover:text-neutral-700 dark:text-neutral-100 dark:hover:text-white ${focusRing}`}
                            >
                                <PlusIcon />
                                New note
                            </Button>
                        ) : null}
                    </div>
                    <LargeTitle>Notes</LargeTitle>
                    {paused ? (
                        <div className="mt-4">
                            <Notice>Notes are paused on this OS. Your agents can’t reach them.</Notice>
                        </div>
                    ) : null}
                    {total === 0 ? (
                        <div data-testid="notes-empty" className={`mt-6 px-4 py-6 text-center ${card}`}>
                            <h2 className="text-[16px] font-semibold">No notes yet</h2>
                            <p className={`mt-1 text-[14px] leading-[19px] text-pretty ${muted}`}>
                                {paused
                                    ? 'Agents add notes to the Spaces you open to them.'
                                    : spaces.length === 0
                                      ? 'Every note lives in a Space. Create a Space first.'
                                      : 'Write one yourself, or let your agents add notes to the Spaces you open to them.'}
                            </p>
                            {canWrite ? (
                                <Button
                                    render={
                                        <ScreenLink
                                            href={newNoteHref}
                                            screen="Notes/New"
                                            change="enter"
                                            onPointerEnter={preloadNoteEditor}
                                            onPointerDown={preloadNoteEditor}
                                            onFocus={preloadNoteEditor}
                                        />
                                    }
                                    className={`${primaryButton} mx-auto mt-4 !w-auto px-5`}
                                >
                                    <PlusIcon />
                                    New note
                                </Button>
                            ) : !paused ? (
                                <Button
                                    render={<ScreenLink href="/spaces" screen="Spaces" change="enter" />}
                                    className={`${primaryButton} mx-auto mt-4 !w-auto px-5`}
                                >
                                    Go to Spaces
                                </Button>
                            ) : null}
                        </div>
                    ) : (
                        <>
                            <div ref={searchBox} role="search" className="mt-4">
                                <InputGroup className="flex h-11 items-center gap-2 rounded-[10px] bg-white px-3 ring-1 ring-black/[0.09] has-[input:focus-visible]:ring-2 has-[input:focus-visible]:ring-neutral-900 dark:bg-neutral-900 dark:ring-white/[0.1] dark:has-[input:focus-visible]:ring-neutral-100">
                                    <SearchIcon />
                                    <Input
                                        type="search"
                                        value={query}
                                        onValueChange={(value) => search(value)}
                                        placeholder="Search"
                                        aria-label="Search notes"
                                        autoComplete="off"
                                        spellCheck={false}
                                        enterKeyHint="search"
                                        className="h-full min-w-0 flex-1 bg-transparent text-[16px] text-neutral-900 outline-none placeholder:text-neutral-400 dark:text-neutral-100 dark:placeholder:text-neutral-500 [&::-webkit-search-cancel-button]:hidden"
                                    />
                                    <InputClear
                                        aria-label="Clear search"
                                        className={`-mr-1.5 grid size-8 shrink-0 place-items-center rounded-full text-neutral-500 hover:bg-neutral-100 dark:text-neutral-400 dark:hover:bg-neutral-800 ${focusRing}`}
                                    >
                                        <CloseIcon />
                                    </InputClear>
                                </InputGroup>
                            </div>
                            <div className="mt-2.5 flex flex-wrap gap-2">
                                <FilterChip
                                    name="Space"
                                    shown={shownSpace}
                                    empty="All Spaces"
                                    options={spaces.map((space) => ({ value: String(space.id), label: space.name }))}
                                    onChoose={(value) => choose({ space: value === null ? null : Number(value) })}
                                />
                                {tags.length > 0 || filters.tag !== null ? (
                                    <FilterChip
                                        name="Tag"
                                        shown={filters.tag === null ? null : `#${filters.tag}`}
                                        empty="All tags"
                                        options={tags.map((tag) => ({ value: tag, label: `#${tag}` }))}
                                        onChoose={(value) => choose({ tag: value })}
                                    />
                                ) : null}
                            </div>
                            {filterFailed ? (
                                <div className="mt-3">
                                    <Notice announce>Couldn’t update notes. Try again.</Notice>
                                </div>
                            ) : null}
                            {notes.length === 0 ? (
                                <div className="mt-8 flex flex-col items-center gap-2 text-center">
                                    <p role="status" className="text-[16px] font-semibold">
                                        No matches
                                    </p>
                                    <Button onClick={clearAll} className={`${quietButton} !w-auto px-4`}>
                                        Clear all
                                    </Button>
                                </div>
                            ) : (
                                <>
                                    {groups.map((group) => (
                                        <section key={group.label} aria-label={group.label}>
                                            <SectionLabel>{group.label}</SectionLabel>
                                            <div className={`overflow-hidden ${card}`}>
                                                {group.items.map((note) => (
                                                    <NoteRow
                                                        key={note.id}
                                                        note={note}
                                                        terms={terms}
                                                        showSpace={filters.space === null}
                                                        now={now}
                                                    />
                                                ))}
                                            </div>
                                        </section>
                                    ))}
                                    {nextCursor !== null ? (
                                        <div className="mt-4 space-y-2">
                                            {loadMoreFailed ? (
                                                <Notice announce>Couldn’t load more notes. Try again.</Notice>
                                            ) : null}
                                            <Button
                                                onClick={loadMore}
                                                disabled={loadingMore}
                                                className={secondaryButton}
                                            >
                                                {loadingMore ? 'Loading…' : 'Load more'}
                                            </Button>
                                        </div>
                                    ) : null}
                                </>
                            )}
                        </>
                    )}
                </div>
            </main>
        </>
    );
}

function NoteRow({ note, terms, showSpace, now }: { note: ListedNote; terms: string[]; showSpace: boolean; now: Now }) {
    const excerpt = terms.length > 0 && !containsAll(note.title, terms) && note.excerpt !== '' ? note.excerpt : null;
    return (
        <ScreenLink
            href={`/notes/${note.id}`}
            screen="Notes/Show"
            change="enter"
            data-note={note.id}
            onClick={() => rememberNotesList(note.id)}
            className={`${insetDivider} flex items-center gap-3 px-4 py-3 not-first:before:left-4 outline-none transition-colors duration-150 hover:bg-neutral-50 focus-visible:shadow-[inset_0_0_0_2px_var(--color-neutral-500)] active:bg-neutral-100 dark:hover:bg-neutral-800/60 dark:focus-visible:shadow-[inset_0_0_0_2px_var(--color-neutral-400)] dark:active:bg-neutral-800 tight:px-3`}
        >
            <span className="min-w-0 flex-1">
                <span className="block text-[16px] leading-[21px] font-medium [overflow-wrap:anywhere]">
                    <Highlight text={note.title} terms={terms} />
                </span>
                {excerpt !== null ? (
                    <span
                        className={`mt-0.5 line-clamp-2 block text-[14px] leading-[19px] [overflow-wrap:anywhere] ${muted}`}
                    >
                        <Highlight text={excerpt} terms={terms} />
                    </span>
                ) : null}
                <span className={`mt-1 flex items-baseline gap-x-2 text-[13px] leading-[18px] ${muted}`}>
                    <span className="flex min-w-0 flex-1 flex-wrap gap-x-2">
                        {showSpace ? (
                            <span className="font-medium text-neutral-700 [overflow-wrap:anywhere] dark:text-neutral-300">
                                {note.space.name}
                            </span>
                        ) : null}
                        {note.tags.map((tag) => (
                            <span key={tag} className="[overflow-wrap:anywhere]">
                                #{tag}
                            </span>
                        ))}
                    </span>
                    <time dateTime={note.updatedAt} className="shrink-0 tabular-nums">
                        {rowTime(note.updatedAt, now)}
                    </time>
                </span>
            </span>
            <ChevronRightIcon />
        </ScreenLink>
    );
}

function FilterChip({
    name,
    shown,
    empty,
    options,
    onChoose,
}: {
    name: string;
    shown: string | null;
    empty: string;
    options: { value: string; label: string }[];
    onChoose: (value: string | null) => void;
}) {
    const chip = `flex h-9 items-center gap-1.5 rounded-lg text-[15px] font-medium select-none ${focusRing}`;
    return (
        <span className="flex">
            <Menu onAction={(value) => onChoose(value === '' ? null : value)}>
                <MenuTrigger
                    aria-label={`${name}: ${shown ?? empty}`}
                    className={
                        shown === null
                            ? `${chip} bg-white px-3 text-neutral-900 ring-1 ring-black/[0.09] hover:bg-neutral-50 dark:bg-neutral-900 dark:text-neutral-100 dark:ring-white/[0.1] dark:hover:bg-neutral-800`
                            : `${chip} max-w-[60vw] rounded-r-none bg-neutral-900 pr-1.5 pl-3 text-white dark:bg-neutral-100 dark:text-neutral-900`
                    }
                >
                    <span className="truncate">{shown ?? empty}</span>
                    {shown === null ? <ChevronDownIcon /> : null}
                </MenuTrigger>
                <MenuContent
                    align="start"
                    sideOffset={6}
                    collisionPadding={16}
                    className="z-50 max-h-[min(360px,var(--available-height))] max-w-[min(320px,calc(100vw-32px))] min-w-[200px] overflow-y-auto rounded-[12px] bg-white p-1.5 shadow-[0_8px_30px_rgb(0_0_0/0.14)] ring-1 ring-black/[0.07] outline-none dark:bg-neutral-900 dark:ring-white/[0.1]"
                >
                    <MenuItem value="" className={menuItem}>
                        {empty}
                    </MenuItem>
                    {options.map((option) => (
                        <MenuItem key={option.value} value={option.value} className={menuItem}>
                            {option.label}
                        </MenuItem>
                    ))}
                </MenuContent>
            </Menu>
            {shown !== null ? (
                <Button
                    onClick={() => onChoose(null)}
                    aria-label={`Clear ${name} filter`}
                    className={`grid h-9 w-8 place-items-center rounded-r-lg bg-neutral-900 pr-1 text-white/80 hover:text-white dark:bg-neutral-100 dark:text-neutral-900/70 dark:hover:text-neutral-900 ${focusRing}`}
                >
                    <CloseIcon />
                </Button>
            ) : null}
        </span>
    );
}

const menuItem =
    'flex min-h-10 cursor-default items-center rounded-lg px-3 py-2 text-[15px] leading-[20px] text-neutral-900 [overflow-wrap:anywhere] outline-none select-none data-highlighted:bg-neutral-100 dark:text-neutral-100 dark:data-highlighted:bg-neutral-800';

function SearchIcon() {
    return (
        <svg
            aria-hidden="true"
            viewBox="0 0 20 20"
            className="size-[18px] shrink-0 text-neutral-400 dark:text-neutral-500"
            fill="none"
            stroke="currentColor"
            strokeWidth={1.8}
            strokeLinecap="round"
        >
            <circle cx="9" cy="9" r="5.5" />
            <path d="m13.2 13.2 3.3 3.3" />
        </svg>
    );
}

function CloseIcon() {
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
            <path d="m4 4 8 8M12 4l-8 8" />
        </svg>
    );
}
