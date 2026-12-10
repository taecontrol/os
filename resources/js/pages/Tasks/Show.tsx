import { Head } from '@inertiajs/react';
import { Button } from '@ui-sdk/react/button';
import { useState } from 'react';
import { useNow } from '../../components/clock';
import { RefreshFailed, useFreshScreen } from '../../components/freshness';
import { bylineTime } from '../../components/notes';
import { AnswerForm, CloseTask, CommentForm, MoveOrDrop, Receipt } from '../../components/task-actions';
import {
    Label,
    Mono,
    RowText,
    Section,
    TaskIcon,
    dayOfMonth,
    dueWord,
    hairline,
    insetFocus,
    initials,
    itemDivider,
    ownerInitials,
    ownerName,
    plural,
    rowBase,
    rowHover,
    statusName,
    tasksColumn,
    tasksMain,
    warmText,
    weekday,
    authorName,
    type Byline,
    type ListedTask,
    type TaskStatus,
} from '../../components/tasks';
import { BackButton, Notice, card, muted } from '../../components/ui';

type LinkKind = 'pull_request' | 'issue' | 'ticket' | 'thread' | 'other';
type EntryKind = 'created' | 'comment' | 'status' | 'moved' | 'edited' | 'linked';

interface TaskLinkRecord {
    kind: LinkKind;
    url: string;
    title: string;
}

interface Entry {
    id: number;
    kind: EntryKind;
    by: Byline;
    body: string | null;
    fromStatus: TaskStatus | null;
    toStatus: TaskStatus | null;
    createdAt: string;
}

interface ShownTask extends ListedTask {
    cycleStartsOn: string;
    createdAt: string;
    links: TaskLinkRecord[];
    timeline: Entry[];
}

interface Props {
    account: number;
    task: ShownTask;
    today: string;
    paused: boolean;
    checkedAt: string;
}

const visibleEntries = 4;

const linkKinds: Record<LinkKind, string> = {
    pull_request: 'GitHub pull request',
    issue: 'GitHub issue',
    ticket: 'Jira ticket',
    thread: 'Coding-agent thread',
    other: 'Link',
};

const statusSentences: Record<TaskStatus, string> = {
    to_do: 'Moved it back to To do.',
    in_progress: 'Started on it.',
    waiting_on_you: 'Asked you a question.',
    done: 'Marked it done.',
    dropped: 'Dropped it.',
};

function via(by: Byline) {
    if (by.kind === 'you' || by.agent === null || by.connection === null) return null;
    return by.connection;
}

function fieldsSentence(body: string | null) {
    const fields = (body ?? '').split(', ').filter(Boolean);
    if (fields.length === 0) return 'Changed the task.';
    const named = fields.length === 1 ? fields[0] : `${fields.slice(0, -1).join(', ')} and ${fields.at(-1)}`;
    return `Changed the ${named}.`;
}

function entryText(entry: Entry): { status: string | null; body: string | null } {
    switch (entry.kind) {
        case 'created':
            return { status: 'Created this task.', body: null };
        case 'comment':
            return { status: null, body: entry.body };
        case 'status':
            if (entry.by.kind === 'you' && entry.fromStatus === 'waiting_on_you' && entry.toStatus === 'in_progress') {
                return { status: 'Answered. Back to In progress.', body: null };
            }
            return {
                status: entry.toStatus ? statusSentences[entry.toStatus] : 'Changed the status.',
                body: entry.body,
            };
        case 'moved':
            return { status: 'Moved it into this cycle.', body: entry.body };
        case 'edited':
            return { status: fieldsSentence(entry.body), body: null };
        case 'linked':
            return { status: `Added ${(entry.body ?? '').split('\n').filter(Boolean).join(', ')}.`, body: null };
    }
}

export default function TasksShow(props: Props) {
    return <TaskScreen key={`${props.account}:${props.task.id}`} {...props} />;
}

function backTo(task: ShownTask): [string, string] {
    if (task.placement === 'closed') return ['History', '/tasks?view=history'];
    if (task.placement === 'next') return ['Next cycle', '/tasks?view=next'];
    return ['This cycle', '/tasks'];
}

