import { type ChildProcess, execFileSync, spawn } from 'node:child_process';
import { createHash, randomBytes } from 'node:crypto';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import type { Browser } from 'playwright';

export const password = 'violet kayak under the pier';

const root = resolve(import.meta.dirname, '../..');
const defaultBinary = join(root, 'target/debug/os');
const probeBinary = join(root, 'target/debug/examples/probe_installation');
const startupBudget = 30_000;

const iso = (seconds: number) => new Date(seconds * 1000).toISOString();

function micros(date: Date) {
    return date
        .toISOString()
        .replace(
            /\.(\d{3})Z$/,
            (_, millis: string) => `.${millis}${String(Math.floor(Math.random() * 1000)).padStart(3, '0')}Z`,
        );
}

function foldedWords(text: string) {
    return text.toLowerCase().normalize('NFKD').replace(/\p{M}/gu, '').split(/\s+/).filter(Boolean).join(' ');
}

export function fingerprint(address: string) {
    return createHash('sha256').update(address).digest('hex').slice(0, 12);
}

export class Installation {
    readonly url: string;
    private readonly folder: string;
    private readonly environment: NodeJS.ProcessEnv;
    private server: ChildProcess | null = null;
    private database: DatabaseSync | null = null;
    private readonly binary: string;
    private readonly probe: boolean;

    constructor(port: number, options: { probe?: boolean; modules?: string } = {}) {
        this.probe = options.probe ?? false;
        this.binary = this.probe ? probeBinary : defaultBinary;
        this.url = `http://127.0.0.1:${port}`;
        this.folder = mkdtempSync(join(tmpdir(), 'os-browser-'));
        this.environment = {
            PATH: process.env.PATH,
            APP_NAME: 'OS',
            APP_ENV: 'local',
            APP_KEY: `base64:${randomBytes(32).toString('base64')}`,
            APP_URL: this.url,
            DB_CONNECTION: 'sqlite',
            DATABASE_URL: `sqlite://${join(this.folder, 'os.sqlite')}?mode=rwc`,
            SESSION_DRIVER: 'database',
            CACHE_STORE: 'database',
            QUEUE_CONNECTION: 'sync',
            BCRYPT_ROUNDS: '4',
            ALLOWED_CLIENTS: 'claude-ai,codex',
            LOG_CHANNEL: 'stderr',
            LOG_LEVEL: 'warn',
            ...(options.probe ? { MODULES: 'probe' } : {}),
            ...(options.modules ? { MODULES: options.modules } : {}),
        };
    }

    async start() {
        this.run('migrate', '--force');
        if (this.probe) this.run('module:on', 'probe');
        const keyFile = join(this.folder, 'push.key');
        this.run('push:key', keyFile);
        this.environment.VAPID_PRIVATE_KEY = readFileSync(keyFile, 'utf8');
        const port = new URL(this.url).port;
        this.server = spawn(this.binary, ['serve', '--host', '127.0.0.1', '--port', port], {
            cwd: root,
            env: this.environment,
            stdio: ['ignore', 'ignore', 'inherit'],
        });
        const deadline = Date.now() + startupBudget;
        while (Date.now() < deadline) {
            const up = await fetch(`${this.url}/up`).then(
                (response) => response.ok,
                () => false,
            );
            if (up) return;
            await new Promise((resolve) => setTimeout(resolve, 100));
        }
        throw new Error(`OS did not answer ${this.url}/up within ${startupBudget} ms`);
    }

    async stop() {
        this.database?.close();
        const server = this.server;
        if (server && server.exitCode === null) {
            const exited = new Promise((resolve) => server.once('exit', resolve));
            server.kill('SIGTERM');
            await exited;
        }
        rmSync(this.folder, { recursive: true, force: true });
    }

    setModule(key: string, on: boolean) {
        this.run(on ? 'module:on' : 'module:off', key);
    }

    async createUser(browser: Browser, email: string, name: string) {
        await this.choosePassword(browser, this.run('user:create', email, name));
    }

    async signedInPage(
        browser: Browser,
        email: string,
        name: string,
        viewport: { width: number; height: number } = { width: 390, height: 844 },
    ) {
        await this.createUser(browser, email, name);
        const context = await browser.newContext({ baseURL: this.url, viewport });
        const page = await context.newPage();
        page.setDefaultTimeout(20_000);
        await page.goto('/login');
        await page.fill('input[name=email]', email);
        await page.fill('input[name=password]', password);
        await page.press('input[name=password]', 'Enter');
        await page.waitForSelector('main[data-screen=home]');
        return { context, page };
    }

    async changePassword(browser: Browser, email: string) {
        await this.choosePassword(browser, this.run('user:password-link', email));
    }

