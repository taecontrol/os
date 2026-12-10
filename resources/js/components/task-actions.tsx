import { router } from '@inertiajs/react';
import { Button } from '@ui-sdk/react/button';
import { Textarea } from '@ui-sdk/react/textarea';
import { useEffect, useId, useRef, useState, type ReactNode } from 'react';
import { sessionRefused } from './csrf';
import { FieldError } from './note-form';
import { ConfirmAlert } from './overlays';
import { hairline, type ListedTask } from './tasks';
import { focusRing, pressable } from './ui';

type Field = 'body' | 'reason' | 'status' | 'task' | 'expected_version';

const firstOf: Field[] = ['task', 'expected_version', 'body', 'reason', 'status'];

export const solidAction = `inline-flex h-10 items-center justify-center gap-1.5 rounded-lg bg-neutral-900 px-3.5 text-[14px] font-semibold text-white select-none hover:bg-neutral-800 active:bg-neutral-700 disabled:opacity-60 dark:bg-neutral-100 dark:text-neutral-900 dark:hover:bg-white dark:active:bg-neutral-300 ${pressable} ${focusRing}`;
export const plainAction = `inline-flex h-10 items-center justify-center rounded-lg bg-white px-3.5 text-[14px] font-semibold text-neutral-900 ring-1 ring-black/[0.12] select-none hover:bg-neutral-50 active:bg-neutral-100 disabled:opacity-60 dark:bg-neutral-900 dark:text-neutral-100 dark:ring-white/[0.14] dark:hover:bg-neutral-800 ${pressable} ${focusRing}`;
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

function useTaskAction(task: { id: number }) {
    const [busy, setBusy] = useState(false);
    const [errors, setErrors] = useState<Partial<Record<Field, string>>>({});
    const [problem, setProblem] = useState<string | null>(null);

    function send(path: string, data: Record<string, string | number>, onDone: () => void) {
        if (busy) return;
        setBusy(true);
        setErrors({});
        setProblem(null);
        router.post(`/tasks/${task.id}/${path}`, data, {
            preserveScroll: true,
            preserveState: true,
            onSuccess: () => onDone(),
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
                setProblem('Couldn’t reach OS. Check your connection and try again.');
                return false;
            },
            onFinish: () => setBusy(false),
        });
    }

    const message = problem ?? firstOf.map((field) => errors[field]).find((text) => text !== undefined) ?? null;
    return { busy, send, message, errors };
}

function Draft({
    value,
    onChange,
    label,
    placeholder,
    maxLength,
    invalid,
    describedBy,
}: {
    value: string;
    onChange: (value: string) => void;
    label: string;
    placeholder: string;
    maxLength: number;
    invalid: boolean;
    describedBy?: string;
}) {
    return (
        <Textarea
            autoResize
            rows={3}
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
    asker,
    onAnswered,
}: {
    task: ListedTask;
    asker: string;
    onAnswered: (receipt: string) => void;
}) {
    const [body, setBody] = useState('');
    const [base, setBase] = useState(task.version);
    const { busy, send, message, errors } = useTaskAction(task);
    const errorId = useId();
    const conflict = errors.task !== undefined || errors.expected_version !== undefined;

    useEffect(() => {
        if (conflict) setBase(task.version);
    }, [conflict, task.version]);

    return (
        <form
            className="space-y-2.5"
            onSubmit={(event) => {
                event.preventDefault();
                send('answer', { expected_version: base, body }, () => {
                    setBody('');
                    onAnswered(`Answer sent. Back to In progress for ${asker}.`);
                });
            }}
        >
            <Draft
                value={body}
                onChange={setBody}
                label={`Your answer to ${asker}`}
                placeholder="Your answer"
                maxLength={4000}
                invalid={message !== null}
                describedBy={message ? errorId : undefined}
            />
            {message ? <FieldError id={errorId}>{message}</FieldError> : null}
            <div className="flex justify-end">
                <Button type="submit" disabled={busy || body.trim() === ''} className={solidAction}>
                    {busy ? 'Sending…' : 'Send answer'}
                </Button>
            </div>
        </form>
    );
}

export function MoveOrDrop({ task, onDone }: { task: ListedTask; onDone: (receipt: string) => void }) {
    const [reason, setReason] = useState('');
    const [confirming, setConfirming] = useState(false);
    const { busy, send, message } = useTaskAction(task);
    const errorId = useId();
    const dropButton = useRef<HTMLButtonElement | null>(null);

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
            <Draft
                value={reason}
                onChange={setReason}
                label="Why it moves into this cycle"
                placeholder="Why it moves into this cycle"
                maxLength={500}
                invalid={message !== null}
                describedBy={message ? errorId : undefined}
            />
            {message ? <FieldError id={errorId}>{message}</FieldError> : null}
            <div className="flex flex-wrap gap-2">
                <Button type="submit" disabled={busy || reason.trim() === ''} className={solidAction}>
                    Move to this cycle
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
            description={`“${task.title}” moves to History as dropped.`}
            confirmLabel="Drop"
            onConfirm={onConfirm}
            finalFocus={finalFocus}
        />
    );
}

export function CloseTask({ task, onDone }: { task: ListedTask; onDone: (receipt: string) => void }) {
    const [confirming, setConfirming] = useState(false);
    const { busy, send, message } = useTaskAction(task);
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

export function CommentForm({ task, onDone }: { task: ListedTask; onDone: (receipt: string) => void }) {
    const [body, setBody] = useState('');
    const { busy, send, message } = useTaskAction(task);
    const errorId = useId();

    return (
        <form
            className={`space-y-2.5 border-t p-4 ${hairline}`}
            onSubmit={(event) => {
                event.preventDefault();
                send('comments', { body }, () => {
                    setBody('');
                    onDone('Comment added.');
                });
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
