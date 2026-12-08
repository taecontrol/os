import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

class ExportError extends Error {}

function fail(message) {
    throw new ExportError(message);
}

function parseArgs(argv) {
    const options = {
        out: null,
        d1: 'nook',
        r2: 'nook-files',
        accountId: process.env.CLOUDFLARE_ACCOUNT_ID || null,
        wrangler: null,
        buckets: [],
        includeIdsFile: null,
        skipFiles: false,
        overwriteMapping: false,
    };

    for (let index = 0; index < argv.length; index += 1) {
        const arg = argv[index];
        if (arg === '--out') {
            options.out = argv[++index] || fail('--out requires a directory path');
        } else if (arg === '--d1') {
            options.d1 = argv[++index] || fail('--d1 requires a database name');
        } else if (arg === '--r2') {
            options.r2 = argv[++index] || fail('--r2 requires a bucket name');
        } else if (arg === '--account-id') {
            options.accountId = argv[++index] || fail('--account-id requires an ID');
        } else if (arg === '--wrangler') {
            options.wrangler = argv[++index] || fail('--wrangler requires a command');
        } else if (arg === '--bucket') {
            options.buckets.push(argv[++index] || fail('--bucket requires a bucket path'));
        } else if (arg === '--include-ids') {
            options.includeIdsFile = argv[++index] || fail('--include-ids requires a file path');
        } else if (arg === '--skip-files') {
            options.skipFiles = true;
        } else if (arg === '--overwrite-mapping') {
            options.overwriteMapping = true;
        } else if (arg === '--help' || arg === '-h') {
            console.log(
                [
                    'Usage: node scripts/nook-export.mjs --out <dir> [options]',
                    '',
                    'Options:',
                    '  --out <dir>            Output directory for manifest.json, files/, mapping.json, review.md',
                    '  --d1 <name>            Cloudflare D1 database name (default: nook)',
                    '  --r2 <name>            Cloudflare R2 bucket name (default: nook-files)',
                    '  --account-id <id>      Cloudflare account ID (auto-detected if omitted)',
                    '  --wrangler <cmd>       Wrangler binary override',
                    '  --bucket <path>        Export only memories in this bucket (repeatable)',
                    '  --include-ids <file>   JSON array or newline-separated memory UUIDs to include',
                    '  --skip-files           Skip downloading R2 attachment bytes',
                    '  --overwrite-mapping    Overwrite an existing mapping.json in --out',
                ].join('\n'),
            );
            process.exit(0);
        } else {
            fail(`Unknown argument: ${arg}`);
        }
    }

    if (!options.out) {
        fail('Pass --out <dir>. Run with --help for usage.');
    }

    return options;
}

function resolveWrangler(override) {
    if (override) {
        return { cmd: override, prefix: [] };
    }
    try {
        execFileSync('wrangler', ['--version'], { stdio: 'ignore' });
        return { cmd: 'wrangler', prefix: [] };
    } catch {
        return {
            cmd: 'pnpm',
            prefix: ['dlx', '--allow-build=esbuild', '--allow-build=workerd', 'wrangler'],
        };
    }
}

function execWrangler(runner, args, accountId) {
    const env = { ...process.env, CI: 'true' };
    if (accountId) {
        env.CLOUDFLARE_ACCOUNT_ID = accountId;
    }
    return execFileSync(runner.cmd, [...runner.prefix, ...args], {
        env,
        encoding: 'utf8',
        maxBuffer: 64 * 1024 * 1024,
        stdio: ['ignore', 'pipe', 'pipe'],
    });
}

function runWrangler(runner, args, accountId) {
    try {
        return execWrangler(runner, args, accountId);
    } catch (error) {
        const stderr = error && typeof error === 'object' && 'stderr' in error ? String(error.stderr) : '';
        fail(`wrangler ${args.slice(0, 3).join(' ')} failed: ${stderr.trim() || String(error)}`);
    }
}

