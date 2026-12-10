import { Head, router } from '@inertiajs/react';
import { Avatar, AvatarFallback } from '@ui-sdk/react/avatar';
import { Button } from '@ui-sdk/react/button';
import { useState } from 'react';
import { daysBetween, useNow } from '../components/clock';
import {
    ConnectionRow,
    FirstConnection,
    ListCard,
    countsOf,
    endedAt,
    useConnectionSheet,
    useFreshConnections,
    useRows,
    type ClientListing,
    type Connection,
} from '../components/connections';
import { RefreshFailed } from '../components/freshness';
import { InboxRow, type InboxEntrySummary } from '../components/inbox';
import { moveName } from '../components/list-motion';
import { screenChange } from '../components/motion';
import { NewSpaceSheet, preloadSpaceSheets, type SpacesSummary } from '../components/space-grants';
import { Breakable } from '../components/breakable';
import { ThisDevice, leaveThisDevice } from '../components/this-device';
import {
    ChevronRightIcon,
    LargeTitle,
    Page,
    PlusIcon,
    ScreenLink,
    SectionLabel,
    card,
    groupRowButton,
    insetDivider,
    muted,
} from '../components/ui';

interface Props {
    account: number;
    name: string;
    email: string;
    recentEntries: InboxEntrySummary[];
    connections: Connection[];
    checkedAt: string;
    mcpUrl: string;
    clients: ClientListing[];
    pushKey: string | null;
    spaces: SpacesSummary;
    agents: number;
    notes: NotesSummary | null;
    tasks: TasksSummary | null;
}

interface TasksSummary {
    open: number;
    waiting: number;
    paused: boolean;
}

interface NotesSummary {
    count: number;
    paused: boolean;
}

const homeRowLimit = 3;

function initials(name: string) {
    const words = name.split(/\s+/).filter(Boolean);
    const first = words.at(0)?.at(0) ?? '';
    const last = words.length > 1 ? (words.at(-1)?.at(0) ?? '') : '';
    return (first + last).toUpperCase();
}

function spacesLine({ total, open, paused }: SpacesSummary) {
    if (total === 0) return 'No Spaces yet';
    const count = total === 1 ? '1 Space' : `${total} Spaces`;
    if (paused) return `${count} · paused`;
    return `${count} · ${open === 0 ? 'all closed' : `${open} open`}`;
}

function summaryOf(connections: Connection[]) {
    const counts = countsOf(connections);
    return [
        counts.active > 0 ? `${counts.active} active` : 'None active',
        counts.blocked > 0 ? `${counts.blocked} blocked` : null,
        counts.ended > 0 ? `${counts.ended} ended` : null,
    ]
        .filter(Boolean)
        .join(' · ');
}

export default function Home(props: Props) {
    return <HomeScreen key={props.account} {...props} />;
}

function signOut() {
    void leaveThisDevice().then((departure) => {
        if (!departure) return;
        router.post('/logout', departure.endpoint ? { endpoint: departure.endpoint } : {}, {
            viewTransition: screenChange('leave'),
            onSuccess: departure.signedOut,
            onFinish: departure.finished,
        });
    });
}

