import { Head, router } from '@inertiajs/react';
import { Button } from '@ui-sdk/react/button';
import { Input, InputGroup } from '@ui-sdk/react/input';
import { useEffect, useId, useMemo, useRef, useState, type ReactNode } from 'react';
import {
    shortDay,
    DateBox,
    Hero,
    Mono,
    RowText,
    Section,
    TaskIcon,
    TaskLink,
    TasksHeader,
    TasksTabs,
    Tile,
    countWord,
    cycleRange,
    daysFrom,
    dueWord,
    hairline,
    itemDivider,
    longDay,
    ownerInitials,
    ownerName,
    plural,
    rowBase,
    rowHover,
    shiftDays,
    statusName,
    tasksColumn,
    tasksMain,
    authorName,
    type CycleView,
    type IconName,
    type ListedTask,
    type TasksView,
} from '../../components/tasks';
import { sessionRefused } from '../../components/csrf';
import { useNow, type Now } from '../../components/clock';
import { RefreshFailed, useFreshScreen } from '../../components/freshness';
import { bylineTime } from '../../components/notes';
import { AnswerForm, MoveOrDrop, Receipt } from '../../components/task-actions';
import { ChevronRightIcon, Notice, ScreenLink, card, focusRing, muted, quietButton } from '../../components/ui';

interface Props {
    account: number;
    view: TasksView;
    cycle: CycleView;
    paused: boolean;
    query: string;
    tasks: ListedTask[];
    nextCursor: string | null;
    closedThisCycle: number;
    historyCount: number;
    checkedAt: string;
}

const searchDelay = 250;

export default function TasksIndex(props: Props) {
    return <TasksScreen key={props.account} {...props} />;
}

function TasksScreen(props: Props) {
    const { view, cycle, paused } = props;
    const { refreshFailed } = useFreshScreen();
    return (
        <>
            <Head title="Tasks" />
            <main data-screen="tasks" className={tasksMain}>
                <div className={tasksColumn}>
                    <TasksHeader cycle={cycle} />
                    {refreshFailed ? (
                        <div className="mb-3">
                            <RefreshFailed />
                        </div>
                    ) : null}
                    {view === 'history' ? (
                        <HistoryView {...props} />
                    ) : view === 'next' ? (
                        <NextView {...props} />
                    ) : (
                        <CycleScreen {...props} />
                    )}
                    {paused ? (
                        <div className="mt-2">
                            <Notice>Tasks are paused on this OS. Your agents can’t reach them.</Notice>
                        </div>
                    ) : null}
                </div>
            </main>
        </>
    );
}

function inCycle(date: string, cycle: CycleView) {
    return date >= cycle.startsOn && date <= cycle.endsOn;
}

function ownersLine(tasks: ListedTask[]) {
    const names = [...new Set(tasks.map((task) => ownerName(task.owner)))];
    if (names.length <= 3) return names.join(', ');
    return `${names.slice(0, 3).join(', ')} +${names.length - 3}`;
}

function joinNames(names: string[]) {
    if (names.length <= 1) return names.join('');
    return `${names.slice(0, -1).join(', ')} and ${names.at(-1)}`;
}

function askerOf(task: ListedTask) {
    return task.question ? authorName(task.question.by) : ownerName(task.owner);
}