function extractJson(raw) {
    const start = raw.search(/[[{]/);
    if (start === -1) {
        throw new Error('wrangler returned no JSON output');
    }
    return JSON.parse(raw.slice(start));
}

function discoverAccountId(runner, d1Name) {
    const whoami = runWrangler(runner, ['whoami'], null);
    const ids = [...new Set(whoami.match(/\b[0-9a-f]{32}\b/g) || [])];
    if (ids.length === 0) {
        fail('Could not discover a Cloudflare account ID from `wrangler whoami`. Pass --account-id.');
    }
    if (ids.length === 1) {
        return ids[0];
    }
    const matches = [];
    for (const id of ids) {
        try {
            const listed = extractJson(execWrangler(runner, ['d1', 'list', '--json'], id));
            if (Array.isArray(listed) && listed.some((db) => db && db.name === d1Name)) {
                matches.push(id);
            }
        } catch {}
    }
    if (matches.length === 0) {
        fail(`None of the ${ids.length} Cloudflare accounts contains D1 database \`${d1Name}\`. Pass --account-id.`);
    }
    if (matches.length > 1) {
        fail(
            `Multiple Cloudflare accounts (${matches.length}) contain D1 database \`${d1Name}\`. Pass --account-id explicitly.`,
        );
    }
    return matches[0];
}

function queryD1(runner, accountId, configPath, d1Name, sql) {
    const raw = runWrangler(
        runner,
        ['d1', 'execute', d1Name, '--remote', '--config', configPath, '--json', '--command', sql],
        accountId,
    );
    let parsed;
    try {
        parsed = extractJson(raw);
    } catch (error) {
        fail(String(error));
    }
    if (!Array.isArray(parsed) || parsed.length === 0 || !Array.isArray(parsed[0].results)) {
        fail('Unexpected D1 response shape for query');
    }
    return parsed[0].results;
}

function loadIncludeIds(filePath) {
    if (!filePath) {
        return null;
    }
    const raw = fs.readFileSync(filePath, 'utf8').trim();
    if (raw.startsWith('[')) {
        const parsed = JSON.parse(raw);
        if (!Array.isArray(parsed) || !parsed.every((item) => typeof item === 'string')) {
            fail(`${filePath} must be a JSON array of strings or newline-separated IDs`);
        }
        return new Set(parsed.map((item) => item.trim()).filter(Boolean));
    }
    return new Set(
        raw
            .split(/\r?\n/)
            .map((line) => line.trim())
            .filter(Boolean),
    );
}

function isSafeMemoryId(id) {
    return typeof id === 'string' && id.length > 0 && id.length <= 59 && /^[A-Za-z0-9_-]+$/.test(id);
}

function isSafeFilename(name) {
    return (
        typeof name === 'string' &&
        name.length > 0 &&
        name.length <= 255 &&
        !name.includes('/') &&
        !name.includes('\\') &&
        !name.includes('\0') &&
        name !== '.' &&
        name !== '..'
    );
}

function assertNotSymlink(targetPath) {
    if (!fs.existsSync(targetPath)) {
        return;
    }
    const stat = fs.lstatSync(targetPath);
    if (stat.isSymbolicLink()) {
        fail(`Refusing to write through symbolic link: ${targetPath}`);
    }
}

function stagePrivateFile(dir, name, content, suffix) {
    const tmpPath = path.join(dir, `.tmp-${name}-${suffix}`);
    fs.writeFileSync(tmpPath, content, { mode: 0o600 });
    fs.chmodSync(tmpPath, 0o600);
    return tmpPath;
}

function sha256File(filePath) {
    const hash = createHash('sha256');
    const data = fs.readFileSync(filePath);
    hash.update(data);
    return { size: data.length, sha256: hash.digest('hex') };
}

function suggestSpaceName(bucketPath) {
    const first = bucketPath.split('/')[0] || bucketPath;
    return first.charAt(0).toUpperCase() + first.slice(1);
}

function buildReviewMarkdown(manifest) {
    const byBucket = new Map();
    for (const memory of manifest.memories) {
        const entry = byBucket.get(memory.bucket) || { count: 0, files: 0, bytes: 0 };
        entry.count += 1;
        entry.files += memory.files.length;
        for (const file of memory.files) {
            entry.bytes += file.size;
        }
        byBucket.set(memory.bucket, entry);
    }

    const totalFiles = manifest.memories.reduce((sum, memory) => sum + memory.files.length, 0);
    const totalBytes = manifest.memories.reduce(
        (sum, memory) => sum + memory.files.reduce((fileSum, file) => fileSum + file.size, 0),
        0,
    );

    const lines = [
        '# Nook Export Review',
        '',
        `- Exported at: \`${manifest.exported_at}\``,
        `- Memories: **${manifest.memories.length}**`,
        `- Files: **${totalFiles}** (${totalBytes} bytes)`,
        `- Buckets: **${byBucket.size}**`,
        '',
        '| Bucket | Memories | Files | Bytes |',
        '| --- | ---: | ---: | ---: |',
    ];

    for (const [bucket, stats] of [...byBucket.entries()].sort((left, right) => left[0].localeCompare(right[0]))) {
        lines.push(`| \`${bucket}\` | ${stats.count} | ${stats.files} | ${stats.bytes} |`);
    }

    lines.push('');
    return lines.join('\n');
}

function copyTreePrivate(sourceDir, destDir) {
    fs.mkdirSync(destDir, { recursive: true, mode: 0o700 });
    fs.chmodSync(destDir, 0o700);
    for (const entry of fs.readdirSync(sourceDir, { withFileTypes: true })) {
        const src = path.join(sourceDir, entry.name);
        const dst = path.join(destDir, entry.name);
        if (entry.isDirectory()) {
            copyTreePrivate(src, dst);
        } else if (entry.isFile()) {
            fs.copyFileSync(src, dst);
            fs.chmodSync(dst, 0o600);
        }
    }
}

function run() {
    const options = parseArgs(process.argv.slice(2));
    const runner = resolveWrangler(options.wrangler);
    const accountId = options.accountId || discoverAccountId(runner, options.d1);
    const includeIds = loadIncludeIds(options.includeIdsFile);
    const bucketFilter = options.buckets.length > 0 ? new Set(options.buckets) : null;

    const outDir = path.resolve(options.out);
    assertNotSymlink(outDir);
    if (fs.existsSync(outDir)) {
        if (!fs.lstatSync(outDir).isDirectory()) {
            fail(`Output path is not a directory: ${outDir}`);
        }
        const entries = fs.readdirSync(outDir);
        if (entries.length > 0 && !fs.existsSync(path.join(outDir, 'manifest.json'))) {
            fail(
                `Output directory \`${outDir}\` is not empty and has no manifest.json. Pass a fresh directory or an existing Nook export.`,
            );
        }
        assertNotSymlink(path.join(outDir, 'files'));
        assertNotSymlink(path.join(outDir, 'manifest.json'));
        assertNotSymlink(path.join(outDir, 'review.md'));
        assertNotSymlink(path.join(outDir, 'mapping.json'));
    }

    const tempDir = fs.mkdtempSync(path.join(os.tmpdir(), 'nook-export-'));
    fs.chmodSync(tempDir, 0o700);
    const wranglerConfig = path.join(tempDir, 'wrangler.jsonc');
    fs.writeFileSync(
        wranglerConfig,
        JSON.stringify(
            {
                name: 'nook-export-readonly',
                compatibility_date: '2026-07-30',
                d1_databases: [{ binding: 'DB', database_name: options.d1 }],
            },
            null,
            2,
        ),
        { mode: 0o600 },
    );

    const stagedFilesDir = path.join(tempDir, 'files');
    fs.mkdirSync(stagedFilesDir, { recursive: true, mode: 0o700 });

    try {
        const buckets = queryD1(
            runner,
            accountId,
            wranglerConfig,
            options.d1,
            'SELECT path, created_at FROM buckets ORDER BY path ASC',
        );

        const rawMemories = queryD1(
            runner,
            accountId,
            wranglerConfig,
            options.d1,
            [
                'SELECT m.id, m.bucket, m.created_at, m.updated_at, v.content, v.tags',
                'FROM memories m',
                'JOIN memory_versions v ON v.memory_id = m.id AND v.version = m.current_version',
                'ORDER BY m.created_at ASC, m.id ASC',
            ].join(' '),
        );

        const rawFiles = queryD1(
            runner,
            accountId,
            wranglerConfig,
            options.d1,
            [
                'SELECT memory_id, name, object_key, media_type, size, sha256, attached_at',
                'FROM memory_files',
                'ORDER BY attached_at ASC, name ASC',
            ].join(' '),
        );

        const selectedMemories = rawMemories.filter((row) => {
            if (bucketFilter && !bucketFilter.has(row.bucket)) {
                return false;
            }
            if (includeIds && !includeIds.has(row.id)) {
                return false;
            }
            return true;
        });

        if (includeIds) {
            const found = new Set(selectedMemories.map((row) => row.id));
            const missing = [...includeIds].filter((id) => !found.has(id));
            if (missing.length > 0) {
                fail(`Included memory IDs not found in Nook: ${missing.join(', ')}`);
            }
        }

        const filesByMemory = new Map();
        for (const file of rawFiles) {
            const list = filesByMemory.get(file.memory_id) || [];
            list.push(file);
            filesByMemory.set(file.memory_id, list);
        }

        const exportedMemories = [];
        let downloadedCount = 0;

        for (const row of selectedMemories) {
            if (!isSafeMemoryId(row.id)) {
                fail(`Unsafe memory ID in Nook: ${String(row.id)}`);
            }
            let tags;
            try {
                tags = JSON.parse(row.tags);
            } catch {
                fail(`Memory ${row.id} has invalid tags JSON`);
            }
            if (!Array.isArray(tags) || !tags.every((tag) => typeof tag === 'string')) {
                fail(`Memory ${row.id} tags is not a string array`);
            }

            const attached = filesByMemory.get(row.id) || [];
            const exportedFiles = [];

            for (const file of attached) {
                if (!isSafeFilename(file.name)) {
                    fail(`Unsafe attachment filename on memory ${row.id}: ${String(file.name)}`);
                }
                const relPath = path.posix.join('files', row.id, file.name);
                const stagedPath = path.join(stagedFilesDir, row.id, file.name);

                if (!options.skipFiles) {
                    fs.mkdirSync(path.dirname(stagedPath), { recursive: true, mode: 0o700 });
                    fs.chmodSync(path.dirname(stagedPath), 0o700);
                    runWrangler(
                        runner,
                        ['r2', 'object', 'get', `${options.r2}/${file.object_key}`, '--remote', '--file', stagedPath],
                        accountId,
                    );
                    fs.chmodSync(stagedPath, 0o600);
                    const actual = sha256File(stagedPath);
                    if (actual.size !== Number(file.size)) {
                        fail(
                            `Size mismatch for ${row.id}/${file.name}: expected ${file.size} bytes, got ${actual.size}`,
                        );
                    }
                    if (actual.sha256 !== String(file.sha256).toLowerCase()) {
                        fail(
                            `SHA-256 mismatch for ${row.id}/${file.name}: expected ${file.sha256}, got ${actual.sha256}`,
                        );
                    }
                    downloadedCount += 1;
                }

                exportedFiles.push({
                    name: file.name,
                    media_type: file.media_type,
                    size: Number(file.size),
                    sha256: String(file.sha256).toLowerCase(),
                    attached_at: file.attached_at,
                    path: relPath,
                });
            }

            exportedMemories.push({
                id: row.id,
                bucket: row.bucket,
                content: row.content,
                tags,
                created_at: row.created_at,
                updated_at: row.updated_at,
                files: exportedFiles,
            });
        }

        const usedBuckets = new Set(exportedMemories.map((memory) => memory.bucket));
        const exportedBuckets = buckets.filter((bucket) => usedBuckets.has(bucket.path));

        const manifest = {
            version: 1,
            exported_at: new Date().toISOString(),
            buckets: exportedBuckets,
            memories: exportedMemories,
        };

        fs.mkdirSync(outDir, { recursive: true, mode: 0o700 });
        fs.chmodSync(outDir, 0o700);

        const suffix = `${process.pid}-${Date.now()}`;
        const manifestTarget = path.join(outDir, 'manifest.json');
        const reviewTarget = path.join(outDir, 'review.md');
        const mappingTarget = path.join(outDir, 'mapping.json');
        const writeMapping = options.overwriteMapping || !fs.existsSync(mappingTarget);

        const stagedPaths = [];
        const finalFilesDir = path.join(outDir, 'files');
        const nextFilesDir = path.join(outDir, `.files-next-${suffix}`);
        const oldFilesDir = path.join(outDir, `.files-old-${suffix}`);
        let filesSwapped = false;
        let hadPreviousFiles = false;

        try {
            const manifestTmp = stagePrivateFile(
                outDir,
                'manifest.json',
                `${JSON.stringify(manifest, null, 2)}\n`,
                suffix,
            );
            stagedPaths.push(manifestTmp);

            const reviewTmp = stagePrivateFile(outDir, 'review.md', buildReviewMarkdown(manifest), suffix);
            stagedPaths.push(reviewTmp);

            let mappingTmp = null;
            if (writeMapping) {
                const mappingBuckets = {};
                for (const bucketPath of [...usedBuckets].sort((left, right) => left.localeCompare(right))) {
                    mappingBuckets[bucketPath] = {
                        space: suggestSpaceName(bucketPath),
                        tags: [],
                    };
                }
                const mapping = {
                    buckets: mappingBuckets,
                    skip_buckets: [],
                    skip_ids: [],
                    drop_tags: [],
                };
                mappingTmp = stagePrivateFile(outDir, 'mapping.json', `${JSON.stringify(mapping, null, 2)}\n`, suffix);
                stagedPaths.push(mappingTmp);
            }

            if (!options.skipFiles) {
                copyTreePrivate(stagedFilesDir, nextFilesDir);
                hadPreviousFiles = fs.existsSync(finalFilesDir);
                if (hadPreviousFiles) {
                    fs.renameSync(finalFilesDir, oldFilesDir);
                }
                fs.renameSync(nextFilesDir, finalFilesDir);
                filesSwapped = true;
            }

            fs.renameSync(manifestTmp, manifestTarget);
            fs.renameSync(reviewTmp, reviewTarget);
            if (mappingTmp) {
                fs.renameSync(mappingTmp, mappingTarget);
            }

            if (filesSwapped && hadPreviousFiles) {
                fs.rmSync(oldFilesDir, { recursive: true, force: true });
            }
        } catch (error) {
            if (filesSwapped) {
                fs.rmSync(finalFilesDir, { recursive: true, force: true });
                if (hadPreviousFiles && fs.existsSync(oldFilesDir)) {
                    fs.renameSync(oldFilesDir, finalFilesDir);
                }
            }
            fs.rmSync(nextFilesDir, { recursive: true, force: true });
            for (const staged of stagedPaths) {
                fs.rmSync(staged, { force: true });
            }
            throw error;
        }

        console.log(
            `Exported ${exportedMemories.length} memories across ${usedBuckets.size} buckets and verified ${downloadedCount} files in ${outDir}.`,
        );
    } finally {
        fs.rmSync(tempDir, { recursive: true, force: true });
    }
}

try {
    run();
} catch (error) {
    if (error instanceof ExportError) {
        console.error(`Error: ${error.message}`);
    } else {
        console.error(`Error: ${error instanceof Error ? error.message : String(error)}`);
    }
    process.exit(1);
}
