import { Head, router } from '@inertiajs/react';
import { Button } from '@ui-sdk/react/button';
import { Dialog, DialogBackdrop, DialogContent } from '@ui-sdk/react/dialog';
import { useState, type ReactNode } from 'react';
import type { Connection } from '../components/connections';
import { useMedia } from '../components/list-motion';
import {
    NameForm,
    SpaceDetail,
    allPaused,
    holdersOf,
    isOpen,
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

function Sheet({
    open,
    onOpenChange,
    onClosed,
    children,
}: {
    open: boolean;
    onOpenChange: (open: boolean) => void;
    onClosed?: () => void;
    children: ReactNode;
}) {
    const centered = useMedia('(min-width: 768px), (prefers-reduced-motion: reduce)');
    return (
        <Dialog
            open={open}
            presentation={centered ? 'dialog' : 'sheet'}
            onOpenChange={onOpenChange}
            onOpenChangeComplete={(next) => !next && onClosed?.()}
        >
            <DialogBackdrop data-fade={centered ? '' : undefined} className="fixed inset-0 bg-black/30" />
            <DialogContent
                initialFocus="content"
                className="flex max-h-[calc(100dvh-24px)] flex-col bg-neutral-50 outline-none data-[presentation=dialog]:fixed data-[presentation=dialog]:top-1/2 data-[presentation=dialog]:left-1/2 data-[presentation=dialog]:w-[min(424px,calc(100vw-24px))] data-[presentation=dialog]:-translate-x-1/2 data-[presentation=dialog]:-translate-y-1/2 data-[presentation=dialog]:rounded-[18px] data-[presentation=dialog]:pt-2 data-[presentation=dialog]:pb-4 data-[presentation=dialog]:ring-1 data-[presentation=dialog]:ring-black/[0.08] data-[presentation=sheet]:w-full data-[presentation=sheet]:rounded-t-[16px] data-[presentation=sheet]:pt-2 data-[presentation=sheet]:pb-[calc(var(--safe-bottom)+16px)] dark:bg-neutral-900 dark:data-[presentation=dialog]:ring-white/[0.08]"
            >
                {centered ? null : (
                    <div
                        aria-hidden="true"
                        className="mx-auto h-1 w-9 rounded-full bg-neutral-300 dark:bg-neutral-700"
                    />
                )}
                <div className="min-h-0 flex-1 overflow-y-auto px-4 md:px-6">{children}</div>
            </DialogContent>
        </Dialog>
    );
}

function SpacesScreen({ spaces, grants, capabilities, connections, selectedSpaceId }: Props) {
    const [lastShownId, setLastShownId] = useState(selectedSpaceId);
    const [creating, setCreating] = useState(false);
    if (selectedSpaceId !== null && selectedSpaceId !== lastShownId) setLastShownId(selectedSpaceId);
    const shown = spaces.find((space) => space.id === (selectedSpaceId ?? lastShownId));
    const open = spaces.filter((space) => isOpen(space.id, grants, connections, capabilities));
    const closed = spaces.filter((space) => !open.includes(space));

    function show(id: number) {
        router.push({
            url: `/spaces/${id}`,
            props: (current) => ({ ...current, selectedSpaceId: id }),
            preserveState: true,
            preserveScroll: true,
        });
    }

    function hide() {
        router.replace({
            url: '/spaces',
            props: (current) => ({ ...current, selectedSpaceId: null }),
            preserveState: true,
            preserveScroll: true,
        });
    }

    const row = (space: SpaceListing) => {
        const holders = holdersOf(space.id, grants, connections);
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
            <Head title={shown && selectedSpaceId !== null ? `${shown.name} · Spaces` : 'Spaces'} />
            <Page
                name="spaces"
                top={
                    <div className="-mr-2 flex flex-wrap items-center justify-between">
                        <BackButton label="OS" href="/" screen="Home" />
                        {spaces.length > 0 ? (
                            <Button
                                onClick={() => setCreating(true)}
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
                        <Button onClick={() => setCreating(true)} className={`${primaryButton} mt-4`}>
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
                <Sheet open={selectedSpaceId !== null && shown !== undefined} onOpenChange={(next) => !next && hide()}>
                    {shown ? (
                        <SpaceDetail
                            key={shown.id}
                            space={shown}
                            grants={grants}
                            capabilities={capabilities}
                            connections={connections}
                        />
                    ) : null}
                </Sheet>
                <Sheet open={creating} onOpenChange={setCreating}>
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
                </Sheet>
            </Page>
        </>
    );
}
