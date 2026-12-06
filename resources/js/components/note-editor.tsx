import { Node, type Editor, type JSONContent, type MarkdownToken } from '@tiptap/core';
import { TaskItem, TaskList } from '@tiptap/extension-list';
import { Placeholder } from '@tiptap/extensions';
import { Markdown } from '@tiptap/markdown';
import { EditorContent, useEditor, useEditorState } from '@tiptap/react';
import StarterKit from '@tiptap/starter-kit';
import { Button } from '@ui-sdk/react/button';
import { Input } from '@ui-sdk/react/input';
import { Menu, MenuContent, MenuItem, MenuTrigger } from '@ui-sdk/react/menu';
import { Popover, PopoverContent, PopoverTrigger } from '@ui-sdk/react/popover';
import { Toggle } from '@ui-sdk/react/toggle';
import { Toolbar, ToolbarButton, ToolbarSeparator } from '@ui-sdk/react/toolbar';
import { Marked, type marked } from 'marked';
import { useImperativeHandle, useState, type ReactNode, type Ref } from 'react';
import type { NoteBodyHandle } from './note-form';
import { focusRing, muted } from './ui';

const notesMarked = new Marked().use({
    tokenizer: {
        html: () => undefined,
        tag: () => undefined,
        url: () => undefined,
        autolink: () => undefined,
    },
});

const safeLink = /^(?:https?:\/\/|mailto:)\S+$/i;

export function isSafeLink(url: string) {
    return safeLink.test(url.trim());
}

function linkFrom(raw: string) {
    const trimmed = raw.trim();
    if (trimmed === '') return null;
    if (isSafeLink(trimmed)) return trimmed;
    if (/^[^\s@/:]+@[^\s@/]+\.[^\s@/]+$/.test(trimmed)) return `mailto:${trimmed}`;
    if (!/^[a-z][a-z0-9+.-]*:/i.test(trimmed) && /^[^\s/]+\.[^\s]+$/.test(trimmed)) return `https://${trimmed}`;
    return null;
}

const KeptBlock = Node.create({
    name: 'keptBlock',
    group: 'block',
    atom: true,
    selectable: true,
    addAttributes() {
        return { raw: { default: '' } };
    },
    renderHTML({ node }) {
        return ['pre', { 'data-kept': '', contenteditable: 'false' }, String(node.attrs.raw)];
    },
    markdownTokenName: 'table',
    parseMarkdown: (token) => ({ type: 'keptBlock', attrs: { raw: String(token.raw ?? '').replace(/\n+$/, '') } }),
    renderMarkdown: (node) => String(node.attrs?.raw ?? ''),
});

function imageMarkdown(token: MarkdownToken) {
    const raw = String(token.raw ?? '');
    if (/^!\[[^\]]*\]\(/.test(raw)) return raw;
    const href = typeof token.href === 'string' ? token.href : '';
    if (href === '') return raw;
    const alt = String(token.text ?? '').replace(/\]/g, '\\]');
    const destination = /[\s()]/.test(href) ? `<${href}>` : href;
    const title =
        typeof token.title === 'string' && token.title !== ''
            ? ` "${token.title.replace(/\\/g, '\\\\').replace(/"/g, '\\"')}"`
            : '';
    return `![${alt}](${destination}${title})`;
}

const KeptInline = Node.create({
    name: 'keptInline',
    group: 'inline',
    inline: true,
    atom: true,
    selectable: true,
    addAttributes() {
        return { raw: { default: '' } };
    },
    renderHTML({ node }) {
        return ['span', { 'data-kept': '', contenteditable: 'false' }, String(node.attrs.raw)];
    },
    markdownTokenName: 'image',
    parseMarkdown: (token) => ({ type: 'keptInline', attrs: { raw: imageMarkdown(token) } }),
    renderMarkdown: (node) => String(node.attrs?.raw ?? ''),
});

