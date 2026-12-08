import { router } from '@inertiajs/react';
import { memo, useMemo } from 'react';
import { clockTime, daysBetween, shortDate, type Now } from './clock';
import { preloader } from './idle';
import { focusRing, type Status } from './ui';

export const loadNoteEditor = preloader(() => import('./note-editor'));

export function preloadNoteEditor() {
    void loadNoteEditor().catch(() => undefined);
}

export interface NoteSpace {
    id: number;
    name: string;
}

export interface ListedNote {
    id: number;
    title: string;
    excerpt: string;
    space: NoteSpace;
    tags: string[];
    updatedAt: string;
}

export type Byline = { kind: 'you' } | { kind: 'connection'; name: string; status: Status } | { kind: 'removed' };

export interface ShownNote {
    id: number;
    title: string;
    body: string;
    space: NoteSpace;
    tags: string[];
    version: number;
    edited: boolean;
    createdAt: string;
    updatedAt: string;
    createdBy: Byline;
    editedBy: Byline;
}

export interface ShownAttachment {
    id: number;
    filename: string;
    mediaType: string;
    sizeBytes: number;
    createdAt: string;
    addedBy: Byline;
}

export function formatFileSize(bytes: number) {
    const mib = 1024 * 1024;
    const kib = 1024;
    if (bytes >= mib) {
        return bytes % mib === 0 ? `${bytes / mib} MB` : `${(bytes / mib).toFixed(1)} MB`;
    }
    if (bytes >= kib) {
        return `${Math.max(1, Math.round(bytes / kib))} KB`;
    }
    return `${bytes} B`;
}

export interface NoteFilters {
    query: string;
    space: number | null;
    tag: string | null;
}

export const editHeader = 'flex h-11 items-center justify-between gap-3';

export const stickyEditHeader = `${editHeader} sticky top-0 z-20 -mx-[16px] box-content bg-neutral-50 px-[16px] mt-[calc(var(--safe-top)*-1)] pt-[var(--safe-top)] dark:bg-neutral-950`;

const headerButton = `-mx-2 flex h-11 items-center rounded-lg px-2 text-[17px] disabled:opacity-50 ${focusRing}`;

export const headerText = `${headerButton} text-neutral-700 hover:text-neutral-900 dark:text-neutral-300 dark:hover:text-white`;

export const headerStrong = `${headerButton} font-semibold text-neutral-900 hover:text-neutral-700 dark:text-neutral-100 dark:hover:text-white`;

export const notesColumn = 'mx-auto w-full max-w-[640px]';

export const notesMain =
    'px-[calc(var(--safe-left)+16px)] pt-[calc(var(--safe-top)+12px)] pb-[calc(var(--safe-bottom)+32px)] [view-transition-name:screen] roomy:pt-[max(7vh,32px)]';

export type DayGroup = 'Today' | 'Yesterday' | 'Earlier';

export function dayGroup(iso: string, now: Now): DayGroup {
    const days = daysBetween(new Date(iso), now.at, now.zone);
    if (days <= 0) return 'Today';
    if (days === 1) return 'Yesterday';
    return 'Earlier';
}

export function rowTime(iso: string, now: Now) {
    const date = new Date(iso);
    return daysBetween(date, now.at, now.zone) <= 1 ? clockTime(date, now.zone) : shortDate(date, now);
}

export function bylineTime(iso: string, now: Now) {
    const date = new Date(iso);
    const days = daysBetween(date, now.at, now.zone);
    if (days <= 0) return `Today, ${clockTime(date, now.zone)}`;
    if (days === 1) return `Yesterday, ${clockTime(date, now.zone)}`;
    return shortDate(date, now);
}

const statusWords: Record<Status, string | null> = {
    active: null,
    blocked: 'blocked',
    revoked: 'revoked',
    ended: 'expired',
};

export function authorName(byline: Byline) {
    if (byline.kind === 'you') return 'you';
    if (byline.kind === 'removed') return 'a removed connection';
    const word = statusWords[byline.status];
    return word ? `${byline.name} (${word})` : byline.name;
}

export function fold(text: string) {
    return text.normalize('NFKD').replace(/\p{M}/gu, '').toLowerCase();
}

