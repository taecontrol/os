import { router } from '@inertiajs/react';
import { Button } from '@ui-sdk/react/button';
import { Textarea } from '@ui-sdk/react/textarea';
import { useId, useRef, useState, type ReactNode } from 'react';
import { sessionRefused } from './csrf';
import { FieldError } from './note-form';
import { ConfirmAlert } from './overlays';
import { hairline, ownerName, statusName, type Asked, type ListedTask } from './tasks';
import { focusRing, pressable, ScreenLink } from './ui';

type Field = 'body' | 'reason' | 'status' | 'task' | 'question' | 'expected_version' | 'subtasks';

const firstOf: Field[] = ['task', 'question', 'expected_version', 'body', 'reason', 'status'];

export const solidAction = `inline-flex h-10 items-center justify-center gap-1.5 rounded-lg bg-neutral-900 px-3.5 text-[14px] font-semibold text-white select-none hover:bg-neutral-800 active:bg-neutral-700 disabled:opacity-60 dark:bg-neutral-100 dark:text-neutral-900 dark:hover:bg-white dark:active:bg-neutral-300 ${pressable} ${focusRing}`;
export const plainAction = `inline-flex h-10 items-center justify-center rounded-lg bg-white px-3.5 text-[14px] font-semibold text-neutral-900 ring-1 ring-black/[0.12] select-none hover:bg-neutral-50 active:bg-neutral-100 disabled:opacity-60 dark:bg-neutral-900 dark:text-neutral-100 dark:ring-white/[0.14] dark:hover:bg-neutral-800 ${pressable} ${focusRing}`;
const warmPanel = 'bg-[#f6ebdc] text-[#86521d] dark:bg-[#3a2e20] dark:text-[#eac18d]';
const fieldClass = `block min-h-[88px] w-full resize-none rounded-[9px] bg-white px-3 py-2.5 text-[16px] leading-[1.45] ring-1 ring-black/[0.12] outline-none placeholder:text-neutral-500 focus-visible:ring-2 focus-visible:ring-neutral-900 aria-invalid:ring-danger dark:bg-neutral-900 dark:ring-white/[0.14] dark:focus-visible:ring-neutral-100`;

export function Receipt({ children }: { children: ReactNode }) {
    return (
        <p
            role="status"
            className="rounded-[10px] bg-neutral-100 px-3.5 py-3 text-[14px] leading-[19px] text-neutral-700 dark:bg-neutral-800 dark:text-neutral-300"
        >
            {children}
        </p>
    );
}

type Recover = (fail: (text: string) => void, settle: () => void) => void;

const unreachable = 'Couldn’t reach OS. Check your connection and try again.';

const reread: Recover = (fail, settle) =>
    router.reload({
        onSuccess: () => fail('OS didn’t confirm that. This page now shows the task as OS has it.'),
        onHttpException: () => {
            fail(unreachable);
            return false;
        },
        onNetworkError: () => {
            fail(unreachable);
            return false;
        },
        onFinish: settle,
    });

function useTaskAction(task: { id: number }) {
    const [busy, setBusy] = useState(false);
    const [errors, setErrors] = useState<Partial<Record<Field, string>>>({});
    const [problem, setProblem] = useState<string | null>(null);

    function send(path: string, data: Record<string, string | number>, onDone: () => void, recover: Recover = reread) {
        if (busy) return;
        let recovering = false;
        setBusy(true);
        setErrors({});
        setProblem(null);
        router.post(`/tasks/${task.id}/${path}`, data, {
            preserveScroll: true,
            preserveState: true,
            onSuccess: () => {
                router.flushAll();
                onDone();
            },
            onError: (next: Record<string, string>) => setErrors(next),
            onHttpException: (response: { status: number; headers: Record<string, string> }) => {
                if (sessionRefused(response)) return true;
                setProblem(
                    response.status === 404
                        ? 'This task is gone. It may have been deleted with its Space.'
                        : response.status === 409
                          ? 'Tasks was paused on this OS, so nothing changed.'
                          : 'Couldn’t save that. Try again.',
                );
                return false;
            },
            onNetworkError: () => {
                recovering = true;
                router.flushAll();
                recover(setProblem, () => setBusy(false));
                return false;
            },
            onFinish: () => {
                if (!recovering) setBusy(false);
            },
        });
    }

    function clear() {
        setErrors({});
        setProblem(null);
    }

    const message = problem ?? firstOf.map((field) => errors[field]).find((text) => text !== undefined) ?? null;
    return { busy, send, message, clear, blocked: errors.subtasks !== undefined };
}