function CycleScreen({ tasks, cycle, closedThisCycle, historyCount, checkedAt }: Props) {
    const [receipt, setReceipt] = useState<string | null>(null);
    const now = useNow(checkedAt);
    const groups = useMemo(() => {
        const waiting = tasks.filter((task) => task.status === 'waiting_on_you' && task.placement !== 'last');
        const roots = tasks.filter((task) => task.parent === null);
        const leftover = roots.filter((task) => task.placement === 'last');
        const thisCycle = tasks.filter((task) => task.placement === 'this' && task.status !== 'waiting_on_you');
        const current = thisCycle.filter((task) => task.parent === null);
        const dated = thisCycle
            .filter((task) => task.parent === null || task.owner.kind === 'you')
            .filter((task) => task.dueOn !== null && inCycle(task.dueOn, cycle))
            .sort((a, b) => (a.dueOn ?? '').localeCompare(b.dueOn ?? ''));
        const mine = current.filter((task) => task.owner.kind === 'you' && !dated.includes(task));
        const agents = current.filter((task) => task.owner.kind === 'agent');
        return {
            waiting,
            leftover,
            dated,
            mine,
            doing: agents.filter((task) => task.status === 'in_progress'),
            todo: agents.filter((task) => task.status === 'to_do'),
            open: new Set([...current.map((task) => task.id), ...waiting.map((task) => task.parent?.id ?? task.id)])
                .size,
        };
    }, [tasks, cycle]);

    const eyebrow = longDay(cycle.today);
    if (tasks.length === 0 && historyCount === 0) {
        return (
            <>
                <Hero eyebrow={eyebrow} title="No tasks yet" subtitle="Your agents add them here." />
                <TasksTabs active="this" />
                <div className="max-w-[650px] pt-[21px] pb-8 md:pt-[26px]">
                    <Section title="How tasks get here">
                        {(
                            [
                                ['talk', 'Ask an agent for something', 'In any conversation, as you do today.'],
                                ['check', 'The agent writes the task', 'With an owner and what “done” means.'],
                                ['ask', 'Questions for you show first', 'When an agent needs you, it shows up here.'],
                            ] as [IconName, string, string][]
                        ).map(([icon, title, meta]) => (
                            <div key={title} className={itemDivider}>
                                <div className={`${rowBase} cursor-default`}>
                                    <Tile icon={icon} />
                                    <RowText title={title} meta={meta} />
                                </div>
                            </div>
                        ))}
                    </Section>
                </div>
            </>
        );
    }

    const { waiting, leftover, dated, mine, doing, todo } = groups;
    const askers = [...new Set(waiting.map(askerOf))];
    const [title, subtitle] =
        waiting.length > 0
            ? [
                  `${countWord(waiting.length)} answer${waiting.length === 1 ? '' : 's'} needed`,
                  `${joinNames(askers)} ${askers.length === 1 ? 'is' : 'are'} waiting on you.`,
              ]
            : leftover.length > 0
              ? [
                    `${countWord(leftover.length)} task${leftover.length === 1 ? '' : 's'} left over`,
                    'Last cycle ended. Each one gets moved into this cycle or dropped.',
                ]
              : [
                    'No one is waiting on you',
                    `${plural(groups.open, 'open task')}. The cycle ends ${daysFrom(cycle.today, cycle.endsOn) === 0 ? 'today' : longDay(cycle.endsOn).split(',')[0]}.`,
                ];

    const turnRows = [
        ...waiting.map((task) => <AskRow key={task.id} task={task} now={now} onDone={setReceipt} />),
        ...mine.map((task) => <TurnRow key={task.id} task={task} kind="mine" today={cycle.today} />),
    ];
    const due =
        dated.length > 0 ? (
            <Section title="Due this cycle" aside={cycleRange(cycle.startsOn, cycle.endsOn)}>
                {dated.map((task) => (
                    <DateRow key={task.id} task={task} />
                ))}
            </Section>
        ) : null;
    const doneRow =
        closedThisCycle > 0 ? (
            <section aria-label="Closed this cycle" className="mb-[22px] md:mb-[26px]">
                <div className={`overflow-hidden ${card}`}>
                    <Button
                        render={<ScreenLink href="/tasks?view=history" screen="Tasks/Index" change="swap" />}
                        className={`${rowBase} ${rowHover}`}
                    >
                        <Tile icon="check" tone="good" />
                        <RowText title={`${closedThisCycle} closed this cycle`} meta="See them in History" />
                        <ChevronRightIcon />
                    </Button>
                </div>
            </section>
        ) : null;
    const agentCount = doing.length + todo.length;

    return (
        <>
            <Hero eyebrow={eyebrow} title={title} subtitle={subtitle} />
            <TasksTabs active="this" />
            <div className="grid pt-[21px] md:grid-cols-[minmax(0,1.38fr)_minmax(0,0.94fr)] md:items-start md:gap-12 md:pt-[26px]">
                <div>
                    {receipt ? (
                        <div className="mb-[22px]">
                            <Receipt>{receipt}</Receipt>
                        </div>
                    ) : null}
                    {waiting.length > 0 ? (
                        <Section title="Your turn" aside={`${waiting.length} waiting`} warm>
                            {turnRows}
                        </Section>
                    ) : null}
                    {leftover.length > 0 ? (
                        <Section title="From last cycle" aside={`${leftover.length} open`} warm>
                            {leftover.map((task) => (
                                <LeftRow key={task.id} task={task} today={cycle.today} onDone={setReceipt} />
                            ))}
                        </Section>
                    ) : null}
                    {waiting.length > 0 ? null : turnRows.length > 0 ? (
                        <Section title="Your turn">{turnRows}</Section>
                    ) : leftover.length === 0 ? (
                        <Section title="Your turn">
                            <div className={`${rowBase} cursor-default`}>
                                <Tile icon="check" />
                                <RowText title="All clear" meta="Nothing is waiting on you." />
                            </div>
                        </Section>
                    ) : null}
                    {agentCount > 0 ? (
                        <div className="md:hidden">
                            <Section title="With your agents">
                                <GroupRow title="In progress" icon="move" tasks={doing} />
                                <GroupRow title="To do" icon="mine" tasks={todo} />
                            </Section>
                        </div>
                    ) : null}
                    <div className="md:hidden">{doneRow}</div>
                </div>
                <aside>{due}</aside>
            </div>
            {agentCount > 0 || closedThisCycle > 0 ? (
                <div className="hidden md:block">
                    <h2 className={`border-t pt-[22px] pb-4 text-[17px] font-[650] tracking-[-0.02em] ${hairline}`}>
                        With your agents
                    </h2>
                    <div className="grid grid-cols-[minmax(0,1.38fr)_minmax(0,0.94fr)] items-start gap-12 pb-[52px]">
                        <div>
                            {doing.length > 0 ? (
                                <Section title="In progress" aside={plural(doing.length, 'task')}>
                                    {doing.map((task) => (
                                        <AgentRow key={task.id} task={task} today={cycle.today} />
                                    ))}
                                </Section>
                            ) : null}
                        </div>
                        <div>
                            {todo.length > 0 ? (
                                <Section title="To do" aside={plural(todo.length, 'task')}>
                                    {todo.map((task) => (
                                        <AgentRow key={task.id} task={task} today={cycle.today} />
                                    ))}
                                </Section>
                            ) : null}
                            {doneRow}
                        </div>
                    </div>
                </div>
            ) : null}
        </>
    );
}

