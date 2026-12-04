import { type ChildProcess, execFileSync, spawn } from 'node:child_process';
import { createHash, randomBytes } from 'node:crypto';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import type { Browser } from 'playwright';

export const password = 'violet kayak under the pier';

const root = resolve(import.meta.dirname, '../..');
const binary = join(root, 'target/debug/os');
const startupBudget = 30_000;

export function fingerprint(address: string) {
    return createHash('sha256').update(address).digest('hex').slice(0, 12);
}

export class Installation {
    readonly url: string;
    private readonly folder: string;
    private readonly environment: NodeJS.ProcessEnv;
    private server: ChildProcess | null = null;
    private database: DatabaseSync | null = null;

    constructor(port: number) {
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
            LOG_CHANNEL: 'stderr',
            LOG_LEVEL: 'warn',
        };
    }

    async start() {
        this.run('migrate', '--force');
        const keyFile = join(this.folder, 'push.key');
        this.run('push:key', keyFile);
        this.environment.VAPID_PRIVATE_KEY = readFileSync(keyFile, 'utf8');
        const port = new URL(this.url).port;
        this.server = spawn(binary, ['serve', '--host', '127.0.0.1', '--port', port], {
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

    async createUser(browser: Browser, email: string, name: string) {
        await this.choosePassword(browser, this.run('user:create', email, name));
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
        return execFileSync(binary, args, { cwd: root, env: this.environment, encoding: 'utf8', stdio: 'pipe' });
    }
}