function Draft({
    value,
    onChange,
    label,
    placeholder,
    maxLength,
    invalid,
    describedBy,
    busy,
}: {
    value: string;
    onChange: (value: string) => void;
    label: string;
    placeholder: string;
    maxLength: number;
    invalid: boolean;
    describedBy?: string;
    busy: boolean;
}) {
    return (
        <Textarea
            autoResize
            rows={3}
            readOnly={busy}
            value={value}
            onValueChange={onChange}
            maxLength={maxLength}
            aria-label={label}
            placeholder={placeholder}
            aria-invalid={invalid ? true : undefined}
            aria-describedby={describedBy}
            className={fieldClass}
        />
    );
}

export function AnswerForm({
    task,
    question,
    asker,
    onAnswered,
}: {
    task: ListedTask;
    question: Asked;
    asker: string;
    onAnswered: (receipt: string) => void;
}) {
    const [body, setBody] = useState('');
    const [answering, setAnswering] = useState(question.id);
    const { busy, send, message, clear } = useTaskAction(task);
    const errorId = useId();
    const changed = answering !== question.id && body.trim() !== '';
    const shown = changed ? null : message;

    return (
        <form
            className="space-y-2.5"
            onSubmit={(event) => {
                event.preventDefault();
                if (changed) return;
                send('answer', { question: answering, body }, () => {
                    setBody('');
                    onAnswered('Answer sent. The task is back in progress.');
                });
            }}
        >
            <Draft
                value={body}
                onChange={(next) => {
                    if (body.trim() === '') setAnswering(question.id);
                    setBody(next);
                }}
                label={`Your answer to ${asker}`}
                placeholder="Your answer"
                maxLength={4000}
                invalid={shown !== null}
                describedBy={shown ? errorId : undefined}
                busy={busy}
            />
            {shown ? <FieldError id={errorId}>{shown}</FieldError> : null}
            {changed ? (
                <div role="alert" className="space-y-2.5">
                    <p className="text-[14px] leading-[19px] text-neutral-700 dark:text-neutral-300">
                        {asker} changed the question while you were writing. Your answer is still here. Read the new
                        question before you send it.
                    </p>
                    <div className="flex justify-end">
                        <Button
                            type="button"
                            onClick={() => {
                                clear();
                                setAnswering(question.id);
                            }}
                            className={plainAction}
                        >
                            Answer the new question
                        </Button>
                    </div>
                </div>
            ) : (
                <div className="flex justify-end">
                    <Button type="submit" disabled={busy || body.trim() === ''} className={solidAction}>
                        {busy ? 'Sending…' : 'Send answer'}
                    </Button>
                </div>
            )}
        </form>
    );
}

export function MoveOrDrop({
    task,
    movable = true,
    onDone,
}: {
    task: ListedTask;
    movable?: boolean;
    onDone: (receipt: string) => void;
}) {
    const [reason, setReason] = useState('');
    const [confirming, setConfirming] = useState(false);
    const { busy, send, message, blocked } = useTaskAction(task);
    const errorId = useId();
    const dropButton = useRef<HTMLButtonElement | null>(null);
    const stillOpen = task.progress ? task.progress.total - task.progress.done : 0;

    return (
        <form
            className="space-y-2.5"
            onSubmit={(event) => {
                event.preventDefault();
                send('move', { expected_version: task.version, reason }, () => {
                    setReason('');
                    onDone(`Moved “${task.title}” into this cycle.`);
                });
            }}
        >
            {movable ? (
                <Draft
                    value={reason}
                    onChange={setReason}
                    label="Why it moves into this cycle"
                    placeholder="Why it moves into this cycle"
                    maxLength={500}
                    invalid={message !== null}
                    describedBy={message ? errorId : undefined}
                    busy={busy}
                />
            ) : null}
            {message ? <FieldError id={errorId}>{message}</FieldError> : null}
            {blocked && stillOpen > 0 ? (
                <p role="alert" className={`rounded-[10px] px-3.5 py-3 text-[14px] leading-[1.45] ${warmPanel}`}>
                    Not yet. {stillOpen} subtask{stillOpen === 1 ? '' : 's'} still open. Open the task to see them.
                </p>
            ) : null}
            <div className="flex flex-wrap gap-2">
                {movable ? (
                    <Button type="submit" disabled={busy || reason.trim() === ''} className={solidAction}>
                        Move to this cycle
                    </Button>
                ) : null}
                <Button
                    ref={dropButton}
                    type="button"
                    disabled={busy}
                    onClick={() => setConfirming(true)}
                    className={plainAction}
                >
                    Drop
                </Button>
            </div>
            <DropConfirm
                task={task}
                open={confirming}
                onOpenChange={setConfirming}
                finalFocus={() => dropButton.current}
                onConfirm={() =>
                    send('status', { expected_version: task.version, status: 'dropped' }, () =>
                        onDone(`Dropped “${task.title}”.`),
                    )
                }
            />
        </form>
    );
}