function TurnRow({ task, today }: { task: ListedTask; kind: 'mine'; today: string }) {
    return (
        <div className={itemDivider}>
            <TaskLink task={task} className={`${rowBase} ${rowHover}`}>
                <Tile icon="mine" tone="soft" />
                <RowText
                    type={task.dueOn ? `Yours · ${dueWord(task.dueOn, today)}` : 'Yours'}
                    title={task.title}
                    meta={withProgress(task, [task.space.name, statusName[task.status]])}
                />
            </TaskLink>
        </div>
    );
}

function Unfolding({
    icon,
    type,
    title,
    meta,
    children,
}: {
    icon: IconName;
    type: string;
    title: string;
    meta: string;
    children: () => ReactNode;
}) {
    const [open, setOpen] = useState(false);
    const panel = useId();
    return (
        <div className={itemDivider}>
            <Button
                onClick={() => setOpen((value) => !value)}
                aria-expanded={open}
                aria-controls={panel}
                className={`${rowBase} ${rowHover} ${open ? 'bg-neutral-50 dark:bg-neutral-800/50' : ''}`}
            >
                <Tile icon={icon} tone="warm" />
                <RowText type={type} warm title={title} meta={meta} />
                <span className={muted}>
                    <TaskIcon name={open ? 'up' : 'down'} className="size-[15px]" />
                </span>
            </Button>
            <div id={panel} hidden={!open} className="px-3 pt-3 pb-1 md:px-[15px]">
                {children()}
            </div>
        </div>
    );
}

