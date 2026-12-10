import { Head, router } from '@inertiajs/react';
import { Button } from '@ui-sdk/react/button';
import { DialogClose } from '@ui-sdk/react/dialog';
import { useState } from 'react';
import { RefreshFailed, useFreshScreen } from '../components/freshness';
import { ConfirmAlert, ResponsiveSheet } from '../components/overlays';
import { DangerButton, NameForm, Problem, StepHeading, isMissing, messageOf, visit } from '../components/sheet-steps';
import {
    BackButton,
    ChevronRightIcon,
    LargeTitle,
    Notice,
    Page,
    PlusIcon,
    card,
    focusRing,
    groupRowButton,
    insetDivider,
    muted,
    primaryButton,
    quietButton,
} from '../components/ui';

interface AgentListing {
    id: number;
    name: string;
    createdAt: string;
    createdVia: string | null;
}

interface Props {
    account: number;
    agents: AgentListing[];
    limit: number;
}

const namePlaceholder = 'Scout, Ledger…';
const deletedNotice = 'This agent was deleted.';

export default function Agents(props: Props) {
    return <AgentsScreen key={props.account} {...props} />;
}

function addedBy(agent: AgentListing) {
    return agent.createdVia === null ? 'Added by you' : `Added via ${agent.createdVia}`;
}

function AgentsScreen({ agents, limit }: Props) {
    const { refreshFailed } = useFreshScreen();
    const [creating, setCreating] = useState(false);
    const [selectedId, setSelectedId] = useState<number | null>(null);
    const [notice, setNotice] = useState<string | null>(null);
    const selected = agents.find((agent) => agent.id === selectedId);
    const full = agents.length >= limit;

    function startCreating() {
        setNotice(null);
        setCreating(true);
    }

    function handleMissing() {
        setSelectedId(null);
        setNotice(deletedNotice);
        router.reload({ only: ['agents'] });
    }

    return (
        <>
            <Head title="Agents" />
            <Page
                name="agents"
                top={
                    <div className="-mr-2 flex flex-wrap items-center justify-between">
                        <BackButton label="OS" href="/" screen="Home" />
                        {agents.length > 0 && !full ? (
                            <Button
                                onClick={startCreating}
                                className={`flex h-11 items-center gap-1.5 rounded-lg px-2 text-[16px] font-medium text-neutral-900 hover:bg-neutral-200/60 dark:text-neutral-100 dark:hover:bg-neutral-800 ${focusRing}`}
                            >
                                <PlusIcon />
                                New agent
                            </Button>
                        ) : null}
                    </div>
                }
            >
                <LargeTitle>Agents</LargeTitle>
                <p className={`mt-1 px-1 text-[14px] leading-[19px] text-pretty ${muted}`}>
                    The bots that work for you. An agent can sign a call with one of these names, and OS shows it next
                    to the connection it came through. OS can’t verify the name.
                </p>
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
                {full ? (
                    <div className="mt-4">
                        <Notice tone="quiet">
                            You have {limit} agents, the most OS keeps. Delete one to add another.
                        </Notice>
                    </div>
                ) : null}
                {agents.length === 0 ? (
                    <div className={`mt-6 px-4 py-5 text-center ${card}`}>
                        <p className="text-[16px] font-semibold">No agents yet</p>
                        <p className={`mt-1 text-[14px] leading-[19px] text-pretty ${muted}`}>
                            Name the bots that work for you. Agents can also add themselves.
                        </p>
                        <Button onClick={startCreating} className={`${primaryButton} mt-4`}>
                            New agent
                        </Button>
                    </div>
                ) : (
                    <div className={`mt-5 overflow-hidden ${card}`}>
                        {agents.map((agent) => (
                            <Button
                                key={agent.id}
                                onClick={() => {
                                    setNotice(null);
                                    setSelectedId(agent.id);
                                }}
                                data-agent={agent.id}
                                className={`${groupRowButton} ${insetDivider} flex min-h-12 items-center gap-3 px-4 py-2.5 not-first:before:left-4`}
                            >
                                <span className="min-w-0 flex-1">
                                    <span className="block text-[16px] leading-[21px] font-medium [overflow-wrap:anywhere]">
                                        {agent.name}
                                    </span>
                                    <span
                                        className={`block text-[13px] leading-[18px] [overflow-wrap:anywhere] ${muted}`}
                                    >
                                        {addedBy(agent)}
                                    </span>
                                </span>
                                <ChevronRightIcon />
                            </Button>
                        ))}
                    </div>
                )}
                <AgentSheet agent={selected} onHide={() => setSelectedId(null)} onMissing={handleMissing} />
                <ResponsiveSheet open={creating} onOpenChange={setCreating}>
                    <NameForm
                        title="New agent"
                        initial=""
                        hint="The name this agent signs with."
                        placeholder={namePlaceholder}
                        submitLabel="Add agent"
                        focus={false}
                        onSubmit={(name) => visit('post', '/agents', { name }).then(() => setCreating(false))}
                        onCancel={() => setCreating(false)}
                    />
                </ResponsiveSheet>
            </Page>
        </>
    );
}