function DropConfirm({
    task,
    open,
    onOpenChange,
    onConfirm,
    finalFocus,
}: {
    task: ListedTask;
    open: boolean;
    onOpenChange: (open: boolean) => void;
    onConfirm: () => void;
    finalFocus: () => HTMLElement | null;
}) {
    return (
        <ConfirmAlert
            open={open}
            onOpenChange={onOpenChange}
            title="Drop this task?"
            description={
                task.parent
                    ? `“${task.title}” is dropped and stays listed under “${task.parent.title}”.`
                    : `“${task.title}” moves to History as dropped.`
            }
            confirmLabel="Drop"
            onConfirm={onConfirm}
            finalFocus={finalFocus}
        />
    );
}

export function CloseTask({
    task,
    open,
    onDone,
}: {
    task: ListedTask;
    open: ListedTask[];
    onDone: (receipt: string) => void;
}) {
    const [confirming, setConfirming] = useState(false);
    const { busy, send, message, blocked } = useTaskAction(task);
    const dropButton = useRef<HTMLButtonElement | null>(null);

    return (
        <div>
            <div className="flex flex-wrap gap-2">
                <Button
                    type="button"
                    disabled={busy}
                    onClick={() =>
                        send('status', { expected_version: task.version, status: 'done' }, () => onDone('Marked done.'))
                    }
                    className={solidAction}
                >
                    Mark done
                </Button>
                <Button
                    ref={dropButton}
                    type="button"
                    disabled={busy}
                    onClick={() => setConfirming(true)}
                    className={plainAction}
                >
                    Drop
                </Button>
            </div>
            {message ? <FieldError>{message}</FieldError> : null}
            {blocked && open.length > 0 ? (
                <div
                    role="alert"
                    className={`mt-2.5 rounded-[10px] px-3.5 py-3 text-[14px] leading-[1.45] ${warmPanel}`}
                >
                    <p className="font-[650]">
                        Not yet. {open.length} subtask{open.length === 1 ? '' : 's'} still open:
                    </p>
                    <ul className="mt-1 list-disc pl-5">
                        {open.map((subtask) => (
                            <li key={subtask.id}>
                                <ScreenLink
                                    href={`/tasks/${subtask.id}`}
                                    screen="Tasks/Show"
                                    change="enter"
                                    className={`underline underline-offset-2 ${focusRing}`}
                                >
                                    {subtask.title}
                                </ScreenLink>{' '}
                                · {ownerName(subtask.owner)} · {statusName[subtask.status]}
                            </li>
                        ))}
                    </ul>
                </div>
            ) : null}
            <DropConfirm
                task={task}
                open={confirming}
                onOpenChange={setConfirming}
                finalFocus={() => dropButton.current}
                onConfirm={() =>
                    send('status', { expected_version: task.version, status: 'dropped' }, () => onDone('Dropped.'))
                }
            />
        </div>
    );
}

interface Said {
    kind: string;
    by: { kind: string };
    body: string | null;
}

function saved(body: string) {
    return body.replace(/\r\n?/g, '\n').normalize('NFC').trim();
}

function yours(timeline: Said[], body: string) {
    return timeline.filter((entry) => entry.kind === 'comment' && entry.by.kind === 'you' && entry.body === body)
        .length;
}

export function CommentForm({
    task,
    onDone,
}: {
    task: ListedTask & { timeline: Said[] };
    onDone: (receipt: string) => void;
}) {
    const [body, setBody] = useState('');
    const { busy, send, message } = useTaskAction(task);
    const errorId = useId();

    function added() {
        setBody('');
        onDone('Comment added.');
    }

    return (
        <form
            className={`space-y-2.5 border-t p-4 ${hairline}`}
            onSubmit={(event) => {
                event.preventDefault();
                const sent = saved(body);
                const before = yours(task.timeline, sent);
                send('comments', { body }, added, (fail, settle) =>
                    router.reload({
                        only: ['task'],
                        onSuccess: (page) => {
                            const after = (page.props.task as { timeline: Said[] }).timeline;
                            if (yours(after, sent) > before) added();
                            else fail('Couldn’t reach OS, so your comment wasn’t added. Try again.');
                        },
                        onHttpException: () => {
                            fail('Couldn’t reach OS. Reload this task to see if your comment was added.');
                            return false;
                        },
                        onNetworkError: () => {
                            fail('Couldn’t reach OS. Reload this task to see if your comment was added.');
                            return false;
                        },
                        onFinish: settle,
                    }),
                );
            }}
        >
            <Draft
                value={body}
                onChange={setBody}
                label="Add a comment"
                placeholder="Add a comment"
                maxLength={4000}
                invalid={message !== null}
                describedBy={message ? errorId : undefined}
                busy={busy}
            />
            {message ? <FieldError id={errorId}>{message}</FieldError> : null}
            <div className="flex justify-end">
                <Button type="submit" disabled={busy || body.trim() === ''} className={plainAction}>
                    {busy ? 'Adding…' : 'Comment'}
                </Button>
            </div>
        </form>
    );
}