    phonesOf(email: string): string[] {
        const rows = this.db()
            .prepare(
                'SELECT push_subscriptions.endpoint FROM push_subscriptions JOIN users ON users.id = push_subscriptions.user_id WHERE users.email = ? ORDER BY push_subscriptions.id',
            )
            .all(email);
        return rows.map((row) => fingerprint(String(row.endpoint)));
    }

    forgetPhonesOf(email: string) {
        this.db()
            .prepare('DELETE FROM push_subscriptions WHERE user_id = (SELECT id FROM users WHERE email = ?)')
            .run(email);
    }

    seedConnection(
        email: string,
        options: { client: string; name: string; lifetimeDays?: number; revoked?: boolean },
    ): number {
        const now = Math.floor(Date.now() / 1000);
        const expiresAt = iso(now + (options.lifetimeDays ?? 30) * 86_400);
        const revokedAt = options.revoked ? iso(now - 60) : null;
        const createdAt = iso(now);
        const result = this.db()
            .prepare(
                'INSERT INTO connections (user_id, client, name, expires_at, revoked_at, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?)',
            )
            .run(this.userId(email), options.client, options.name, expiresAt, revokedAt, createdAt, createdAt);
        return Number(result.lastInsertRowid);
    }

    seedEntry(
        email: string,
        options: {
            connectionId: number;
            capability?: string | null;
            tool?: string | null;
            outcome?: string | null;
            reason?: string | null;
            purpose?: string | null;
            session?: string | null;
            startedAt?: number;
            finishedAt?: number | null;
            message?: string | null;
            details?: string | null;
            spaceId?: number | null;
            spaceName?: string | null;
            readAt?: number | null;
        },
    ): number {
        const user = this.userId(email);
        const { inbox_position: position } = this.db()
            .prepare('UPDATE users SET inbox_position = inbox_position + 1 WHERE id = ? RETURNING inbox_position')
            .get(user) as { inbox_position: number };
        const now = options.startedAt ?? Math.floor(Date.now() / 1000);
        const startedAt = iso(now);
        const finishedAt = options.outcome === null ? null : iso(options.finishedAt ?? now);
        const entryResult = this.db()
            .prepare(
                'INSERT INTO audit_entries (user_id, connection_id, capability, tool, outcome, reason, claimed_purpose, claimed_session, started_at, finished_at, space_id, space_name, inbox_position, read_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)',
            )
            .run(
                user,
                options.connectionId,
                options.capability === undefined ? 'notifications.send' : options.capability,
                options.tool ?? null,
                options.outcome === undefined ? 'succeeded' : options.outcome,
                options.reason ?? null,
                options.purpose ?? null,
                options.session ?? null,
                startedAt,
                finishedAt,
                options.spaceId ?? null,
                options.spaceName ?? null,
                position,
                options.readAt === undefined || options.readAt === null ? null : iso(options.readAt),
            );
        const entryId = Number(entryResult.lastInsertRowid);
        if (options.message) {
            this.db()
                .prepare(
                    'INSERT INTO notifications (user_id, audit_entry_id, message, details, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?)',
                )
                .run(user, entryId, options.message, options.details ?? null, startedAt, startedAt);
        }
        return entryId;
    }

    reapInbox(): string {
        return this.run('inbox:reap');
    }

    entryReadAt(id: number): string | null | undefined {
        const row = this.db().prepare('SELECT read_at FROM audit_entries WHERE id = ?').get(id) as
            | { read_at: string | null }
            | undefined;
        return row?.read_at;
    }

    grantMode(connectionId: number, capability: string): string | null {
        const row = this.db()
            .prepare('SELECT mode FROM grants WHERE connection_id = ? AND capability = ? AND space_id IS NULL')
            .get(connectionId, capability) as { mode: string } | undefined;
        return row?.mode ?? null;
    }

    seedSpace(email: string, name: string): number {
        const user = this.userId(email);
        const now = new Date().toISOString();
        const key = name.normalize('NFC').trim().split(/\s+/).join(' ').toLowerCase().normalize('NFC');
        const result = this.db()
            .prepare('INSERT INTO spaces (user_id, name, name_key, created_at, updated_at) VALUES (?, ?, ?, ?, ?)')
            .run(user, name, key, now, now);
        return Number(result.lastInsertRowid);
    }

    seedAgent(email: string, name: string) {
        const now = new Date().toISOString();
        this.db()
            .prepare('INSERT INTO agents (user_id, name, name_key, created_at, updated_at) VALUES (?, ?, ?, ?, ?)')
            .run(this.userId(email), name, name.toLowerCase(), now, now);
    }

    seedSpaceGrant(email: string, options: { connectionId: number; spaceId: number; capability: string }) {
        const now = new Date().toISOString();
        this.db()
            .prepare(
                'INSERT INTO grants (user_id, connection_id, capability, mode, space_id, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?)',
            )
            .run(this.userId(email), options.connectionId, options.capability, 'allow', options.spaceId, now, now);
    }

