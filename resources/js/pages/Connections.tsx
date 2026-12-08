import { Head } from '@inertiajs/react';
import { useNow } from '../components/clock';
import {
    ConnectionRow,
    FirstConnection,
    GuideLink,
    ListCard,
    useConnectionSheet,
    useFreshConnections,
    useRows,
    type ClientListing,
    type Connection,
} from '../components/connections';
import { RefreshFailed } from '../components/freshness';
import { moveName } from '../components/list-motion';
import { BackButton, GroupNote, LargeTitle, Page, SectionLabel, card, muted } from '../components/ui';

interface Props {
    account: number;
    connections: Connection[];
    selectedConnectionId: number | null;
    checkedAt: string;
    mcpUrl: string;
    clients: ClientListing[];
}

function Count({ count }: { count: number }) {
    return <span className={`text-[13px] tabular-nums ${muted}`}>{count}</span>;
}

export default function Connections(props: Props) {
    return <ConnectionsScreen key={props.account} {...props} />;
}

function ConnectionsScreen({ connections, selectedConnectionId, checkedAt, mcpUrl, clients }: Props) {
    const { refreshFailed } = useFreshConnections();
    const { open, holding, sheet } = useConnectionSheet(connections, refreshFailed, selectedConnectionId);
    const rows = useRows(connections, holding);
    const now = useNow(checkedAt);
    const row = (connection: Connection) => (
        <ConnectionRow
            key={connection.id}
            connection={connection}
            twin={rows.twins.has(connection.id)}
            now={now}
            onOpen={() => open(connection.id)}
        />
    );
    return (
        <>
            <Head title="Connections" />
            <Page
                name="connections"
                top={
                    <div className="-mr-2 flex flex-wrap items-center justify-between">
                        <BackButton label="OS" href="/" screen="Home" />
                        {connections.length > 0 ? <GuideLink from="connections" /> : null}
                    </div>
                }
            >
                <LargeTitle>Connections</LargeTitle>
                {refreshFailed ? (
                    <div className="mt-4">
                        <RefreshFailed announce={!holding} />
                    </div>
                ) : null}
                {connections.length === 0 ? (
                    <div className="mt-5">
                        <FirstConnection mcpUrl={mcpUrl} clients={clients} from="connections" />
                    </div>
                ) : (
                    <>
                        {rows.active.length > 0 ? (
                            <>
                                <SectionLabel move="label-active" aside={<Count count={rows.active.length} />}>
                                    Active
                                </SectionLabel>
                                <ListCard move="card-active">{rows.active.map(row)}</ListCard>
                            </>
                        ) : (
                            <div
                                data-move=""
                                style={moveName('card-active')}
                                className={`mt-6 px-4 py-5 text-center ${card}`}
                            >
                                <p className="text-[16px] font-semibold">No active connections</p>
                                <p className={`mt-1 text-[14px] leading-[19px] ${muted}`}>
                                    No agent can reach your OS right now.
                                </p>
                            </div>
                        )}
                        {rows.blocked.length > 0 ? (
                            <>
                                <SectionLabel move="label-blocked" aside={<Count count={rows.blocked.length} />}>
                                    Blocked
                                </SectionLabel>
                                <ListCard move="card-blocked">{rows.blocked.map(row)}</ListCard>
                                <GroupNote move="note-blocked">
                                    The person who runs this OS doesn’t allow these apps right now. OS refuses their
                                    requests until that changes.
                                </GroupNote>
                            </>
                        ) : null}
                        {rows.ended.length > 0 ? (
                            <>
                                <SectionLabel move="label-ended" aside={<Count count={rows.ended.length} />}>
                                    Ended
                                </SectionLabel>
                                <ListCard move="card-ended">{rows.ended.map(row)}</ListCard>
                                <GroupNote move="note-ended">
                                    Ended connections can’t be used again. To reconnect an app, start from that app.
                                </GroupNote>
                            </>
                        ) : null}
                    </>
                )}
                {sheet}
            </Page>
        </>
    );
}