function OpenTask({ task }: { task: ListedTask }) {
    return (
        <Button
            render={<ScreenLink href={`/tasks/${task.id}`} screen="Tasks/Show" change="enter" />}
            className={`mt-3 flex min-h-11 w-full items-center justify-between border-t text-[13px] font-semibold ${hairline} ${focusRing}`}
        >
            Open task
            <TaskIcon name="out" className="size-[15px] rotate-45" />
        </Button>
    );
}

function AskRow({ task, now, onDone }: { task: ListedTask; now: Now; onDone: (receipt: string) => void }) {
    const asker = askerOf(task);
    const asked = task.question;
    return (
        <Unfolding
            icon="ask"
            type={`${asker} asks`}
            title={task.title}
            meta={withProgress(task, asked ? [task.space.name, bylineTime(asked.askedAt, now)] : [task.space.name])}
        >
            {() => (
                <>
                    {asked ? (
                        <>
                            <p className="mb-3 text-[16px] leading-[1.45] whitespace-pre-line [overflow-wrap:anywhere]">
                                {asked.body}
                            </p>
                            <AnswerForm task={task} question={asked} asker={asker} onAnswered={onDone} />
                        </>
                    ) : null}
                    <OpenTask task={task} />
                </>
            )}
        </Unfolding>
    );
}

function LeftRow({ task, today, onDone }: { task: ListedTask; today: string; onDone: (receipt: string) => void }) {
    const type =
        task.owner.kind === 'you'
            ? task.dueOn
                ? `Yours · ${dueWord(task.dueOn, today)}`
                : 'Yours'
            : ownerName(task.owner);
    return (
        <Unfolding
            icon="left"
            type={type}
            title={task.title}
            meta={withProgress(task, [task.space.name, statusName[task.status]])}
        >
            {() => (
                <>
                    <p className={`mb-3 text-[13px] leading-[1.45] [overflow-wrap:anywhere] ${muted}`}>
                        Done when: {task.outcome}
                    </p>
                    <MoveOrDrop task={task} onDone={onDone} />
                    <OpenTask task={task} />
                </>
            )}
        </Unfolding>
    );
}

function progressWord(task: ListedTask) {
    return task.progress ? `${task.progress.done} of ${task.progress.total} done` : null;
}

function withProgress(task: ListedTask, parts: string[]) {
    const progress = progressWord(task);
    return (progress ? [...parts, progress] : parts).join(' · ');
}

function taskMeta(task: ListedTask, today: string) {
    const parts = [ownerName(task.owner), task.space.name];
    if (task.dueOn && task.placement !== 'last') parts.push(dueWord(task.dueOn, today));
    const progress = progressWord(task);
    if (progress) parts.push(progress);
    return parts.join(' · ');
}

function AgentRow({ task, today, nested }: { task: ListedTask; today: string; nested?: boolean }) {
    return (
        <div className={itemDivider}>
            <TaskLink
                task={task}
                className={`${rowBase} ${nested ? 'py-2.5 pr-3 pl-3.5 hover:bg-white active:bg-neutral-50 dark:hover:bg-neutral-900 dark:active:bg-neutral-900' : rowHover}`}
            >
                <Mono text={ownerInitials(task.owner)} />
                <RowText title={task.title} meta={taskMeta(task, today)} />
            </TaskLink>
        </div>
    );
}