function TaskScreen({ task, today, paused, checkedAt }: Props) {
    const [showAll, setShowAll] = useState(false);
    const [receipt, setReceipt] = useState<string | null>(null);
    const leftover = task.placement === 'last';
    const open = task.placement !== 'closed';
    const asker = task.question ? authorName(task.question.by) : ownerName(task.owner);
    const now = useNow(checkedAt);
    const { refreshFailed } = useFreshScreen();
    const [backLabel, backHref] = backTo(task);
    const waiting = task.status === 'waiting_on_you';
    const where =
        task.dueOn !== null
            ? `${dueWord(task.dueOn, today)} · ${weekday(task.dueOn)} ${dayOfMonth(task.dueOn)}`
            : task.placement === 'last'
              ? 'From last cycle'
              : task.placement === 'next'
                ? 'Next cycle'
                : null;
    const hidden = !showAll && task.timeline.length > visibleEntries + 1 ? task.timeline.length - visibleEntries : 0;
    const entries = task.timeline.slice(hidden);

    return (
        <>
            <Head title={task.title} />
            <main data-screen="task" className={tasksMain}>
                <div className={tasksColumn}>
                    <div className="flex h-11 items-center">
                        <BackButton label={backLabel} href={backHref} screen="Tasks/Index" />
                    </div>
                    <div className="pt-1 pb-[18px] md:pt-2 md:pb-[22px]">
                        <p
                            className={`mb-2 flex items-center gap-[7px] text-[12px] font-semibold tracking-[0.07em] uppercase ${waiting ? warmText : muted}`}
                        >
                            {waiting ? <i className="inline-block size-[7px] rounded-full bg-current" /> : null}
                            {task.space.name} · {statusName[task.status]}
                        </p>
                        <h1
                            tabIndex={-1}
                            className="text-[26px] leading-[1.16] font-[730] tracking-[-0.035em] text-balance outline-none [overflow-wrap:anywhere] md:text-[28px]"
                        >
                            {task.title}
                        </h1>
                        <div className="mt-[13px] flex flex-wrap items-center gap-x-[9px] gap-y-1 text-[14px]">
                            <Mono text={ownerInitials(task.owner)} />
                            <b className="font-[610]">{ownerName(task.owner)}</b>
                            {where ? <span className={muted}>· {where}</span> : null}
                        </div>
                    </div>
                    {refreshFailed ? (
                        <div className="mb-[22px]">
                            <RefreshFailed />
                        </div>
                    ) : null}
                    {paused ? (
                        <div className="mb-[22px]">
                            <Notice>Tasks are paused on this OS. Your agents can’t reach them.</Notice>
                        </div>
                    ) : null}
                    {receipt ? (
                        <div className="mb-[22px]">
                            <Receipt>{receipt}</Receipt>
                        </div>
                    ) : null}
                    <div className="grid md:grid-cols-[minmax(0,1.38fr)_minmax(0,0.94fr)] md:items-start md:gap-12">
                        <div>
                            {waiting && task.question && !leftover ? (
                                <Section title={`${asker} asks`} warm>
                                    <div className="p-4">
                                        <p className="mb-3 text-[16px] leading-[1.45] whitespace-pre-line [overflow-wrap:anywhere]">
                                            {task.question.body}
                                        </p>
                                        <AnswerForm
                                            key={task.id}
                                            task={task}
                                            question={task.question}
                                            asker={asker}
                                            onAnswered={setReceipt}
                                        />
                                    </div>
                                </Section>
                            ) : null}
                            {leftover ? (
                                <Section title="From last cycle" warm>
                                    <div className="p-4">
                                        <p className={`mb-3 text-[14px] leading-[1.45] ${muted}`}>
                                            Last cycle ended before this task closed. Move it into this cycle or drop
                                            it.
                                        </p>
                                        <MoveOrDrop task={task} onDone={setReceipt} />
                                    </div>
                                </Section>
                            ) : null}
                            <Section title="Done when">
                                <p className="px-4 py-3.5 text-[16px] leading-[1.45] [overflow-wrap:anywhere]">
                                    {task.outcome}
                                </p>
                            </Section>
                            {task.links.length > 0 ? (
                                <Section title="Links">
                                    {task.links.map((link) => (
                                        <div key={link.url} className={itemDivider}>
                                            <a
                                                href={link.url}
                                                target="_blank"
                                                rel="noopener noreferrer"
                                                className={`${rowBase} ${rowHover}`}
                                            >
                                                <RowText title={link.title} meta={linkKinds[link.kind]} />
                                                <span className={muted}>
                                                    <TaskIcon name="out" className="size-[15px]" />
                                                </span>
                                            </a>
                                        </div>
                                    ))}
                                </Section>
                            ) : null}
                        </div>
                        <aside>
                            <section aria-label="Timeline" className="mb-[22px] md:mb-[26px]">
                                <Label aside={plural(task.timeline.length, 'entry').replace('entrys', 'entries')}>
                                    Timeline
                                </Label>
                                <div className={`overflow-hidden ${card}`}>
                                    {hidden > 0 ? (
                                        <Button
                                            onClick={() => setShowAll(true)}
                                            className={`flex min-h-11 w-full items-center justify-between border-b px-[15px] text-[13px] font-semibold ${hairline} ${rowHover} ${insetFocus}`}
                                        >
                                            Show {hidden} earlier
                                            <TaskIcon name="up" className="size-[15px]" />
                                        </Button>
                                    ) : null}
                                    <ol className="px-4">
                                        {entries.map((entry) => {
                                            const text = entryText(entry);
                                            const name = authorName(entry.by);
                                            const through = via(entry.by);
                                            return (
                                                <li key={entry.id} className={`flex gap-2.5 py-3.5 ${itemDivider}`}>
                                                    <Mono text={entry.by.kind === 'you' ? 'YO' : initials(name)} />
                                                    <div className="min-w-0 flex-1">
                                                        <div className="flex items-baseline gap-1.5 text-[12px]">
                                                            <strong className="font-[650]">{name}</strong>
                                                            {through ? (
                                                                <span className={muted}>via {through}</span>
                                                            ) : null}
                                                            <time
                                                                dateTime={entry.createdAt}
                                                                className={`ml-auto text-[11px] whitespace-nowrap tabular-nums ${muted}`}
                                                            >
                                                                {bylineTime(entry.createdAt, now)}
                                                            </time>
                                                        </div>
                                                        {text.status ? (
                                                            <p className={`mt-1 text-[13px] ${muted}`}>{text.status}</p>
                                                        ) : null}
                                                        {text.body ? (
                                                            <p className="mt-1 text-[14px] whitespace-pre-line [overflow-wrap:anywhere]">
                                                                {text.body}
                                                            </p>
                                                        ) : null}
                                                    </div>
                                                </li>
                                            );
                                        })}
                                    </ol>
                                    <CommentForm task={task} onDone={setReceipt} />
                                </div>
                            </section>
                            {open && !leftover ? (
                                <section aria-label="Close this task" className="mb-[22px] md:mb-[26px]">
                                    <Label>Close this task</Label>
                                    <CloseTask task={task} onDone={setReceipt} />
                                </section>
                            ) : null}
                        </aside>
                    </div>
                </div>
            </main>
        </>
    );
}
