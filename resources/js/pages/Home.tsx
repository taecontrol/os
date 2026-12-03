import { Head, router } from '@inertiajs/react';
import { Avatar, AvatarFallback } from '@ui-sdk/react/avatar';
import { Button } from '@ui-sdk/react/button';
import {
    ConnectionRow,
    FirstConnection,
    ListCard,
    RefreshFailed,
    countsOf,
    daysBetween,
    endedAt,
    useConnectionSheet,
    useFreshConnections,
    useRows,
    type ClientListing,
    type Connection,
} from '../components/connections';
import { moveName } from '../components/list-motion';
import { screenChange } from '../components/motion';
import { Breakable } from '../components/sheet';
import { ThisDevice, leaveThisDevice, stayOnThisDevice } from '../components/this-device';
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
    connections: Connection[];
    mcpUrl: string;
    clients: ClientListing[];
    pushKey: string | null;
}

const homeRowLimit = 3;

function initials(name: string) {
    const words = name.split(/\s+/).filter(Boolean);
    const first = words.at(0)?.at(0) ?? '';
    const last = words.length > 1 ? (words.at(-1)?.at(0) ?? '') : '';
    return (first + last).toUpperCase();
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
            onSuccess: departure.forget,
            onFinish: stayOnThisDevice,
        });
    });
}

function HomeScreen({ name, email, connections, mcpUrl, clients, pushKey }: Props) {
    const { refreshFailed } = useFreshConnections();
    const { open, holding, sheet } = useConnectionSheet(connections, refreshFailed);
    const rows = useRows(connections, holding);
    const today = new Date();
    const endedToday = rows.ended.filter((connection) => daysBetween(endedAt(connection), today) === 0);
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
                <SectionLabel>Connections</SectionLabel>
                {refreshFailed ? (
                    <div className="mb-3">
                        <RefreshFailed announce={!holding} />
                    </div>
                ) : null}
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
                                    onOpen={() => open(connection.id)}
                                />
                            ))}
                            <Button
                                render={<ScreenLink href="/connections" screen="Connections" change="enter" />}
                                data-move=""
                                style={moveName('row-all')}
                                className={`${groupRowButton} ${insetDivider} flex min-h-12 flex-wrap items-center gap-x-3 px-4 py-2 not-first:before:left-4 tight:px-3`}
                            >
                                <span className="flex-1 text-[16px] font-medium whitespace-nowrap">
                                    All connections
                                </span>
                                <span className={`flex items-center gap-2 text-[15px] tabular-nums ${muted}`}>
                                    {summaryOf(connections)}
                                    <ChevronRightIcon />
                                </span>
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
            </Page>
        </>
    );
}
