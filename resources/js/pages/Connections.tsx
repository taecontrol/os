import { Head, router } from '@inertiajs/react';
import { Button } from '@ui-sdk/react/button';
import type { ClientKey } from '../components/clients';
import { Group, Screen } from '../components/sheet';
import { ClientTile, StatusPill, muted, type Status } from '../components/ui';

interface Connection {
    id: number;
    name: string;
    client: string;
    clientKey: ClientKey;
    connectedAt: string;
    endsAt: string;
    revokedAt: string | null;
    liveness: 'active' | 'blocked' | 'ended' | 'revoked';
}

interface Props {
    connections: Connection[];
    mcpUrl: string;
}

const shortDate = new Intl.DateTimeFormat('en', { month: 'short', day: 'numeric', year: 'numeric' });

const statusOf: Record<Connection['liveness'], Status> = {
    active: 'active',
    blocked: 'blocked',
    ended: 'ended',
    revoked: 'revoked',
};

export default function Connections({ connections, mcpUrl }: Props) {
    return (
        <>
            <Head title="Connections" />
            <Screen name="connections">
                <h1 tabIndex={-1} className="text-[34px] leading-[41px] font-bold tracking-[-0.02em] outline-none">
                    Connections
                </h1>
                <p className={`mt-2 text-[14px] ${muted}`}>{mcpUrl}</p>
                <Group className="mt-4 !grid-cols-1">
                    {connections.map((connection) => (
                        <div
                            key={connection.id}
                            data-connection={connection.id}
                            className="flex items-center gap-3 px-4 py-3"
                        >
                            <ClientTile
                                client={connection.clientKey}
                                size={36}
                                quiet={connection.liveness !== 'active'}
                            />
                            <div className="min-w-0 flex-1">
                                <p className="text-[16px] leading-[22px] font-semibold [overflow-wrap:anywhere]">
                                    {connection.name}
                                </p>
                                <p className={`text-[13px] leading-[18px] ${muted}`}>
                                    {connection.client} · connected {shortDate.format(new Date(connection.connectedAt))}{' '}
                                    · ends {shortDate.format(new Date(connection.endsAt))}
                                </p>
                            </div>
                            <StatusPill status={statusOf[connection.liveness]} />
                            {connection.liveness === 'active' ? (
                                <Button
                                    onClick={() => router.post(`/connections/${connection.id}/revocation`)}
                                    className="text-[15px] font-medium text-danger dark:text-danger-dark"
                                >
                                    Revoke
                                </Button>
                            ) : null}
                        </div>
                    ))}
                </Group>
            </Screen>
        </>
    );
}
