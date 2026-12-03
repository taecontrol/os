import { Head } from '@inertiajs/react';
import { Button } from '@ui-sdk/react/button';
import { SegmentedControl, SegmentedControlIndicator, SegmentedControlItem } from '@ui-sdk/react/segmented-control';
import { useEffect, useRef, useState, type FormEvent, type KeyboardEvent, type ReactNode } from 'react';
import { codePoints, sameName, type ClientKey } from '../../components/clients';
import { Breakable, Group, TextRow, focusField } from '../../components/sheet';
import {
    ClientTile,
    Fade,
    LockIcon,
    Notice,
    OsMark,
    PersonIcon,
    ReturnIcon,
    Spinner,
    focusRing,
    muted,
    primaryButton,
    secondaryButton,
} from '../../components/ui';

type Destination = { kind: 'web'; label: string } | { kind: 'thisComputer'; label: string };

type Decision = 'approve' | 'deny';

interface Props {
    client: string;
    clientKey: ClientKey;
    person: string;
    email: string;
    destination: Destination;
    name: string;
    lifetimes: number[];
    defaultLifetime: number;
    nameLength: number;
    namesInUse: string[];
    action: string;
    account: number;
    csrfToken: string;
    fields: [string, string][];
}

const longDate = new Intl.DateTimeFormat('en', { month: 'long', day: 'numeric', year: 'numeric' });

function endsAfter(days: number) {
    const ends = new Date();
    ends.setDate(ends.getDate() + days);
    return longDate.format(ends);
}

function nameProblem(name: string, limit: number) {
    const length = codePoints(name.trim());
    if (length === 0) return 'Give this connection a name.';
    if (length > limit) return `Use ${limit} characters or fewer. This name has ${length}.`;
    return undefined;
}

function finishFieldOnEnter(event: KeyboardEvent<HTMLFormElement>) {
    const field = event.target;
    if (
        event.key !== 'Enter' ||
        event.nativeEvent.isComposing ||
        !(field instanceof HTMLInputElement) ||
        field.type !== 'text'
    )
        return;
    event.preventDefault();
    field.blur();
}

function Fact({ icon, title, children }: { icon: ReactNode; title: ReactNode; children: ReactNode }) {
    return (
        <li className="flex gap-3.5 tight:gap-2.5">
            <span className="mt-0.5 grid size-9 shrink-0 place-items-center rounded-full bg-neutral-200/70 text-neutral-600 tight:size-7 dark:bg-neutral-800 dark:text-neutral-300">
                {icon}
            </span>
            <div className="min-w-0">
                <p className="text-[16px] leading-[22px] font-semibold [overflow-wrap:anywhere]">{title}</p>
                <p className={`text-[14px] leading-[19px] ${muted}`}>{children}</p>
            </div>
        </li>
    );
}

function NameCount({ name, limit }: { name: string; limit: number }) {
    const length = codePoints(name.trim());
    if (length < limit - 12) return null;
    return (
        <span
            aria-hidden="true"
            className={`shrink-0 tabular-nums ${length > limit ? 'text-danger dark:text-danger-dark' : ''}`}
        >
            {length} of {limit}
        </span>
    );
}

