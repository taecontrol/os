import { Head, usePage } from '@inertiajs/react';
import { Accordion, AccordionHeader, AccordionItem, AccordionPanel, AccordionTrigger } from '@ui-sdk/react/accordion';
import type { ClientKey } from '../components/clients';
import { Address, type ClientListing } from '../components/connections';
import { RefreshFailed, useFreshScreen } from '../components/freshness';
import {
    BackButton,
    ChevronDownIcon,
    ClientTile,
    CodeLine,
    LargeTitle,
    Notice,
    Page,
    SectionLabel,
    card,
    caution,
    groupRowButton,
    insetDivider,
    muted,
} from '../components/ui';

interface Props {
    mcpUrl: string;
    clients: ClientListing[];
}

interface Step {
    text: string;
    code?: string;
}

function setupOf(client: ClientKey, mcpUrl: string): { lead: string; steps: Step[] } {
    switch (client) {
        case 'claude-ai':
            return {
                lead: 'On claude.ai or in the Claude app',
                steps: [
                    { text: 'Open Customize, then Connectors. Choose Add, then Add custom connector.' },
                    { text: 'Name it OS and paste this address as the MCP server URL.', code: mcpUrl },
                    {
                        text: 'Keep Claude’s published identity for sign-in, then choose Add and Connect. OS opens and asks you to approve it.',
                    },
                ],
            };
        case 'claude-code':
            return {
                lead: 'In a terminal on your computer',
                steps: [
                    { text: 'Add OS as an MCP server.', code: `claude mcp add --transport http os ${mcpUrl}` },
                    { text: 'In Claude Code, run /mcp, pick os, and choose Authenticate.', code: '/mcp' },
                    { text: 'Your browser opens OS and asks you to approve it.' },
                ],
            };
        case 'codex':
            return {
                lead: 'In a terminal on your computer',
                steps: [
                    {
                        text: 'Add OS as an MCP server. Codex opens your browser, and OS asks you to approve it.',
                        code: `codex mcp add os --url ${mcpUrl}`,
                    },
                    {
                        text: 'Only if Codex doesn’t say “Successfully logged in”, sign in to OS from Codex.',
                        code: 'codex mcp login os',
                    },
                ],
            };
        case 'cursor':
            return {
                lead: 'In Cursor cloud agents and bots',
                steps: [
                    { text: 'Open your MCP server settings and add a new HTTP MCP server.' },
                    {
                        text: 'Paste this address as the MCP server URL. Cursor connects from the web, so your OS needs an HTTPS address it can reach.',
                        code: mcpUrl,
                    },
                    { text: 'Start OAuth sign-in. Cursor opens OS and asks you to approve the connection.' },
                ],
            };
    }
}

function Steps({ steps }: { steps: Step[] }) {
    return (
        <ol className="space-y-4">
            {steps.map((step, index) => (
                <li key={index} className="flex gap-3">
                    <span className="grid size-6 shrink-0 place-items-center rounded-full bg-neutral-900 text-[13px] font-semibold text-white dark:bg-neutral-100 dark:text-neutral-900">
                        {index + 1}
                    </span>
                    <div className="min-w-0 flex-1 pt-0.5">
                        <p className="text-[15px] leading-[20px] text-pretty">{step.text}</p>
                        {step.code ? <CodeLine text={step.code} /> : null}
                    </div>
                </li>
            ))}
        </ol>
    );
}

function NotAllowed({ client }: { client: string }) {
    return (
        <Notice tone="quiet">
            The person who runs this OS doesn’t allow {client} right now, so OS refuses it. Ask them to allow {client}{' '}
            before you set it up.
        </Notice>
    );
}

export default function Guide({ mcpUrl, clients }: Props) {
    const { refreshFailed } = useFreshScreen();
    const { url } = usePage();
    const fromConnections = new URLSearchParams(url.split('?')[1] ?? '').get('from') === 'connections';
    const allowed = clients.filter((client) => client.allowed);
    return (
        <>
            <Head title="Connect an agent" />
            <Page
                name="guide"
                top={
                    fromConnections ? (
                        <BackButton label="Connections" href="/connections" screen="Connections" />
                    ) : (
                        <BackButton label="OS" href="/" screen="Home" />
                    )
                }
            >
                <LargeTitle>Connect an agent</LargeTitle>
                <p className={`mt-2 text-[15px] leading-[21px] text-pretty ${muted}`}>
                    Start in the app you want to connect. It opens OS so you can approve it, and the connection then
                    shows up on Home.
                </p>
                {refreshFailed ? (
                    <div className="mt-4">
                        <RefreshFailed />
                    </div>
                ) : null}
                {allowed.length === 0 ? (
                    <div className="mt-4">
                        <Notice tone="quiet">
                            No app can connect to this OS yet. The person who runs it chooses which apps can connect.
                        </Notice>
                    </div>
                ) : null}
                <SectionLabel>Your OS address</SectionLabel>
                <Address url={mcpUrl} />
                <SectionLabel>Steps for each app</SectionLabel>
                <Accordion
                    defaultValue={allowed.slice(0, 1).map((client) => client.key)}
                    className={`overflow-hidden ${card}`}
                >
                    {clients.map((client) => {
                        const setup = setupOf(client.key, mcpUrl);
                        return (
                            <AccordionItem
                                key={client.key}
                                value={client.key}
                                className={`${insetDivider} not-first:before:left-4`}
                            >
                                <AccordionHeader>
                                    <AccordionTrigger
                                        className={`${groupRowButton} flex items-center gap-3 px-4 py-3 tight:px-3`}
                                    >
                                        <ClientTile client={client.key} size={32} quiet={!client.allowed} />
                                        <span className="min-w-0 flex-1">
                                            <span className="block text-[16px] leading-[21px] font-semibold">
                                                {client.name}
                                            </span>
                                            <span
                                                className={`block text-[13px] leading-[18px] ${client.allowed ? muted : `font-medium ${caution}`}`}
                                            >
                                                {client.allowed ? setup.lead : 'Not allowed on this OS'}
                                            </span>
                                        </span>
                                        <ChevronDownIcon />
                                    </AccordionTrigger>
                                </AccordionHeader>
                                <AccordionPanel>
                                    <div className="px-4 pt-1 pb-4 tight:px-3">
                                        {client.allowed ? (
                                            <Steps steps={setup.steps} />
                                        ) : (
                                            <NotAllowed client={client.name} />
                                        )}
                                    </div>
                                </AccordionPanel>
                            </AccordionItem>
                        );
                    })}
                </Accordion>
            </Page>
        </>
    );
}