function HomeScreen({
    name,
    email,
    recentEntries,
    connections,
    checkedAt,
    mcpUrl,
    clients,
    pushKey,
    spaces,
    agents,
    notes,
    tasks,
}: Props) {
    const [creatingSpace, setCreatingSpace] = useState(false);
    const { refreshFailed } = useFreshConnections();
    const { open, holding, sheet } = useConnectionSheet(connections, refreshFailed);
    const rows = useRows(connections, holding);
    const now = useNow(checkedAt);
    const endedToday = rows.ended.filter((connection) => daysBetween(endedAt(connection), now.at, now.zone) === 0);
    const shown = [...rows.active.slice(0, homeRowLimit), ...endedToday];
    return (
        <>
            <Head title="OS" />
            <Page name="home">
                <LargeTitle>OS</LargeTitle>
                <section aria-label="Account" className={`mt-4 flex items-center gap-3 px-4 py-3 ${card}`}>
                    <Avatar className="grid size-11 shrink-0 place-items-center rounded-full bg-neutral-200 text-[15px] font-semibold text-neutral-600 dark:bg-neutral-700 dark:text-neutral-200">
                        <AvatarFallback aria-hidden="true">{initials(name)}</AvatarFallback>
                    </Avatar>
                    <div className="min-w-0 flex-1">
                        <p className="text-[17px] leading-[22px] font-semibold [overflow-wrap:anywhere]">{name}</p>
                        <p className={`mt-0.5 text-[13px] leading-[18px] [overflow-wrap:anywhere] ${muted}`}>
                            <Breakable text={email} />
                        </p>
                    </div>
                </section>
                <SectionLabel>Inbox</SectionLabel>
                {refreshFailed ? (
                    <div className="mb-3">
                        <RefreshFailed announce={!holding} />
                    </div>
                ) : null}
                <div className={`overflow-hidden ${card}`}>
                    {recentEntries.length === 0 ? (
                        <div className="px-4 py-3.5">
                            <p className="text-[15px] leading-[20px] font-medium">Nothing yet</p>
                            <p className={`mt-0.5 text-[13px] leading-[18px] ${muted}`}>
                                Every notification or attempt from your agents appears here.
                            </p>
                        </div>
                    ) : (
                        recentEntries.map((entry) => <InboxRow key={entry.id} entry={entry} now={now} />)
                    )}
                    <Button
                        render={<ScreenLink href="/inbox" screen="Inbox" change="enter" />}
                        className={`${groupRowButton} ${insetDivider} flex min-h-12 items-center gap-3 px-4 py-2 not-first:before:left-4 tight:px-3`}
                    >
                        <span className="flex-1 text-[16px] font-medium">Open Inbox</span>
                        <ChevronRightIcon />
                    </Button>
                </div>
                {tasks !== null ? (
                    <>
                        <SectionLabel>Tasks</SectionLabel>
                        <div className={`overflow-hidden ${card}`}>
                            <Button
                                render={<ScreenLink href="/tasks" screen="Tasks/Index" change="enter" />}
                                className={`${groupRowButton} flex min-h-12 items-center gap-3 px-4 py-2.5 tight:px-3`}
                            >
                                <span className="flex-1 text-[16px] leading-[21px] font-medium">This cycle</span>
                                <span className={`text-[15px] tabular-nums ${muted}`}>
                                    {tasks.paused
                                        ? 'Paused'
                                        : tasks.waiting > 0
                                          ? `${tasks.waiting} waiting · ${tasks.open} open`
                                          : tasks.open > 0
                                            ? `${tasks.open} open`
                                            : 'None yet'}
                                </span>
                                <ChevronRightIcon />
                            </Button>
                        </div>
                    </>
                ) : null}
                <SectionLabel>Spaces</SectionLabel>
                <div className={`overflow-hidden ${card}`}>
                    {spaces.total === 0 ? (
                        <>
                            <div className="px-4 py-3.5">
                                <p className="text-[16px] leading-[21px] font-medium">No Spaces yet</p>
                                <p className={`mt-0.5 text-[13px] leading-[18px] text-pretty ${muted}`}>
                                    New Spaces start closed until you grant access.
                                </p>
                            </div>
                            <Button
                                onClick={() => setCreatingSpace(true)}
                                onPointerEnter={preloadSpaceSheets}
                                onPointerDown={preloadSpaceSheets}
                                onFocus={preloadSpaceSheets}
                                className={`${groupRowButton} ${insetDivider} flex min-h-12 items-center gap-3 px-4 py-2 not-first:before:left-4 tight:px-3`}
                            >
                                <span className="grid size-7 shrink-0 place-items-center rounded-[7px] bg-neutral-200/80 text-neutral-700 dark:bg-neutral-800 dark:text-neutral-200">
                                    <PlusIcon />
                                </span>
                                <span className="flex-1 text-[16px] font-medium">New Space</span>
                                <ChevronRightIcon />
                            </Button>
                        </>
                    ) : (
                        <Button
                            render={<ScreenLink href="/spaces" screen="Spaces" change="enter" />}
                            className={`${groupRowButton} flex min-h-12 items-center gap-3 px-4 py-2.5 tight:px-3`}
                        >
                            <span className="min-w-0 flex-1">
                                <span className="block text-[16px] leading-[21px] font-medium">All Spaces</span>
                                <span className={`block text-[13px] leading-[18px] tabular-nums ${muted}`}>
                                    {spacesLine(spaces)}
                                </span>
                            </span>
                            <ChevronRightIcon />
                        </Button>
                    )}
                </div>
                <SectionLabel>Agents</SectionLabel>
                <div className={`overflow-hidden ${card}`}>
                    <Button
                        render={<ScreenLink href="/agents" screen="Agents" change="enter" />}
                        className={`${groupRowButton} flex min-h-12 items-center gap-3 px-4 py-2.5 tight:px-3`}
                    >
                        <span className="flex-1 text-[16px] leading-[21px] font-medium">All agents</span>
                        <span className={`text-[15px] tabular-nums ${muted}`}>{agents > 0 ? agents : 'None yet'}</span>
                        <ChevronRightIcon />
                    </Button>
                </div>
                {notes !== null ? (
                    <>
                        <SectionLabel>Notes</SectionLabel>
                        <div className={`overflow-hidden ${card}`}>
                            <Button
                                render={<ScreenLink href="/notes" screen="Notes/Index" change="enter" />}
                                className={`${groupRowButton} flex min-h-12 items-center gap-3 px-4 py-2.5 tight:px-3`}
                            >
                                <span className="flex-1 text-[16px] leading-[21px] font-medium">All notes</span>
                                <span className={`text-[15px] tabular-nums ${muted}`}>
                                    {notes.paused ? 'Paused' : notes.count > 0 ? notes.count : null}
                                </span>
                                <ChevronRightIcon />
                            </Button>
                        </div>
                    </>
                ) : null}
                <SectionLabel>Connections</SectionLabel>
                {connections.length === 0 ? (
                    <FirstConnection mcpUrl={mcpUrl} clients={clients} from="home" />
                ) : (
                    <>
                        <ListCard move="card-connections">
                            {rows.active.length === 0 ? (
                                <div className="px-4 py-3">
                                    <p className="text-[16px] leading-[21px] font-medium">No active connections</p>
                                    <p className={`text-[13px] leading-[18px] ${muted}`}>
                                        No agent can reach your OS right now.
                                    </p>
                                </div>
                            ) : null}
                            {shown.map((connection) => (
                                <ConnectionRow
                                    key={connection.id}
                                    connection={connection}
                                    twin={rows.twins.has(connection.id)}
                                    now={now}
                                    onOpen={() => open(connection.id)}
                                />
                            ))}
                            <Button
                                render={<ScreenLink href="/connections" screen="Connections" change="enter" />}
                                data-move=""
                                style={moveName('row-all')}
                                className={`${groupRowButton} ${insetDivider} flex min-h-12 items-center gap-3 px-4 py-2.5 not-first:before:left-4 tight:px-3`}
                            >
                                <span className="min-w-0 flex-1">
                                    <span className="block text-[16px] leading-[21px] font-medium">
                                        All connections
                                    </span>
                                    <span className={`block text-[13px] leading-[18px] tabular-nums ${muted}`}>
                                        {summaryOf(connections)}
                                    </span>
                                </span>
                                <ChevronRightIcon />
                            </Button>
                        </ListCard>
                        <div data-move="" style={moveName('card-guide')} className={`mt-3 overflow-hidden ${card}`}>
                            <Button
                                render={<ScreenLink href="/connect" screen="Guide" change="enter" />}
                                className={`${groupRowButton} flex min-h-12 items-center gap-3 px-4 py-2 tight:px-3`}
                            >
                                <span className="grid size-7 shrink-0 place-items-center rounded-[7px] bg-neutral-200/80 text-neutral-700 dark:bg-neutral-800 dark:text-neutral-200">
                                    <PlusIcon />
                                </span>
                                <span className="flex-1 text-[16px] font-medium">Connect an agent</span>
                                <ChevronRightIcon />
                            </Button>
                        </div>
                    </>
                )}
                <ThisDevice pushKey={pushKey} />
                <div data-move="" style={moveName('card-signout')} className={`mt-8 overflow-hidden ${card}`}>
                    <Button
                        onClick={signOut}
                        className="h-11 w-full px-4 text-center text-[16px] font-medium text-danger outline-none hover:bg-neutral-50 focus-visible:shadow-[inset_0_0_0_2px_var(--color-neutral-500)] active:bg-neutral-100 dark:text-danger-dark dark:hover:bg-neutral-800/60 dark:focus-visible:shadow-[inset_0_0_0_2px_var(--color-neutral-400)] dark:active:bg-neutral-800"
                    >
                        Sign out
                    </Button>
                </div>
                {sheet}
                <NewSpaceSheet open={creatingSpace} onOpenChange={setCreatingSpace} />
            </Page>
        </>
    );
}