export default function Consent(props: Props) {
    const [name, setName] = useState(props.name);
    const [lifetime, setLifetime] = useState(props.defaultLifetime);
    const [problem, setProblem] = useState<string>();
    const [busy, setBusy] = useState<Decision | null>(null);
    const form = useRef<HTMLFormElement>(null);
    const decision = useRef<HTMLInputElement>(null);
    const onThisComputer = props.destination.kind === 'thisComputer';
    const inUse = props.namesInUse.find((used) => sameName(used, name));

    useEffect(() => {
        const settle = (event: PageTransitionEvent) => {
            if (event.persisted) setBusy(null);
        };
        window.addEventListener('pageshow', settle);
        return () => window.removeEventListener('pageshow', settle);
    }, []);

    function submit(event: FormEvent<HTMLFormElement>) {
        if (busy) {
            event.preventDefault();
            return;
        }
        const submitter = (event.nativeEvent as SubmitEvent).submitter;
        const chosen: Decision =
            submitter instanceof HTMLButtonElement && submitter.value === 'deny' ? 'deny' : 'approve';
        if (chosen === 'approve') {
            const found = nameProblem(name, props.nameLength);
            setProblem(found);
            if (found) {
                event.preventDefault();
                focusField(form.current, 'name');
                return;
            }
        }
        if (decision.current) decision.current.value = chosen;
        setBusy(chosen);
    }

    return (
        <>
            <Head title={`Connect ${props.client}`} />
            <main
                data-screen="consent"
                className="flex min-h-dvh flex-col px-[calc(var(--safe-left)+16px)] pt-[calc(var(--safe-top)+28px)] [view-transition-name:screen] tight:pt-[calc(var(--safe-top)+16px)] roomy:justify-center roomy:py-10"
            >
                <form
                    ref={form}
                    method="post"
                    action={props.action}
                    noValidate
                    onSubmit={submit}
                    onKeyDown={finishFieldOnEnter}
                    aria-busy={busy ? true : undefined}
                    className="mx-auto w-full max-w-[420px] pb-[calc(var(--safe-bottom)+28px)] pinned:pb-[calc(var(--safe-bottom)+136px)] roomy:max-w-[484px] roomy:rounded-[22px] roomy:bg-neutral-100/70 roomy:px-8 roomy:pt-8 roomy:pb-7 roomy:shadow-[0_30px_60px_-30px_oklch(0_0_0/0.25)] roomy:ring-1 roomy:ring-black/[0.05] dark:roomy:bg-neutral-900/50 dark:roomy:ring-white/[0.06]"
                >
                    <input type="hidden" name="_token" value={props.csrfToken} />
                    <input type="hidden" name="account" value={props.account} />
                    <input ref={decision} type="hidden" name="decision" defaultValue="approve" />
                    <input type="hidden" name="lifetime" value={lifetime} />
                    {props.fields.map(([field, value]) => (
                        <input key={field} type="hidden" name={field} value={value} />
                    ))}
                    <div className="flex items-center gap-2" aria-hidden="true">
                        <ClientTile client={props.clientKey} size={48} />
                        <span className="flex gap-1">
                            <span className="size-1 rounded-full bg-neutral-300 dark:bg-neutral-700" />
                            <span className="size-1 rounded-full bg-neutral-300 dark:bg-neutral-700" />
                            <span className="size-1 rounded-full bg-neutral-300 dark:bg-neutral-700" />
                        </span>
                        <OsMark size={48} />
                    </div>
                    <h1
                        tabIndex={-1}
                        className="mt-4 text-[28px] leading-[34px] font-bold tracking-[-0.015em] text-balance outline-none tight:text-[22px] tight:leading-[27px]"
                    >
                        {props.client} wants to connect to your&nbsp;OS
                    </h1>
                    {onThisComputer ? (
                        <div className="mt-4">
                            <Notice>
                                <strong className="font-semibold">
                                    Continue only if you just started this in {props.client} on this computer.
                                </strong>{' '}
                                OS can’t tell which program here is asking. If someone sent you this link, choose Deny.
                            </Notice>
                        </div>
                    ) : null}
                    <ul className="mt-5 space-y-3.5">
                        <Fact icon={<PersonIcon />} title={props.person}>
                            Signed in as <Breakable text={props.email} />
                        </Fact>
                        <Fact
                            icon={<ReturnIcon />}
                            title={`Returns to ${onThisComputer ? 'this computer' : props.destination.label}`}
                        >
                            {onThisComputer ? (
                                <>
                                    At{' '}
                                    <span className="font-mono text-[13px] text-neutral-700 dark:text-neutral-200">
                                        {props.destination.label}
                                    </span>
                                    . After you decide, OS sends you back there.
                                </>
                            ) : (
                                'After you decide, OS sends you back there.'
                            )}
                        </Fact>
                        <Fact icon={<LockIcon />} title="It can’t do anything yet">
                            Connecting shares none of your data. You choose what {props.client} can do later.
                        </Fact>
                    </ul>
                    <Group className="mt-6 tight:!grid-cols-1" invalid={problem !== undefined}>
                        <TextRow
                            name="name"
                            label="Name"
                            value={name}
                            autoComplete="off"
                            enterKeyHint="done"
                            invalid={problem}
                            hint={
                                inUse
                                    ? `You already have a connection named “${inUse}”. Add where this one runs, like “${props.client} on my laptop”.`
                                    : 'Shown in your connections. You can rename it.'
                            }
                            hintAside={<NameCount name={name} limit={props.nameLength} />}
                            onValueChange={(value: string) => {
                                setName(value);
                                if (problem) setProblem(undefined);
                            }}
                        />
                        <div className="relative col-span-full px-4 pt-3 pb-3.5 before:absolute before:top-0 before:right-0 before:left-4 before:h-px before:bg-neutral-200 dark:before:bg-neutral-800">
                            <div className="flex flex-wrap items-baseline justify-between gap-x-3">
                                <span id="lasts" className="text-[16px] leading-[22px] font-medium">
                                    Lasts
                                </span>
                                <span aria-live="polite" className={`text-[14px] leading-[22px] tabular-nums ${muted}`}>
                                    <Fade on={String(lifetime)}>Ends {endsAfter(lifetime)}</Fade>
                                </span>
                            </div>
                            <SegmentedControl
                                aria-labelledby="lasts"
                                value={String(lifetime)}
                                onValueChange={(value) => value && setLifetime(Number(value))}
                                className="relative isolate mt-2 flex h-10 rounded-[10px] bg-neutral-200/70 p-0.5 tight:h-auto tight:flex-col dark:bg-neutral-800"
                            >
                                <SegmentedControlIndicator className="absolute -z-10 rounded-[8px] bg-white shadow-[0_1px_2px_oklch(0_0_0/0.12),0_0_0_0.5px_oklch(0_0_0/0.06)] dark:bg-neutral-600" />
                                {props.lifetimes.map((days) => (
                                    <SegmentedControlItem
                                        key={days}
                                        value={String(days)}
                                        className={`flex-1 rounded-[8px] text-[15px] font-medium text-neutral-600 tight:h-9 tight:flex-none data-checked:text-neutral-900 dark:text-neutral-300 dark:data-checked:text-white ${focusRing}`}
                                    >
                                        {days} days
                                    </SegmentedControlItem>
                                ))}
                            </SegmentedControl>
                        </div>
                    </Group>
                    <div className="mt-6 pinned:fixed pinned:inset-x-0 pinned:bottom-0 pinned:z-10 pinned:mt-0 pinned:border-t pinned:border-black/[0.06] pinned:bg-neutral-50/85 pinned:px-[calc(var(--safe-left)+16px)] pinned:pt-3 pinned:pb-[calc(var(--safe-bottom)+14px)] pinned:backdrop-blur-xl dark:pinned:border-white/[0.06] dark:pinned:bg-neutral-950/85">
                        <div className="mx-auto grid max-w-[420px] grid-cols-2 gap-3 tight:grid-cols-1 roomy:max-w-none">
                            <Button
                                type="submit"
                                value="deny"
                                formNoValidate
                                disabled={busy !== null}
                                focusableWhenDisabled
                                className={secondaryButton}
                            >
                                {busy === 'deny' ? 'Denying…' : 'Deny'}
                            </Button>
                            <Button
                                type="submit"
                                value="approve"
                                disabled={busy !== null}
                                focusableWhenDisabled
                                data-busy={busy === 'approve' ? '' : undefined}
                                className={primaryButton}
                            >
                                {busy === 'approve' ? (
                                    <>
                                        <Spinner />
                                        Connecting…
                                    </>
                                ) : (
                                    'Connect'
                                )}
                            </Button>
                        </div>
                        <p className={`mx-auto mt-2.5 max-w-[420px] text-center text-[13px] leading-[18px] ${muted}`}>
                            You can revoke it anytime from Connections.
                        </p>
                    </div>
                </form>
            </main>
        </>
    );
}
