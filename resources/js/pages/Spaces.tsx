import { Head, router } from '@inertiajs/react';
import { Button } from '@ui-sdk/react/button';
import { useEffect, useMemo, useState } from 'react';
import { RefreshFailed, useFreshScreen, type Connection } from '../components/connections';
import { ResponsiveSheet } from '../components/overlays';
import {
    NameForm,
    SpaceDetail,
    allPaused,
    indexSpaceGrants,
    visit,
    type SpaceCapability,
    type SpaceGrantRow,
    type SpaceListing,
} from '../components/spaces';
import {
    BackButton,
    ChevronRightIcon,
    LargeTitle,
    Notice,
    Page,
    PlusIcon,
    SectionLabel,
    card,
    focusRing,
    groupRowButton,
    insetDivider,
    muted,
    primaryButton,
} from '../components/ui';

interface Props {
    account: number;
    spaces: SpaceListing[];
    grants: SpaceGrantRow[];
    capabilities: SpaceCapability[];
    connections: Connection[];
    selectedSpaceId: number | null;
    checkedAt: number;
}

export default function Spaces(props: Props) {
    return <SpacesScreen key={props.account} {...props} />;
}

function Count({ count }: { count: number }) {
    return <span className={`text-[13px] tabular-nums ${muted}`}>{count}</span>;
}

function SpacesScreen({ spaces, grants, capabilities, connections, selectedSpaceId }: Props) {
    const { refreshFailed } = useFreshScreen();
    const [creating, setCreating] = useState(false);
    const [notice, setNotice] = useState<string | null>(null);
    const index = useMemo(
        () => indexSpaceGrants(grants, connections, capabilities),
        [grants, connections, capabilities],
    );
    const shown = selectedSpaceId !== null ? spaces.find((space) => space.id === selectedSpaceId) : undefined;
    const open = spaces.filter((space) => index.isOpen(space.id));
    const closed = spaces.filter((space) => !index.isOpen(space.id));

    function hide() {
        router.replace({
            url: '/spaces',
            props: (current) => ({ ...current, selectedSpaceId: null }),
            preserveState: true,
            preserveScroll: true,
        });
    }

    useEffect(() => {
        if (selectedSpaceId !== null && !shown) hide();
    }, [selectedSpaceId, shown]);

    function show(id: number) {
        setNotice(null);
        router.push({
            url: `/spaces/${id}`,
            props: (current) => ({ ...current, selectedSpaceId: id }),
            preserveState: true,
            preserveScroll: true,
        });
    }

    function handleMissing() {
        setNotice('This Space was deleted.');
        router.flushAll();
        router.visit('/spaces', {
            replace: true,
            preserveState: true,
            preserveScroll: true,
            only: ['spaces', 'grants', 'capabilities', 'connections', 'selectedSpaceId', 'checkedAt'],
        });
    }

    const row = (space: SpaceListing) => {
        const holders = index.holders(space.id);
        return (
            <Button
                key={space.id}
                onClick={() => show(space.id)}
                data-space={space.id}
                className={`${groupRowButton} ${insetDivider} flex min-h-12 items-center gap-3 px-4 py-2.5 not-first:before:left-4`}
            >
                <span className="min-w-0 flex-1">
                    <span className="block text-[16px] leading-[21px] font-medium [overflow-wrap:anywhere]">
                        {space.name}
                    </span>
                    {holders.length > 0 ? (
                        <span className={`block text-[13px] leading-[18px] [overflow-wrap:anywhere] ${muted}`}>
                            {holders
                                .map((holder) =>
                                    holder.liveness === 'blocked' ? `${holder.name} (blocked)` : holder.name,
                                )
                                .join(', ')}
                        </span>
                    ) : null}
                </span>
                <ChevronRightIcon />
            </Button>
        );
    };

    return (
        <>
            <Head title={shown ? `${shown.name} · Spaces` : 'Spaces'} />
            <Page
                name="spaces"
                top={
                    <div className="-mr-2 flex flex-wrap items-center justify-between">
                        <BackButton label="OS" href="/" screen="Home" />
                        {spaces.length > 0 ? (
                            <Button
                                onClick={() => {
                                    setNotice(null);
                                    setCreating(true);
                                }}
                                className={`flex h-11 items-center gap-1.5 rounded-lg px-2 text-[16px] font-medium text-neutral-900 hover:bg-neutral-200/60 dark:text-neutral-100 dark:hover:bg-neutral-800 ${focusRing}`}
                            >
                                <PlusIcon />
                                New Space
                            </Button>
                        ) : null}
                    </div>
                }
            >
                <LargeTitle>Spaces</LargeTitle>
                {refreshFailed ? (
                    <div className="mt-4">
                        <RefreshFailed />
                    </div>
                ) : null}
                {notice ? (
                    <div className="mt-4 animate-note-in">
                        <Notice tone="quiet" announce>
                            {notice}
                        </Notice>
                    </div>
                ) : null}
                {allPaused(capabilities) ? (
                    <div className="mt-4">
                        <Notice tone="quiet">
                            Spaces are paused on this OS. Your Spaces and permissions are kept.
                        </Notice>
                    </div>
                ) : null}
                {spaces.length === 0 ? (
                    <div className={`mt-6 px-4 py-5 text-center ${card}`}>
                        <p className="text-[16px] font-semibold">No Spaces yet</p>
                        <p className={`mt-1 text-[14px] leading-[19px] text-pretty ${muted}`}>
                            Separate what your agents can reach. New Spaces start closed.
                        </p>
                        <Button
                            onClick={() => {
                                setNotice(null);
                                setCreating(true);
                            }}
                            className={`${primaryButton} mt-4`}
                        >
                            New Space
                        </Button>
                    </div>
                ) : (
                    <>
                        {open.length > 0 ? (
                            <>
                                <SectionLabel aside={<Count count={open.length} />}>Open to agents</SectionLabel>
                                <div className={`overflow-hidden ${card}`}>{open.map(row)}</div>
                            </>
                        ) : null}
                        {closed.length > 0 ? (
                            <>
                                <SectionLabel aside={<Count count={closed.length} />}>Closed</SectionLabel>
                                <div className={`overflow-hidden ${card}`}>{closed.map(row)}</div>
                            </>
                        ) : null}
                    </>
                )}
                <ResponsiveSheet open={shown !== undefined} onOpenChange={(next) => !next && hide()}>
                    {shown ? (
                        <SpaceDetail
                            key={shown.id}
                            space={shown}
                            index={index}
                            capabilities={capabilities}
                            connections={connections}
                            onMissing={handleMissing}
                            onDeleted={() => setNotice(null)}
                        />
                    ) : null}
                </ResponsiveSheet>
                <ResponsiveSheet open={creating} onOpenChange={setCreating}>
                    {creating ? (
                        <NameForm
                            title="New Space"
                            initial=""
                            hint="Starts closed to all connections."
                            submitLabel="Create Space"
                            focus={false}
                            onSubmit={(name) => visit('post', '/spaces', { name }).then(() => setCreating(false))}
                            onCancel={() => setCreating(false)}
                        />
                    ) : null}
                </ResponsiveSheet>
            </Page>
        </>
    );
}