function GroupRow({ title, icon, tasks }: { title: string; icon: IconName; tasks: ListedTask[] }) {
    const [open, setOpen] = useState(false);
    if (tasks.length === 0) return null;
    return (
        <div className={itemDivider}>
            <Button
                onClick={() => setOpen((value) => !value)}
                aria-expanded={open}
                className={`${rowBase} ${rowHover}`}
            >
                <Tile icon={icon} />
                <RowText title={title} meta={`${plural(tasks.length, 'task')} · ${ownersLine(tasks)}`} />
                <span className={muted}>
                    <TaskIcon name={open ? 'up' : 'down'} className="size-[15px]" />
                </span>
            </Button>
            {open ? (
                <div className={`border-t bg-neutral-50 dark:bg-neutral-800/50 ${hairline}`}>
                    {tasks.map((task) => (
                        <AgentRow key={task.id} task={task} today="" nested />
                    ))}
                </div>
            ) : null}
        </div>
    );
}

function DateRow({ task }: { task: ListedTask }) {
    return (
        <div className={itemDivider}>
            <TaskLink task={task} className={`${rowBase} ${rowHover}`}>
                <DateBox date={task.dueOn ?? ''} />
                <RowText
                    title={task.title}
                    meta={withProgress(task, [
                        ownerName(task.owner),
                        task.parent ? `Part of “${task.parent.title}”` : task.space.name,
                    ])}
                />
            </TaskLink>
        </div>
    );
}

function NextView({ tasks, cycle }: Props) {
    const planned = tasks.filter((task) => task.placement === 'next' && task.parent === null);
    const asking = tasks.filter((task) => task.placement === 'next' && task.status === 'waiting_on_you').length;
    const nextStart = shiftDays(cycle.endsOn, 1);
    const nextEnd = shiftDays(cycle.endsOn, cycle.days + 1);
    return (
        <>
            <Hero
                eyebrow={cycleRange(nextStart, nextEnd)}
                title="Next cycle"
                subtitle={
                    planned.length === 0
                        ? 'Nothing is planned yet.'
                        : asking === 0
                          ? `${plural(planned.length, 'task')} planned. Nothing to do yet.`
                          : `${plural(planned.length, 'task')} planned. ${countWord(asking)} ${asking === 1 ? 'waits' : 'wait'} on you in This cycle.`
                }
            />
            <TasksTabs active="next" />
            <div className="max-w-[650px] pt-[21px] pb-8 md:pt-[26px]">
                {planned.length > 0 ? (
                    <Section title="Planned">
                        {planned.map((task) => (
                            <AgentRow key={task.id} task={task} today={cycle.today} />
                        ))}
                    </Section>
                ) : null}
            </div>
        </>
    );
}