export function searchTerms(query: string) {
    const terms: string[] = [];
    const pattern = /"([^"]*)"?|(\S+)/g;
    let match = pattern.exec(query);
    while (match !== null && terms.length < 8) {
        const term = fold((match[1] ?? match[2] ?? '').replace(/"/g, ' ').trim().replace(/\s+/g, ' '));
        if (term !== '') terms.push(term);
        match = pattern.exec(query);
    }
    return terms;
}

export function containsAll(text: string, terms: string[]) {
    const folded = fold(text);
    return terms.every((term) => folded.includes(term));
}

export const Highlight = memo(function Highlight({ text, terms }: { text: string; terms: string[] }) {
    const pieces = useMemo(() => (terms.length === 0 ? null : highlightedPieces(text, terms)), [text, terms]);
    if (pieces === null) return text;
    return pieces.map((piece, index) =>
        piece.marked ? (
            <mark
                key={index}
                className="rounded-[3px] bg-[oklch(0.93_0.09_95)] text-inherit dark:bg-[oklch(0.42_0.08_90)] dark:text-white"
            >
                {piece.text}
            </mark>
        ) : (
            <span key={index}>{piece.text}</span>
        ),
    );
});

function highlightedPieces(text: string, terms: string[]) {
    const characters = Array.from(text);
    const decomposed = characters.map((character) => character.normalize('NFKD').replace(/\p{M}/gu, ''));
    const origin: number[] = [];
    decomposed.forEach((piece, index) => {
        for (const unit of Array.from(piece.toLowerCase())) {
            void unit;
            origin.push(index);
        }
    });
    const marked = characters.map(() => false);
    const units = Array.from(decomposed.join('').toLowerCase());
    for (const term of terms) {
        const needle = Array.from(term);
        for (let start = 0; start + needle.length <= units.length; start += 1) {
            let hit = true;
            for (let offset = 0; offset < needle.length; offset += 1) {
                if (units[start + offset] !== needle[offset]) {
                    hit = false;
                    break;
                }
            }
            if (!hit) continue;
            for (let offset = 0; offset < needle.length; offset += 1) {
                const at = origin[start + offset];
                if (at !== undefined) marked[at] = true;
            }
        }
    }
    const pieces: { text: string; marked: boolean }[] = [];
    characters.forEach((character, index) => {
        const isMarked = marked[index] ?? false;
        const last = pieces.at(-1);
        if (last && last.marked === isMarked) last.text += character;
        else pieces.push({ text: character, marked: isMarked });
    });
    return pieces;
}

export function notesHref(filters: Partial<NoteFilters>) {
    const search = new URLSearchParams();
    if (filters.query) search.set('query', filters.query);
    if (filters.space !== null && filters.space !== undefined) search.set('space', String(filters.space));
    if (filters.tag) search.set('tag', filters.tag);
    const query = search.toString();
    return query === '' ? '/notes' : `/notes?${query}`;
}

export interface NotesOrigin {
    href: string;
    scrollY: number;
}

let pendingOrigin: { noteId: number; origin: NotesOrigin } | null = null;
let stopScrollRestore: (() => void) | null = null;
let listStale = false;

export function draftKey() {
    if (typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function') {
        return crypto.randomUUID();
    }
    if (typeof crypto !== 'undefined' && typeof crypto.getRandomValues === 'function') {
        const bytes = new Uint8Array(16);
        crypto.getRandomValues(bytes);
        return Array.from(bytes, (byte) => byte.toString(16).padStart(2, '0')).join('');
    }
    return `${Date.now().toString(36)}-${Math.random().toString(36).slice(2)}`;
}

export function markNotesListStale() {
    listStale = true;
}

export function consumeNotesListStale() {
    const stale = listStale;
    listStale = false;
    return stale;
}

export function rememberNotesList(noteId: number) {
    if (typeof window === 'undefined') return;
    listStale = false;
    pendingOrigin = {
        noteId,
        origin: {
            href: `${window.location.pathname}${window.location.search}`,
            scrollY: window.scrollY,
        },
    };
}

export function peekNotesOrigin(noteId: number): NotesOrigin | null {
    return pendingOrigin !== null && pendingOrigin.noteId === noteId ? pendingOrigin.origin : null;
}

export function clearPendingNotesOrigin() {
    pendingOrigin = null;
}

export function armNotesListScroll(origin: NotesOrigin) {
    if (typeof window === 'undefined') return;
    stopScrollRestore?.();
    const stop = router.on('navigate', (event) => {
        stop();
        if (stopScrollRestore === stop) stopScrollRestore = null;
        const current = `${window.location.pathname}${window.location.search}`;
        if (current === origin.href && event.detail.page.component === 'Notes/Index') {
            if (consumeNotesListStale()) {
                router.visit(origin.href, {
                    replace: true,
                    preserveScroll: true,
                });
                return;
            }
            window.requestAnimationFrame(() => window.scrollTo(0, origin.scrollY));
        }
    });
    stopScrollRestore = stop;
}
