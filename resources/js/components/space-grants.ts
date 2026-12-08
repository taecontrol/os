import type { ClientKey } from './clients';
import { deferredSheet } from './deferred-sheet';
import { preloader } from './idle';
import type { InboxEntrySummary } from './inbox';
import type { Status } from './ui';

export interface SpaceListing {
    id: number;
    name: string;
}

export interface SpaceGrantRow {
    connectionId: number;
    spaceId: number;
    capability: string;
    mode: 'allow' | 'ask' | 'deny';
}

export interface SpaceCapability {
    key: string;
    title: string;
    on: boolean;
}

export interface SpaceAccess {
    connectionId: number;
    spaces: SpaceListing[];
    grants: SpaceGrantRow[];
    capabilities: SpaceCapability[];
    recent: InboxEntrySummary[];
}

export interface Holder {
    id: number;
    name: string;
    client: string;
    clientKey: ClientKey;
    liveness: Status;
}

export interface SpacesSummary {
    total: number;
    open: number;
    paused: boolean;
}

export function hasEnded(liveness: Status) {
    return liveness === 'revoked' || liveness === 'ended';
}

function reaching(grant: SpaceGrantRow) {
    return grant.mode === 'allow' || grant.mode === 'ask';
}

export interface SpaceGrantIndex {
    keys: (connectionId: number, spaceId: number) => string[];
    holders: (spaceId: number) => Holder[];
    isOpen: (spaceId: number) => boolean;
}

export function indexSpaceGrants(
    grants: SpaceGrantRow[],
    connections: Holder[],
    capabilities: SpaceCapability[],
): SpaceGrantIndex {
    const byPair = new Map<string, string[]>();
    const spacesByConnection = new Map<number, Set<number>>();
    const openSpaces = new Set<number>();
    const on = new Set(capabilities.filter((capability) => capability.on).map((capability) => capability.key));
    const activeIds = new Set(
        connections.filter((connection) => connection.liveness === 'active').map((connection) => connection.id),
    );

    for (const grant of grants) {
        if (!reaching(grant)) continue;
        const pairKey = `${grant.connectionId}:${grant.spaceId}`;
        const list = byPair.get(pairKey);
        if (list) list.push(grant.capability);
        else byPair.set(pairKey, [grant.capability]);

        let connectionSpaces = spacesByConnection.get(grant.connectionId);
        if (!connectionSpaces) {
            connectionSpaces = new Set();
            spacesByConnection.set(grant.connectionId, connectionSpaces);
        }
        connectionSpaces.add(grant.spaceId);

        if (activeIds.has(grant.connectionId) && on.has(grant.capability)) {
            openSpaces.add(grant.spaceId);
        }
    }

    const holdersBySpace = new Map<number, Holder[]>();
    for (const connection of connections) {
        if (hasEnded(connection.liveness)) continue;
        const spaceIds = spacesByConnection.get(connection.id);
        if (!spaceIds) continue;
        for (const spaceId of spaceIds) {
            const list = holdersBySpace.get(spaceId);
            if (list) list.push(connection);
            else holdersBySpace.set(spaceId, [connection]);
        }
    }

    return {
        keys: (connectionId, spaceId) => byPair.get(`${connectionId}:${spaceId}`) ?? [],
        holders: (spaceId) => holdersBySpace.get(spaceId) ?? [],
        isOpen: (spaceId) => openSpaces.has(spaceId),
    };
}

export function allPaused(capabilities: SpaceCapability[]) {
    return capabilities.length > 0 && capabilities.every((capability) => !capability.on);
}

const loadSpaceSheets = preloader(() => import('./spaces'));

export function preloadSpaceSheets() {
    void loadSpaceSheets().catch(() => undefined);
}

export const NewSpaceSheet = deferredSheet(loadSpaceSheets, (module) => module.NewSpaceSheet);

export const SpaceDetailSheet = deferredSheet(loadSpaceSheets, (module) => module.SpaceDetailSheet);

export async function fetchSpaceAccess(connectionId: number): Promise<SpaceAccess> {
    const response = await fetch(`/connections/${connectionId}/spaces`, {
        headers: { Accept: 'application/json' },
        credentials: 'same-origin',
        cache: 'no-store',
    });
    if (!response.ok) throw new Error('Couldn’t load Space access.');
    return (await response.json()) as SpaceAccess;
}

const intentAccessLifetime = 3_000;

const intentAccess = new Map<number, { read: Promise<SpaceAccess>; expiry: number }>();

export function prefetchConnectionAccess(connectionId: number) {
    if (intentAccess.has(connectionId)) return;
    const read = fetchSpaceAccess(connectionId);
    read.catch(() => undefined);
    const expiry = window.setTimeout(() => intentAccess.delete(connectionId), intentAccessLifetime);
    intentAccess.set(connectionId, { read, expiry });
}

export function takeConnectionAccess(connectionId: number): Promise<SpaceAccess> {
    const pending = intentAccess.get(connectionId);
    if (!pending) return fetchSpaceAccess(connectionId);
    window.clearTimeout(pending.expiry);
    intentAccess.delete(connectionId);
    return pending.read;
}