function HistoryView({ tasks, query, nextCursor, historyCount }: Props) {
    const [draft, setDraft] = useState(query);
    const [loadingMore, setLoadingMore] = useState(false);
    const [searchFailed, setSearchFailed] = useState(false);
    const [loadMoreFailed, setLoadMoreFailed] = useState(false);
    const pending = useRef<number | null>(null);

    useEffect(
        () => () => {
            if (pending.current !== null) window.clearTimeout(pending.current);
        },
        [],
    );

    function run(value: string) {
        if (pending.current !== null) window.clearTimeout(pending.current);
        pending.current = null;
        setSearchFailed(false);
        setLoadMoreFailed(false);
        const data = value.trim() === '' ? { view: 'history' } : { view: 'history', query: value };
        router.get('/tasks', data, {
            preserveState: true,
            preserveScroll: true,
            replace: true,
            only: ['tasks', 'nextCursor', 'query', 'historyCount', 'paused', 'checkedAt'],
            onHttpException: (response: { status: number; headers: Record<string, string> }) => {
                if (sessionRefused(response)) return true;
                setSearchFailed(true);
                return false;
            },
            onNetworkError: () => {
                setSearchFailed(true);
                return false;
            },
        });
    }

    function search(value: string) {
        setDraft(value);
        if (pending.current !== null) window.clearTimeout(pending.current);
        pending.current = window.setTimeout(() => run(value), searchDelay);
    }

    function loadMore() {
        if (!nextCursor || loadingMore) return;
        setLoadingMore(true);
        setLoadMoreFailed(false);
        const data: Record<string, string> = { view: 'history', cursor: nextCursor };
        if (query.trim() !== '') data.query = query;
        router.get('/tasks', data, {
            preserveState: true,
            preserveScroll: true,
            preserveUrl: true,
            only: ['tasks', 'nextCursor', 'paused', 'checkedAt'],
            onHttpException: (response: { status: number; headers: Record<string, string> }) => {
                if (sessionRefused(response)) return true;
                setLoadMoreFailed(true);
                return false;
            },
            onNetworkError: () => {
                setLoadMoreFailed(true);
                return false;
            },
            onFinish: () => setLoadingMore(false),
        });
    }

    const groups: [string, ListedTask[]][] = [];
    for (const task of tasks) {
        const label = task.closedIn ? cycleRange(task.closedIn.startsOn, task.closedIn.endsOn) : '';
        const last = groups.at(-1);
        if (last && last[0] === label) last[1].push(task);
        else groups.push([label, [task]]);
    }

    return (
        <>
            <Hero
                eyebrow="Closed tasks"
                title="History"
                subtitle={
                    historyCount > 0
                        ? `${plural(historyCount, 'task')}, done or dropped.`
                        : 'Done and dropped tasks land here.'
                }
            />
            <TasksTabs active="history" />
            <div className="max-w-[650px] pt-[21px] pb-8 md:pt-[26px]">
                {historyCount > 0 ? (
                    <div role="search" className="mb-[22px]">
                        <InputGroup className="flex h-12 items-center gap-2 rounded-[10px] bg-white px-3 ring-1 ring-black/[0.08] has-[input:focus-visible]:ring-2 has-[input:focus-visible]:ring-neutral-900 dark:bg-neutral-900 dark:ring-white/[0.09] dark:has-[input:focus-visible]:ring-neutral-100">
                            <span className={muted}>
                                <TaskIcon name="search" />
                            </span>
                            <Input
                                type="search"
                                value={draft}
                                onValueChange={(value) => search(value)}
                                onKeyDown={(event) => {
                                    if (event.key === 'Enter') run(draft);
                                }}
                                placeholder="Search by title, owner or Space"
                                aria-label="Search history"
                                autoComplete="off"
                                spellCheck={false}
                                enterKeyHint="search"
                                className="h-full min-w-0 flex-1 bg-transparent text-[16px] outline-none placeholder:text-neutral-500 [&::-webkit-search-cancel-button]:hidden"
                            />
                        </InputGroup>
                    </div>
                ) : null}
                {searchFailed ? (
                    <div className="mb-[22px]">
                        <Notice announce>Couldn’t search History. Try again.</Notice>
                    </div>
                ) : null}
                {historyCount === 0 ? (
                    <div className={`px-4 py-[22px] text-center ${card} ${muted}`}>Nothing is closed yet.</div>
                ) : tasks.length === 0 ? (
                    <div role="status" className={`px-4 py-[22px] text-center ${card} ${muted}`}>
                        Nothing matches “{query.trim()}”.
                    </div>
                ) : (
                    groups.map(([label, list]) => (
                        <Section key={label} title={label} aside={String(list.length)}>
                            {list.map((task) => (
                                <div key={task.id} className={itemDivider}>
                                    <TaskLink task={task} className={`${rowBase} ${rowHover}`}>
                                        <Tile
                                            icon={task.status === 'done' ? 'check' : 'x'}
                                            tone={task.status === 'done' ? 'good' : 'soft'}
                                        />
                                        <RowText
                                            title={task.title}
                                            meta={`${statusName[task.status]} · ${ownerName(task.owner)}${task.closedOn ? ` · ${shortDay(task.closedOn)}` : ''}`}
                                        />
                                    </TaskLink>
                                </div>
                            ))}
                        </Section>
                    ))
                )}
                {nextCursor && loadMoreFailed ? (
                    <div className="mb-2">
                        <Notice announce>Couldn’t load more tasks. Try again.</Notice>
                    </div>
                ) : null}
                {nextCursor ? (
                    <Button onClick={loadMore} disabled={loadingMore} className={`${quietButton} ${focusRing}`}>
                        {loadingMore ? 'Loading…' : 'Show more'}
                    </Button>
                ) : null}
            </div>
        </>
    );
}