const NoteKit = StarterKit.extend({
    addExtensions() {
        const parent = this.parent?.() ?? [];
        return parent.map((extension) => {
            if (extension.name === 'paragraph') {
                return extension.extend({
                    parseMarkdown(token, helpers) {
                        const tokens = token.tokens ?? [];
                        const content = helpers.parseInline(tokens);
                        const first = tokens[0];
                        const firstContent = content[0];
                        const emptyMarker =
                            tokens.length === 1 &&
                            first?.type === 'text' &&
                            (first.raw === '&nbsp;' ||
                                first.text === '&nbsp;' ||
                                first.raw === '\u00A0' ||
                                first.text === '\u00A0') &&
                            content.length === 1 &&
                            firstContent?.type === 'text' &&
                            (firstContent.text === '&nbsp;' || firstContent.text === '\u00A0');
                        if (emptyMarker) return helpers.createNode('paragraph', undefined, []);
                        return helpers.createNode('paragraph', undefined, content);
                    },
                });
            }
            if (extension.name === 'codeBlock') {
                return extension.extend({
                    renderMarkdown(node) {
                        const language = typeof node.attrs?.language === 'string' ? node.attrs.language : '';
                        const text = (node.content ?? [])
                            .map((child) => (typeof child.text === 'string' ? child.text : ''))
                            .join('');
                        const longest = (text.match(/`+/g) ?? []).reduce((max, run) => Math.max(max, run.length), 0);
                        const fence = '`'.repeat(Math.max(3, longest + 1));
                        return text === '' ? `${fence}${language}\n${fence}` : `${fence}${language}\n${text}\n${fence}`;
                    },
                });
            }
            return extension;
        });
    },
});

function extensions(placeholder: string) {
    return [
        NoteKit.configure({
            heading: { levels: [1, 2, 3, 4, 5, 6] },
            underline: false,
            link: {
                openOnClick: false,
                autolink: false,
                linkOnPaste: true,
                isAllowedUri: (url) => isSafeLink(url),
                HTMLAttributes: { rel: 'noopener noreferrer nofollow', target: null },
            },
        }),
        TaskList,
        TaskItem.configure({ nested: true }),
        KeptBlock,
        KeptInline,
        Placeholder.configure({ placeholder }),
        Markdown.configure({ marked: notesMarked as unknown as typeof marked }),
    ];
}

interface Serializer {
    serialize: (json: JSONContent) => string;
    parse: (markdown: string) => JSONContent;
    encodeTextForMarkdown: (text: string, ...context: unknown[]) => string;
}

export function markdownOf(editor: Editor) {
    const serializer = editor.markdown as unknown as Serializer | undefined;
    if (serializer === undefined) return editor.getText();
    const json = editor.getJSON();
    const escaping = serializer.encodeTextForMarkdown;
    serializer.encodeTextForMarkdown = (text) => text;
    let plain: string;
    try {
        plain = serializer.serialize(json);
    } finally {
        serializer.encodeTextForMarkdown = escaping;
    }
    try {
        if (editor.schema.nodeFromJSON(serializer.parse(plain)).eq(editor.state.doc)) {
            return plain.replace(/\n+$/, '');
        }
    } catch {
        return serializer.serialize(json).replace(/\n+$/, '');
    }
    return serializer.serialize(json).replace(/\n+$/, '');
}

type BlockStyle = 'paragraph' | 'h1' | 'h2' | 'h3' | 'code';

const blockLabels: Record<BlockStyle, string> = {
    paragraph: 'Text',
    h1: 'Heading 1',
    h2: 'Heading 2',
    h3: 'Heading 3',
    code: 'Code block',
};

function blockStyleOf(editor: Editor): BlockStyle {
    if (editor.isActive('codeBlock')) return 'code';
    if (editor.isActive('heading', { level: 1 })) return 'h1';
    if (editor.isActive('heading', { level: 2 })) return 'h2';
    if (editor.isActive('heading', { level: 3 })) return 'h3';
    return 'paragraph';
}

export default function NoteBodyEditor({
    initial,
    label,
    placeholder,
    describedBy,
    invalid,
    onChange,
    ref,
}: {
    initial: string;
    label: string;
    placeholder: string;
    describedBy?: string;
    invalid?: boolean;
    onChange: () => void;
    ref?: Ref<NoteBodyHandle>;
}) {
    const editor = useEditor({
        extensions: extensions(placeholder),
        content: initial,
        contentType: 'markdown',
        immediatelyRender: true,
        shouldRerenderOnTransaction: false,
        editorProps: {
            attributes: {
                'aria-label': label,
                'aria-multiline': 'true',
                role: 'textbox',
                ...(describedBy ? { 'aria-describedby': describedBy } : {}),
                ...(invalid ? { 'aria-invalid': 'true' } : {}),
                'data-note-prose': '',
                class: 'min-h-[30vh] text-[16px] leading-[24px] text-neutral-800 outline-none [overflow-wrap:anywhere] dark:text-neutral-200',
            },
        },
        onUpdate: () => onChange(),
    });

    useImperativeHandle(
        ref,
        () => ({
            markdown: () => markdownOf(editor),
            focus: () => editor.commands.focus('end'),
        }),
        [editor],
    );

    return (
        <div data-editor="" className="mt-3">
            <FormattingBar editor={editor} />
            <EditorContent editor={editor} className="mt-3" />
        </div>
    );
}

function FormattingBar({ editor }: { editor: Editor }) {
    const state = useEditorState({
        editor,
        selector: ({ editor: current }) => ({
            style: blockStyleOf(current),
            bold: current.isActive('bold'),
            italic: current.isActive('italic'),
            bullet: current.isActive('bulletList'),
            ordered: current.isActive('orderedList'),
            task: current.isActive('taskList'),
            code: current.isActive('code'),
            quote: current.isActive('blockquote'),
            link: current.isActive('link'),
        }),
    });
    const chain = () => editor.chain().focus();

    function setStyle(style: string) {
        if (style === 'h1' || style === 'h2' || style === 'h3') {
            chain()
                .setHeading({ level: Number(style.slice(1)) as 1 | 2 | 3 })
                .run();
        } else if (style === 'code') {
            chain().setCodeBlock().run();
        } else {
            chain().setParagraph().run();
        }
    }

    return (
        <div className="sticky top-[calc(var(--safe-top)+44px)] z-10 bg-neutral-50 py-1 dark:bg-neutral-950">
            <Toolbar
                aria-label="Formatting"
                className="flex items-center gap-0.5 overflow-x-auto rounded-[10px] bg-white p-1 ring-1 ring-black/[0.07] [scrollbar-width:none] dark:bg-neutral-900 dark:ring-white/[0.08]"
            >
                <Menu onAction={setStyle}>
                    <ToolbarButton
                        render={<MenuTrigger />}
                        aria-label={`Text style: ${blockLabels[state.style]}`}
                        className={`${toolButton} gap-0.5 px-2 text-[14px] font-semibold`}
                    >
                        <span aria-hidden="true">{state.style === 'paragraph' ? 'Aa' : styleShort(state.style)}</span>
                        <SmallChevron />
                    </ToolbarButton>
                    <MenuContent
                        align="start"
                        sideOffset={6}
                        collisionPadding={16}
                        finalFocus={() => editor.view.dom}
                        className="z-50 min-w-[180px] rounded-[12px] bg-white p-1.5 shadow-[0_8px_30px_rgb(0_0_0/0.14)] ring-1 ring-black/[0.07] outline-none dark:bg-neutral-900 dark:ring-white/[0.1]"
                    >
                        {(Object.keys(blockLabels) as BlockStyle[]).map((style) => (
                            <MenuItem key={style} value={style} className={menuItem}>
                                <span className="flex-1">{blockLabels[style]}</span>
                                {state.style === style ? <CheckMark /> : null}
                            </MenuItem>
                        ))}
                    </MenuContent>
                </Menu>
                <ToolbarSeparator className="mx-0.5 h-5 w-px shrink-0 bg-neutral-200 dark:bg-neutral-700" />
                <Tool editor={editor} label="Bold" pressed={state.bold} onPress={() => chain().toggleBold().run()}>
                    <span className="text-[15px] font-bold">B</span>
                </Tool>
                <Tool
                    editor={editor}
                    label="Italic"
                    pressed={state.italic}
                    onPress={() => chain().toggleItalic().run()}
                >
                    <span className="font-serif text-[16px] italic">I</span>
                </Tool>
                <ToolbarSeparator className="mx-0.5 h-5 w-px shrink-0 bg-neutral-200 dark:bg-neutral-700" />
                <Tool
                    editor={editor}
                    label="Bulleted list"
                    pressed={state.bullet}
                    onPress={() => chain().toggleBulletList().run()}
                >
                    <BulletIcon />
                </Tool>
                <Tool
                    editor={editor}
                    label="Numbered list"
                    pressed={state.ordered}
                    onPress={() => chain().toggleOrderedList().run()}
                >
                    <NumberedIcon />
                </Tool>
                <Tool
                    editor={editor}
                    label="Checklist"
                    pressed={state.task}
                    onPress={() => chain().toggleTaskList().run()}
                >
                    <TaskIcon />
                </Tool>
                <ToolbarSeparator className="mx-0.5 h-5 w-px shrink-0 bg-neutral-200 dark:bg-neutral-700" />
                <Tool editor={editor} label="Code" pressed={state.code} onPress={() => chain().toggleCode().run()}>
                    <CodeIcon />
                </Tool>
                <Tool
                    editor={editor}
                    label="Quote"
                    pressed={state.quote}
                    onPress={() => chain().toggleBlockquote().run()}
                >
                    <QuoteIcon />
                </Tool>
                <LinkTool editor={editor} active={state.link} />
            </Toolbar>
        </div>
    );
}

function styleShort(style: BlockStyle) {
    if (style === 'code') return '{ }';
    return `H${style.slice(1)}`;
}

function keepEditorFocus(event: { preventDefault: () => void }) {
    event.preventDefault();
}

function Tool({
    editor,
    label,
    pressed,
    onPress,
    children,
}: {
    editor: Editor;
    label: string;
    pressed: boolean;
    onPress: () => void;
    children: ReactNode;
}) {
    return (
        <Toggle
            aria-label={label}
            pressed={pressed}
            onPressedChange={() => {
                onPress();
                editor.view.focus();
            }}
            onMouseDown={keepEditorFocus}
            className={toolButton}
        >
            {children}
        </Toggle>
    );
}

function LinkTool({ editor, active }: { editor: Editor; active: boolean }) {
    const [open, setOpen] = useState(false);
    const [address, setAddress] = useState('');
    const [problem, setProblem] = useState<string | null>(null);

    function apply() {
        const href = linkFrom(address);
        if (href === null) {
            setProblem('Use a web address or an email address.');
            return;
        }
        const { empty } = editor.state.selection;
        if (empty && !editor.isActive('link')) {
            editor
                .chain()
                .focus()
                .insertContent({ type: 'text', text: address.trim(), marks: [{ type: 'link', attrs: { href } }] })
                .run();
        } else {
            editor.chain().focus().extendMarkRange('link').setLink({ href }).run();
        }
        setOpen(false);
    }

    function remove() {
        editor.chain().focus().extendMarkRange('link').unsetLink().run();
        setOpen(false);
    }

    return (
        <Popover
            open={open}
            onOpenChange={(next) => {
                if (next) {
                    const current = editor.getAttributes('link') as { href?: string };
                    setAddress(current.href ?? '');
                    setProblem(null);
                }
                setOpen(next);
            }}
        >
            <ToolbarButton render={<PopoverTrigger />} aria-label="Link" aria-pressed={active} className={toolButton}>
                <LinkIcon />
            </ToolbarButton>
            <PopoverContent
                sideOffset={8}
                finalFocus={() => editor.view.dom}
                collisionPadding={16}
                className="z-50 w-[min(320px,calc(100vw-32px))] rounded-[12px] bg-white p-3 shadow-[0_8px_30px_rgb(0_0_0/0.14)] ring-1 ring-black/[0.07] outline-none dark:bg-neutral-900 dark:ring-white/[0.1]"
            >
                <form
                    onSubmit={(event) => {
                        event.preventDefault();
                        apply();
                    }}
                >
                    <label htmlFor="note-link" className="text-[13px] font-medium">
                        Link address
                    </label>
                    <Input
                        id="note-link"
                        type="text"
                        inputMode="url"
                        autoComplete="off"
                        autoCapitalize="none"
                        spellCheck={false}
                        value={address}
                        onValueChange={(value) => {
                            setAddress(value);
                            setProblem(null);
                        }}
                        placeholder="https://"
                        aria-invalid={problem !== null || undefined}
                        aria-describedby={problem !== null ? 'note-link-problem' : undefined}
                        className="mt-1 h-10 w-full rounded-lg bg-neutral-50 px-3 text-[16px] ring-1 ring-black/[0.09] outline-none focus-visible:ring-2 focus-visible:ring-neutral-900 dark:bg-neutral-800 dark:ring-white/[0.1] dark:focus-visible:ring-neutral-100"
                    />
                    {problem !== null ? (
                        <p id="note-link-problem" className="mt-1.5 text-[13px] text-danger dark:text-danger-dark">
                            {problem}
                        </p>
                    ) : (
                        <p className={`mt-1.5 text-[13px] ${muted}`}>Web addresses and email addresses only.</p>
                    )}
                    <div className="mt-3 flex justify-end gap-2">
                        {active ? (
                            <Button
                                type="button"
                                onClick={remove}
                                className={`h-9 rounded-lg px-3 text-[15px] font-semibold hover:bg-neutral-100 dark:hover:bg-neutral-800 ${focusRing}`}
                            >
                                Remove
                            </Button>
                        ) : null}
                        <Button
                            type="submit"
                            className={`h-9 rounded-lg bg-neutral-900 px-3 text-[15px] font-semibold text-white hover:bg-neutral-800 dark:bg-neutral-100 dark:text-neutral-900 ${focusRing}`}
                        >
                            {active ? 'Update' : 'Add link'}
                        </Button>
                    </div>
                </form>
            </PopoverContent>
        </Popover>
    );
}

const toolButton = `flex h-9 min-w-9 shrink-0 items-center justify-center rounded-lg text-neutral-700 select-none hover:bg-neutral-100 aria-pressed:bg-neutral-900 aria-pressed:text-white data-open:bg-neutral-100 dark:text-neutral-200 dark:hover:bg-neutral-800 dark:aria-pressed:bg-neutral-100 dark:aria-pressed:text-neutral-900 dark:data-open:bg-neutral-800 ${focusRing}`;

const menuItem =
    'flex min-h-10 cursor-default items-center gap-3 rounded-lg px-3 py-2 text-[15px] leading-[20px] text-neutral-900 outline-none select-none data-highlighted:bg-neutral-100 dark:text-neutral-100 dark:data-highlighted:bg-neutral-800';

function Glyph({ children }: { children: ReactNode }) {
    return (
        <svg
            aria-hidden="true"
            viewBox="0 0 20 20"
            className="size-5"
            fill="none"
            stroke="currentColor"
            strokeWidth={1.7}
            strokeLinecap="round"
            strokeLinejoin="round"
        >
            {children}
        </svg>
    );
}

function BulletIcon() {
    return (
        <Glyph>
            <path d="M8 5.5h8.5M8 10h8.5M8 14.5h8.5" />
            <circle cx="4" cy="5.5" r="0.9" fill="currentColor" />
            <circle cx="4" cy="10" r="0.9" fill="currentColor" />
            <circle cx="4" cy="14.5" r="0.9" fill="currentColor" />
        </Glyph>
    );
}

function NumberedIcon() {
    return (
        <Glyph>
            <path d="M8.5 5.5h8M8.5 10h8M8.5 14.5h8" />
            <path d="M3.2 4.2 4.4 3.6v4M3.2 12.2a1.3 1.3 0 0 1 2.4.6c0 .9-2.4 1.8-2.4 3h2.5" strokeWidth={1.3} />
        </Glyph>
    );
}

function TaskIcon() {
    return (
        <Glyph>
            <rect x="3" y="3.5" width="5" height="5" rx="1.2" />
            <path d="m3.8 13.6 1.3 1.3 2.4-2.6M11 6h6M11 14h6" />
        </Glyph>
    );
}

function CodeIcon() {
    return (
        <Glyph>
            <path d="m7 6-4 4 4 4M13 6l4 4-4 4" />
        </Glyph>
    );
}

function QuoteIcon() {
    return (
        <Glyph>
            <path d="M5 4.5v11M9 7h7.5M9 10.5h7.5M9 14h5" />
        </Glyph>
    );
}

function LinkIcon() {
    return (
        <Glyph>
            <path d="M8.5 11.5a3 3 0 0 0 4.24 0l2.5-2.5a3 3 0 0 0-4.24-4.24l-.75.75" />
            <path d="M11.5 8.5a3 3 0 0 0-4.24 0l-2.5 2.5a3 3 0 0 0 4.24 4.24l.75-.75" />
        </Glyph>
    );
}

function SmallChevron() {
    return (
        <svg
            aria-hidden="true"
            viewBox="0 0 16 16"
            className="size-3.5 text-neutral-400"
            fill="none"
            stroke="currentColor"
            strokeWidth={2}
            strokeLinecap="round"
            strokeLinejoin="round"
        >
            <path d="m4 6 4 4 4-4" />
        </svg>
    );
}

function CheckMark() {
    return (
        <svg
            aria-hidden="true"
            viewBox="0 0 16 16"
            className="size-4"
            fill="none"
            stroke="currentColor"
            strokeWidth={2}
            strokeLinecap="round"
            strokeLinejoin="round"
        >
            <path d="m3.5 8.5 3 3 6-7" />
        </svg>
    );
}
