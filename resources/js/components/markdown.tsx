import { Fragment, type ReactNode } from 'react';

type Block =
    | { kind: 'heading'; level: 1 | 2 | 3; text: string }
    | { kind: 'code'; text: string }
    | { kind: 'quote'; lines: string[] }
    | { kind: 'unordered'; items: string[] }
    | { kind: 'ordered'; items: string[] }
    | { kind: 'paragraph'; lines: string[] };

function isSafeHref(raw: string): string | null {
    const trimmed = raw.trim();
    try {
        const parsed = new URL(trimmed);
        if (parsed.protocol === 'https:' || parsed.protocol === 'http:') return parsed.toString();
    } catch {
        return null;
    }
    return null;
}

function renderInline(text: string): ReactNode[] {
    const nodes: ReactNode[] = [];
    const tokenPattern = /!\[([^\]]*)\]\([^)]+\)|\[([^\]]+)\]\(([^)]+)\)|`([^`]+)`|\*\*([^*]+)\*\*|\*([^*]+)\*/g;
    let last = 0;
    let match: RegExpExecArray | null = tokenPattern.exec(text);
    let key = 0;

    while (match !== null) {
        if (match.index > last) {
            nodes.push(<Fragment key={key++}>{text.slice(last, match.index)}</Fragment>);
        }
        if (match[1] !== undefined) {
            if (match[1].length > 0) {
                nodes.push(<Fragment key={key++}>{match[1]}</Fragment>);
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
                        {match[2]}
                    </a>,
                );
            } else {
                nodes.push(<Fragment key={key++}>{match[2]}</Fragment>);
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
        } else if (match[5] !== undefined) {
            nodes.push(
                <strong key={key++} className="font-semibold text-neutral-900 dark:text-neutral-100">
                    {match[5]}
                </strong>,
            );
        } else if (match[6] !== undefined) {
            nodes.push(<em key={key++}>{match[6]}</em>);
        }
        last = match.index + match[0].length;
        match = tokenPattern.exec(text);
    }

    if (last < text.length) {
        nodes.push(<Fragment key={key++}>{text.slice(last)}</Fragment>);
    }

    return nodes;
}

function startsSpecialBlock(trimmed: string) {
    return (
        trimmed === '' ||
        trimmed.startsWith('```') ||
        /^#{1,3}\s+/.test(trimmed) ||
        /^[-*]\s+/.test(trimmed) ||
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

        const headingMatch = /^(#{1,3})\s+(.+)$/.exec(trimmed);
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

        if (/^[-*]\s+/.test(trimmed)) {
            const items: string[] = [];
            while (index < lines.length) {
                const candidate = (lines[index] ?? '').trim();
                const itemMatch = /^[-*]\s+(.+)$/.exec(candidate);
                if (!itemMatch) break;
                items.push(itemMatch[1] ?? '');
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

export function SafeMarkdown({ content }: { content: string }) {
    const blocks = parseBlocks(content);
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
                            className="overflow-x-auto rounded-lg bg-neutral-100 px-3 py-2.5 font-mono text-[13px] leading-[19px] text-neutral-900 dark:bg-neutral-800 dark:text-neutral-100"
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

                if (block.kind === 'unordered') {
                    return (
                        <ul key={index} className="list-disc space-y-1.5 pl-5">
                            {block.items.map((item, itemIndex) => (
                                <li key={itemIndex}>{renderInline(item)}</li>
                            ))}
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
}
