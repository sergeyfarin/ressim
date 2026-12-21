/**
 * The skills and `docs/DEPLOYMENT.md` give multi-step command blocks that must stop at the first
 * failing step: a gate that fails and lets the next line print a success message can be reported
 * as green. `( set -euo pipefail … )` does not guarantee that. Bash ignores `set -e` inside a
 * subshell that itself runs where errexit is ignored (an `if` condition, the left side of
 * `&&`/`||`, after `!`), and some agent harnesses run every command in such a context (#240).
 * The blocks therefore run in a fresh shell:
 *
 *     script=$(cat <<'EOF'
 *     set -euo pipefail
 *     …
 *     EOF
 *     ) && bash -c "$script"
 *
 * The `&&` is load-bearing: `bash -c "$(cat …)"` runs an empty script and returns 0 when the
 * script cannot be read.
 *
 * These tests pin that form for every fenced block that sets `set -euo pipefail`, keep the files
 * LF (in a CRLF copy every captured line keeps its CR, so bash rejects `set -euo pipefail` with
 * `pipefail\r: invalid option name` and runs nothing), and run each block verbatim where `set -e` is
 * ignored, twice: with a failing first step injected, and with `cat` missing so the script cannot
 * be loaded. Either way nothing in the block may run and the caller must see a non-zero status.
 * The runs happen in an empty temporary directory with a PATH that holds only `bash` (and `cat`
 * for the first probe), so a block that regressed cannot reach git, gh, pnpm or the network.
 */
