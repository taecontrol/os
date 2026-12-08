import { Fragment, memo, useMemo, type ReactNode } from 'react';

type ListItem = { text: string; task: 'open' | 'done' | null };

type Block =
    | { kind: 'heading'; level: 1 | 2 | 3; text: string }
    | { kind: 'code'; text: string }
    | { kind: 'quote'; lines: string[] }
    | { kind: 'unordered'; items: ListItem[] }
    | { kind: 'ordered'; items: string[] }
    | { kind: 'rule' }
    | { kind: 'paragraph'; lines: string[] };

const rulePattern = /^(?:-[ \t]*){3,}$|^(?:\*[ \t]*){3,}$|^(?:_[ \t]*){3,}$/;
const headingPattern = /^(#{1,6})\s+(.+?)(?:\s+#+)?$/;
const bulletPattern = /^[-*+]\s+(.*)$/;
const taskPattern = /^\[([ xX])\]\s+(.*)$/;

function isSafeHref(raw: string): string | null {
    const trimmed = raw.trim();
    try {
        const parsed = new URL(trimmed);
        if (parsed.protocol === 'https:' || parsed.protocol === 'http:' || parsed.protocol === 'mailto:') {
            return parsed.toString();
        }
    } catch {
        return null;
    }
    return null;
}

const namedEntities: Record<string, string> = { amp: '&', lt: '<', gt: '>', quot: '"', apos: "'", nbsp: '\u00a0' };

function literal(text: string) {
    return text
        .replace(/\\([!-/:-@[-`{-~])/g, '$1')
        .replace(/&(?:#(\d{1,7})|#[xX]([0-9a-fA-F]{1,6})|(amp|lt|gt|quot|apos|nbsp));/g, (match, dec, hex, name) => {
            const point = dec !== undefined ? Number(dec) : hex !== undefined ? parseInt(String(hex), 16) : null;
            if (point === null) return namedEntities[String(name)] ?? match;
            return point > 0 && point <= 0x10ffff ? String.fromCodePoint(point) : match;
        });
}

function renderInline(text: string): ReactNode[] {
    const nodes: ReactNode[] = [];
    const tokenPattern =
        /!\[([^\]]*)\]\((?:[^()\s]|\([^()\s]*\))+\)|\[([^\]]+)\]\(((?:[^()\s]|\([^()\s]*\))+)\)|`([^`]+)`|\*\*([^*]+)\*\*|__([^_]+)__|\*([^*\s][^*]*)\*|~~([^~]+)~~|(?<![\p{L}\p{N}])_([^_\s][^_]*)_(?![\p{L}\p{N}])|\\([!-/:-@[-`{-~])/gu;
    let last = 0;
    let match: RegExpExecArray | null = tokenPattern.exec(text);
    let key = 0;

    while (match !== null) {
        if (match.index > last) {
            nodes.push(<Fragment key={key++}>{literal(text.slice(last, match.index))}</Fragment>);
        }
        if (match[1] !== undefined) {
            if (match[1].length > 0) {
                nodes.push(<Fragment key={key++}>{literal(match[1])}</Fragment>);
            }
        } else if (match[2] !== undefined && match[3] !== undefined) {
            const safe = isSafeHref(match[3]);
            if (safe) {
                nodes.push(
                    <a
                        key={key++}
                        href={safe}
                        target="_blank"
                        rel="noopener noreferrer nofollow"
                        className="underline decoration-neutral-400 underline-offset-2 hover:decoration-neutral-900 dark:decoration-neutral-500 dark:hover:decoration-neutral-100"
                    >
                        {literal(match[2])}
                    </a>,
                );
            } else {
                nodes.push(<Fragment key={key++}>{literal(match[2])}</Fragment>);
            }
        } else if (match[4] !== undefined) {
            nodes.push(
                <code
                    key={key++}
                    className="rounded bg-neutral-100 px-1.5 py-0.5 font-mono text-[13.5px] text-neutral-900 dark:bg-neutral-800 dark:text-neutral-100"
                >
                    {match[4]}
                </code>,
            );
        } else if (match[5] !== undefined || match[6] !== undefined) {
            nodes.push(
                <strong key={key++} className="font-semibold text-neutral-900 dark:text-neutral-100">
                    {literal(match[5] ?? match[6] ?? '')}
                </strong>,
            );
        } else if (match[7] !== undefined || match[9] !== undefined) {
            nodes.push(<em key={key++}>{literal(match[7] ?? match[9] ?? '')}</em>);
        } else if (match[8] !== undefined) {
            nodes.push(
                <del key={key++} className="text-neutral-500 dark:text-neutral-400">
                    {literal(match[8])}
                </del>,
            );
        } else if (match[10] !== undefined) {
            nodes.push(<Fragment key={key++}>{match[10]}</Fragment>);
        }
        last = match.index + match[0].length;
        match = tokenPattern.exec(text);
    }

    if (last < text.length) {
        nodes.push(<Fragment key={key++}>{literal(text.slice(last))}</Fragment>);
    }

    return nodes;
}

function startsSpecialBlock(trimmed: string) {
    return (
        trimmed === '' ||
        trimmed.startsWith('```') ||
        rulePattern.test(trimmed) ||
        headingPattern.test(trimmed) ||
        bulletPattern.test(trimmed) ||
        /^\d+\.\s+/.test(trimmed) ||
        /^>\s?/.test(trimmed)
    );
}

function parseBlocks(source: string): Block[] {
    const lines = source.replace(/\r\n/g, '\n').replace(/\r/g, '\n').split('\n');
    const blocks: Block[] = [];
    let index = 0;

    while (index < lines.length) {
        const line = lines[index] ?? '';
        const trimmed = line.trim();
        if (trimmed === '') {
            index += 1;
            continue;
        }

        if (trimmed.startsWith('```')) {
            const codeLines: string[] = [];
            index += 1;
            while (index < lines.length && !(lines[index] ?? '').trim().startsWith('```')) {
                codeLines.push(lines[index] ?? '');
                index += 1;
            }
            if (index < lines.length) index += 1;
            blocks.push({ kind: 'code', text: codeLines.join('\n') });
            continue;
        }

        if (rulePattern.test(trimmed)) {
            blocks.push({ kind: 'rule' });
            index += 1;
            continue;
        }

        const headingMatch = headingPattern.exec(trimmed);
        if (headingMatch) {
            const hashes = headingMatch[1]?.length ?? 2;
            const level: 1 | 2 | 3 = hashes === 1 ? 1 : hashes === 2 ? 2 : 3;
            blocks.push({ kind: 'heading', level, text: (headingMatch[2] ?? '').trim() });
            index += 1;
            continue;
        }

        if (/^>\s?/.test(trimmed)) {
            const quoteLines: string[] = [];
            while (index < lines.length) {
                const candidate = (lines[index] ?? '').trim();
                const quoteMatch = /^>\s?(.*)$/.exec(candidate);
                if (!quoteMatch) break;
                quoteLines.push(quoteMatch[1] ?? '');
                index += 1;
            }
            if (quoteLines.length > 0) blocks.push({ kind: 'quote', lines: quoteLines });
            continue;
        }

        if (bulletPattern.test(trimmed)) {
            const items: ListItem[] = [];
            while (index < lines.length) {
                const candidate = (lines[index] ?? '').trim();
                const itemMatch = bulletPattern.exec(candidate);
                if (!itemMatch || rulePattern.test(candidate)) break;
                const text = itemMatch[1] ?? '';
                const taskMatch = taskPattern.exec(text);
                items.push(
                    taskMatch
                        ? { text: taskMatch[2] ?? '', task: taskMatch[1] === ' ' ? 'open' : 'done' }
                        : { text, task: null },
                );
                index += 1;
            }
            if (items.length > 0) blocks.push({ kind: 'unordered', items });
            continue;
        }

        if (/^\d+\.\s+/.test(trimmed)) {
            const items: string[] = [];
            while (index < lines.length) {
                const candidate = (lines[index] ?? '').trim();
                const itemMatch = /^\d+\.\s+(.+)$/.exec(candidate);
                if (!itemMatch) break;
                items.push(itemMatch[1] ?? '');
                index += 1;
            }
            if (items.length > 0) blocks.push({ kind: 'ordered', items });
            continue;
        }

        const paragraphLines: string[] = [];
        while (index < lines.length) {
            const candidate = (lines[index] ?? '').trim();
            if (startsSpecialBlock(candidate)) break;
            paragraphLines.push(candidate);
            index += 1;
        }
        if (paragraphLines.length > 0) blocks.push({ kind: 'paragraph', lines: paragraphLines });
    }

    return blocks;
}

function TaskBox({ done }: { done: boolean }) {
    return (
        <span
            role="img"
            aria-label={done ? 'Done' : 'Not done'}
            className={`mt-[3px] grid size-[18px] shrink-0 place-items-center rounded-[5px] ${
                done
                    ? 'bg-neutral-900 text-white dark:bg-neutral-100 dark:text-neutral-900'
                    : 'ring-[1.5px] ring-neutral-400 ring-inset dark:ring-neutral-500'
            }`}
        >
            {done ? (
                <svg
                    aria-hidden="true"
                    viewBox="0 0 16 16"
                    className="size-3"
                    fill="none"
                    stroke="currentColor"
                    strokeWidth={2.4}
                    strokeLinecap="round"
                    strokeLinejoin="round"
                >
                    <path d="m3.5 8.5 3 3 6-7" />
                </svg>
            ) : null}
        </span>
    );
}

export const SafeMarkdown = memo(function SafeMarkdown({ content }: { content: string }) {
    const blocks = useMemo(() => parseBlocks(content), [content]);
    return (
        <div className="space-y-3 text-[16px] leading-[24px] text-neutral-800 [overflow-wrap:anywhere] dark:text-neutral-200">
            {blocks.map((block, index) => {
                if (block.kind === 'heading') {
                    if (block.level === 1) {
                        return (
                            <h3
                                key={index}
                                className="text-[18px] leading-[24px] font-semibold text-neutral-900 not-first:pt-1 dark:text-neutral-100"
                            >
                                {renderInline(block.text)}
                            </h3>
                        );
                    }
                    if (block.level === 2) {
                        return (
                            <h3
                                key={index}
                                className="text-[16px] leading-[22px] font-semibold text-neutral-900 not-first:pt-1 dark:text-neutral-100"
                            >
                                {renderInline(block.text)}
                            </h3>
                        );
                    }
                    return (
                        <h4
                            key={index}
                            className="text-[15px] leading-[21px] font-semibold text-neutral-900 not-first:pt-1 dark:text-neutral-100"
                        >
                            {renderInline(block.text)}
                        </h4>
                    );
                }

                if (block.kind === 'code') {
                    return (
                        <pre
                            key={index}
                            className="rounded-lg bg-neutral-100 px-3 py-2.5 font-mono text-[13px] leading-[19px] break-words whitespace-pre-wrap text-neutral-900 [overflow-wrap:anywhere] dark:bg-neutral-800 dark:text-neutral-100"
                        >
                            <code>{block.text}</code>
                        </pre>
                    );
                }

                if (block.kind === 'quote') {
                    return (
                        <blockquote
                            key={index}
                            className="border-l-2 border-neutral-300 pl-3 text-neutral-700 dark:border-neutral-700 dark:text-neutral-300"
                        >
                            {block.lines.map((line, lineIndex) => (
                                <Fragment key={lineIndex}>
                                    {lineIndex > 0 ? <br /> : null}
                                    {renderInline(line)}
                                </Fragment>
                            ))}
                        </blockquote>
                    );
                }

                if (block.kind === 'rule') {
                    return <hr key={index} className="my-1 border-neutral-200 dark:border-neutral-800" />;
                }

                if (block.kind === 'unordered') {
                    return (
                        <ul key={index} className="list-disc space-y-1.5 pl-5">
                            {block.items.map((item, itemIndex) =>
                                item.task === null ? (
                                    <li key={itemIndex}>{renderInline(item.text)}</li>
                                ) : (
                                    <li key={itemIndex} className="-ml-5 flex list-none items-start gap-2">
                                        <TaskBox done={item.task === 'done'} />
                                        <span
                                            className={
                                                item.task === 'done'
                                                    ? 'text-neutral-500 line-through dark:text-neutral-400'
                                                    : undefined
                                            }
                                        >
                                            {renderInline(item.text)}
                                        </span>
                                    </li>
                                ),
                            )}
                        </ul>
                    );
                }

                if (block.kind === 'ordered') {
                    return (
                        <ol key={index} className="list-decimal space-y-1.5 pl-5">
                            {block.items.map((item, itemIndex) => (
                                <li key={itemIndex}>{renderInline(item)}</li>
                            ))}
                        </ol>
                    );
                }

                return (
                    <p key={index}>
                        {block.lines.map((line, lineIndex) => (
                            <Fragment key={lineIndex}>
                                {lineIndex > 0 ? <br /> : null}
                                {renderInline(line)}
                            </Fragment>
                        ))}
                    </p>
                );
            })}
        </div>
    );
});