function AgentSheet({
    agent,
    onHide,
    onMissing,
}: {
    agent: AgentListing | undefined;
    onHide: () => void;
    onMissing: () => void;
}) {
    const [held, setHeld] = useState(agent);
    if (agent && agent !== held) setHeld(agent);
    const shown = agent ?? held;
    return (
        <ResponsiveSheet
            open={agent !== undefined}
            onOpenChange={(next) => !next && onHide()}
            onClosed={() => setHeld(undefined)}
        >
            {shown ? <AgentDetail key={shown.id} agent={shown} onMissing={onMissing} /> : null}
        </ResponsiveSheet>
    );
}

function AgentDetail({ agent, onMissing }: { agent: AgentListing; onMissing: () => void }) {
    const [renaming, setRenaming] = useState(false);
    const [moved, setMoved] = useState(false);
    const [deleting, setDeleting] = useState(false);
    const [problem, setProblem] = useState<string | null>(null);
    const missingOr = (error: unknown) => {
        if (isMissing(error)) {
            onMissing();
            return true;
        }
        return false;
    };

    if (renaming) {
        return (
            <NameForm
                title="Rename agent"
                initial={agent.name}
                hint="Past activity shows the new name."
                placeholder={namePlaceholder}
                submitLabel="Save"
                backLabel={agent.name}
                focus
                onSubmit={(name) =>
                    visit('put', `/agents/${agent.id}`, { name }).then(
                        () => {
                            setMoved(true);
                            setRenaming(false);
                        },
                        (error: unknown) => {
                            if (!missingOr(error)) throw error;
                        },
                    )
                }
                onCancel={() => {
                    setMoved(true);
                    setRenaming(false);
                }}
            />
        );
    }

    return (
        <div className="mx-auto max-w-[420px]">
            <div className="mt-4 flex items-center gap-3">
                <StepHeading
                    focus={moved}
                    className="min-w-0 flex-1 text-[20px] leading-[25px] font-semibold [overflow-wrap:anywhere]"
                >
                    {agent.name}
                </StepHeading>
                <Button
                    onClick={() => setRenaming(true)}
                    className={`-my-1.5 -mr-1.5 flex min-h-11 shrink-0 items-center rounded-full px-1.5 ${focusRing}`}
                >
                    <span className="flex h-8 items-center rounded-full bg-neutral-200/80 px-3.5 text-[14px] font-medium text-neutral-900 hover:bg-neutral-200 active:bg-neutral-300 dark:bg-neutral-800 dark:text-neutral-100 dark:hover:bg-neutral-700">
                        Rename
                    </span>
                </Button>
            </div>
            <p className={`mt-1 text-[14px] leading-[19px] ${muted}`}>{addedBy(agent)}</p>
            <Problem message={problem} />
            <DangerButton onClick={() => setDeleting(true)}>Delete agent</DangerButton>
            <DialogClose className={`${quietButton} mt-2`}>Done</DialogClose>
            <ConfirmAlert
                open={deleting}
                onOpenChange={setDeleting}
                title={`Delete “${agent.name}”?`}
                description={`OS will refuse calls signed as ${agent.name}. Past activity keeps the name, marked as deleted.`}
                confirmLabel="Delete"
                onConfirm={() => {
                    setProblem(null);
                    visit('delete', `/agents/${agent.id}`, {}, { replace: true }).then(
                        () => undefined,
                        (error: unknown) => {
                            if (!missingOr(error)) setProblem(messageOf(error));
                        },
                    );
                }}
            />
        </div>
    );
}