import { describe, expect, it } from 'vitest';
import { spawnSync } from 'node:child_process';
import {
    copyFileSync,
    mkdirSync,
    mkdtempSync,
    readFileSync,
    readdirSync,
    rmSync,
    statSync,
    symlinkSync,
    writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = fileURLToPath(new URL('..', import.meta.url));

function markdownFiles(dir: string): string[] {
    return readdirSync(dir).flatMap((name) => {
        const full = path.join(dir, name);
        if (statSync(full).isDirectory()) return markdownFiles(full);
        return name.endsWith('.md') ? [full] : [];
    });
}

const FILES = [
    ...markdownFiles(path.join(ROOT, '.claude/skills')),
    ...markdownFiles(path.join(ROOT, 'docs')),
    path.join(ROOT, 'AGENTS.md'),
    path.join(ROOT, 'README.md'),
];

const OPEN = `script=$(cat <<'EOF'`;
const CLOSE = [`EOF`, `) && bash -c "$script"`];

type Block = { where: string; indent: string; body: string };

/** Every ```sh / ```bash fence whose body has a `set -euo pipefail` line. */
function strictBlocks(): Block[] {
    const fence = /^([ \t]*)```(?:sh|bash)[ \t]*\n([\s\S]*?)^[ \t]*```[ \t]*$/gm;
    return FILES.flatMap((file) => {
        const text = readFileSync(file, 'utf8');
        return [...text.matchAll(fence)]
            .filter((m) => /^[ \t]*set -euo pipefail[ \t]*$/m.test(m[2]))
            .map((m) => {
                const line = text.slice(0, m.index).split('\n').length;
                return { where: `${path.relative(ROOT, file)}:${line}`, indent: m[1], body: m[2] };
            });
    });
}

// Placeholders the blocks ask the reader to fill in, replaced so the block parses.
const PLACEHOLDERS: [string, string][] = [
    ['pnpm@<v>', 'pnpm@1.0.0'],
    ['<number or pull request URL>', '1'],
    ['"<title>"', '"t"'],
    ['<file>', 'f'],
];

/** Run `src` as the left side of `||`, where bash ignores `set -e`, with only `tools` on PATH. */
function runWhereSetEIsIgnored(src: string, tools: string[]) {
    const sandbox = mkdtempSync(path.join(tmpdir(), 'ressim-strict-block-'));
    try {
        const bin = path.join(sandbox, 'bin');
        const work = path.join(sandbox, 'work');
        mkdirSync(bin);
        mkdirSync(work);
        for (const tool of tools) {
            const real = spawnSync('bash', ['-c', `command -v ${tool}`], { encoding: 'utf8' });
            symlinkSync(real.stdout.trim(), path.join(bin, tool));
        }
        const r = spawnSync(
            path.join(bin, 'bash'),
            ['-c', 'set -e\n{ eval "$BLOCK"\n} || echo "caller saw status $?"'],
            { cwd: work, env: { BLOCK: src, PATH: bin }, encoding: 'utf8', timeout: 20_000 },
        );
        return `${r.stdout}${r.stderr}`;
    } finally {
        rmSync(sandbox, { recursive: true, force: true });
    }
}

/** The block with its placeholders filled and `lines` inserted after `set -euo pipefail`. */
function inject(b: Block, lines: string[]) {
    let src = b.body;
    for (const [from, to] of PLACEHOLDERS) src = src.split(from).join(to);
    const out = src.replace(
        /^([ \t]*)set -euo pipefail[ \t]*$/m,
        (_m, indent: string) => [`${indent}set -euo pipefail`, ...lines.map((l) => indent + l)].join('\n'),
    );
    expect(out).not.toBe(src);
    return out;
}

const blocks = strictBlocks();
const cases = blocks.map((b) => [b.where, b] as const);

describe('strict command blocks in the skills and docs', () => {
    it('keeps the scanned files LF', () => {
        // The bytes, so this holds in a Git checkout and in a source export alike.
        const rel = FILES.map((f) => path.relative(ROOT, f));
        const crlf = rel.filter((f) => readFileSync(path.join(ROOT, f), 'utf8').includes('\r'));
        expect(crlf).toEqual([]);
    });

    it('pins every scanned file to eol=lf in .gitattributes', () => {
        // Resolved in an isolated repository holding only this tree's .gitattributes, so the check
        // needs no `.git` here (a `git archive` export has none). Nothing from the caller's Git
        // setup may answer instead: no inherited GIT_* variable (GIT_DIR, GIT_WORK_TREE, …), no
        // user or system config, no system or XDG attributes file, no template `info/attributes`.
        const rel = FILES.map((f) => path.relative(ROOT, f));
        const fixture = mkdtempSync(path.join(tmpdir(), 'ressim-gitattributes-'));
        try {
            const repo = path.join(fixture, 'repo');
            const home = path.join(fixture, 'home');
            const templates = path.join(fixture, 'templates');
            const noAttributes = path.join(fixture, 'no-attributes');
            for (const dir of [repo, home, templates]) mkdirSync(dir);
            writeFileSync(noAttributes, '');
            const env: NodeJS.ProcessEnv = Object.fromEntries(
                Object.entries(process.env).filter(([k]) => !k.startsWith('GIT_')),
            );
            Object.assign(env, {
                HOME: home,
                XDG_CONFIG_HOME: path.join(home, '.config'),
                GIT_CONFIG_NOSYSTEM: '1',
                GIT_CONFIG_GLOBAL: '/dev/null',
                GIT_ATTR_NOSYSTEM: '1',
                GIT_CEILING_DIRECTORIES: fixture,
            });
            const git = (...args: string[]) =>
                spawnSync('git', ['-c', `core.attributesFile=${noAttributes}`, ...args], {
                    cwd: repo,
                    env,
                    encoding: 'utf8',
                });
            expect(git('init', '-q', `--template=${templates}`).status).toBe(0);
            copyFileSync(path.join(ROOT, '.gitattributes'), path.join(repo, '.gitattributes'));
            const attrs = git('check-attr', 'eol', '--', ...rel);
            expect(attrs.stderr).toBe('');
            expect(attrs.status).toBe(0);
            const notPinned = attrs.stdout.split('\n').filter((l) => l && !l.endsWith(': eol: lf'));
            expect(notPinned).toEqual([]);
        } finally {
            rmSync(fixture, { recursive: true, force: true });
        }
    });

    it('finds the blocks it guards', () => {
        // update-dependencies (5), review-pr (1), work-issue (1), DEPLOYMENT (2) when written.
        expect(blocks.length).toBeGreaterThanOrEqual(9);
    });

    it.each(cases)('%s runs in a fresh shell', (_where, b) => {
        const lines = b.body.replace(/\n$/, '').split('\n');
        const code = lines.filter((l) => !/^#/.test(l));
        // Column 0, so the heredoc terminator still matches when the raw file is copied verbatim.
        expect(b.indent).toBe('');
        expect(code[0]).toBe(OPEN);
        expect(code[1]).toBe('set -euo pipefail');
        expect(code.slice(-2)).toEqual(CLOSE);
        expect(code.slice(2, -2)).not.toContain('EOF');
    });

    it.each(cases)('%s stops at a failing step where set -e is ignored', (_where, b) => {
        const out = runWhereSetEIsIgnored(inject(b, ['false', 'echo SENTINEL-AFTER-FAILURE']), ['bash', 'cat']);
        expect(out).not.toContain('SENTINEL-AFTER-FAILURE');
        expect(out).toContain('caller saw status 1');
    });

    it.each(cases)('%s runs nothing and fails when its script cannot be loaded', (_where, b) => {
        // No `cat` on PATH: reading the heredoc fails before any step can run.
        const out = runWhereSetEIsIgnored(inject(b, ['echo SENTINEL-SCRIPT-RAN']), ['bash']);
        expect(out).not.toContain('SENTINEL-SCRIPT-RAN');
        expect(out).toMatch(/caller saw status [1-9]/);
    });
});