    seedAgentToken(email: string, connectionId: number): string {
        const token = `os_at_${randomBytes(24).toString('hex')}`;
        const now = new Date().toISOString();
        this.db()
            .prepare(
                'INSERT INTO agent_tokens (user_id, connection_id, hash, created_at, updated_at) VALUES (?, ?, ?, ?, ?)',
            )
            .run(this.userId(email), connectionId, createHash('sha256').update(token).digest('hex'), now, now);
        return token;
    }

    async callTool(token: string, name: string, args: Record<string, unknown>) {
        const response = await fetch(`${this.url}/mcp`, {
            method: 'POST',
            headers: {
                authorization: `Bearer ${token}`,
                'content-type': 'application/json',
                accept: 'application/json, text/event-stream',
            },
            body: JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'tools/call', params: { name, arguments: args } }),
        });
        if (!response.ok) throw new Error(`${name} answered HTTP ${response.status}`);
        const reply = (await response.json()) as {
            result?: { isError: boolean; structuredContent: Record<string, unknown> };
        };
        if (!reply.result) throw new Error(`${name} answered ${JSON.stringify(reply)}`);
        return reply.result;
    }

    seedNote(
        email: string,
        note: { spaceId: number; title: string; body?: string; tags?: string[]; updatedAt?: Date },
    ): number {
        const user = this.userId(email);
        const body = note.body ?? '';
        const at = micros(note.updatedAt ?? new Date());
        const result = this.db()
            .prepare(
                'INSERT INTO notes (user_id, space_id, title, body, search_key, version, created_at, updated_at) VALUES (?, ?, ?, ?, ?, 1, ?, ?)',
            )
            .run(user, note.spaceId, note.title, body, `${foldedWords(note.title)}\n${foldedWords(body)}`, at, at);
        const id = Number(result.lastInsertRowid);
        for (const tag of note.tags ?? []) {
            this.db().prepare('INSERT INTO note_tags (user_id, note_id, tag) VALUES (?, ?, ?)').run(user, id, tag);
        }
        return id;
    }

    moveNote(id: number, to: { updatedAt: Date; createdAt?: Date }) {
        const updated = micros(to.updatedAt);
        this.db()
            .prepare('UPDATE notes SET updated_at = ?, created_at = ? WHERE id = ?')
            .run(updated, micros(to.createdAt ?? to.updatedAt), id);
    }

    noteCount(email: string): number {
        const row = this.db()
            .prepare('SELECT COUNT(*) AS count FROM notes WHERE user_id = ?')
            .get(this.userId(email)) as {
            count: number;
        };
        return Number(row.count);
    }

    note(id: number) {
        const row = this.db()
            .prepare(
                'SELECT title, body, version, created_by_connection_id AS createdBy, edited_by_connection_id AS editedBy FROM notes WHERE id = ?',
            )
            .get(id) as
            | { title: string; body: string; version: number; createdBy: number | null; editedBy: number | null }
            | undefined;
        if (row === undefined) return null;
        const tags = this.db()
            .prepare('SELECT tag FROM note_tags WHERE note_id = ? ORDER BY tag')
            .all(id)
            .map((tag) => String(tag.tag));
        return { ...row, version: Number(row.version), tags };
    }

    spaceGrants(connectionId: number, spaceId: number): string[] {
        const rows = this.db()
            .prepare(
                "SELECT capability FROM grants WHERE connection_id = ? AND space_id = ? AND mode = 'allow' ORDER BY capability",
            )
            .all(connectionId, spaceId);
        return rows.map((row) => String(row.capability));
    }

    spaceId(email: string, name: string): number {
        const row = this.db()
            .prepare('SELECT id FROM spaces WHERE user_id = ? AND name = ?')
            .get(this.userId(email), name) as { id: number };
        return row.id;
    }

    spaceNames(email: string): string[] {
        const rows = this.db()
            .prepare('SELECT name FROM spaces WHERE user_id = ? ORDER BY name_key')
            .all(this.userId(email));
        return rows.map((row) => String(row.name));
    }

    private userId(email: string) {
        const user = this.db().prepare('SELECT id FROM users WHERE email = ?').get(email) as { id: number };
        return user.id;
    }

    private db() {
        if (!this.database) {
            this.database = new DatabaseSync(join(this.folder, 'os.sqlite'));
            this.database.exec('PRAGMA busy_timeout = 5000');
        }
        return this.database;
    }

    private async choosePassword(browser: Browser, printed: string) {
        const context = await browser.newContext();
        const page = await context.newPage();
        await page.goto(printed.trim());
        await page.fill('input[name=password]', password);
        await page.fill('input[name=password_confirmation]', password);
        await page.press('input[name=password_confirmation]', 'Enter');
        await page.waitForSelector('main[data-screen=home]');
        await context.close();
    }

    private run(...args: string[]) {
        return execFileSync(this.binary, args, { cwd: root, env: this.environment, encoding: 'utf8', stdio: 'pipe' });
    }
}
