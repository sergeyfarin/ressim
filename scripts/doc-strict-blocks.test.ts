/**
 * The skills and `docs/DEPLOYMENT.md` give multi-step command blocks that must stop at the first
 * failing step: a gate that fails and lets the next line print a success message can be reported
 * as green. `( set -euo pipefail … )` does not guarantee that. Bash ignores `set -e` inside a
 * subshell that itself runs where errexit is ignored (an `if` condition, the left side of
 * `&&`/`||`, after `!`), and some agent harnesses run every command in such a context (#240).
 * The blocks therefore run in a fresh shell: `bash -c "$(cat <<'EOF'` … `EOF` / `)"`.
 *
 * These tests pin that form for every fenced block that sets `set -euo pipefail`, and run each
 * block, verbatim, where `set -e` is ignored with a failing first step injected: nothing after
 * the failure may run and the caller must see a non-zero status. The run happens in an empty
 * temporary directory with a PATH that holds only `bash` and `cat`, so a block that regressed to
 * a form that keeps going cannot reach git, gh, pnpm or the network.
 */
import { describe, expect, it } from 'vitest';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, readFileSync, readdirSync, rmSync, symlinkSync, statSync } from 'node:fs';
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

const blocks = strictBlocks();

describe('strict command blocks in the skills and docs', () => {
    it('finds the blocks it guards', () => {
        // update-dependencies (5), review-pr (1), work-issue (1), DEPLOYMENT (2) when written.
        expect(blocks.length).toBeGreaterThanOrEqual(9);
    });

    it.each(blocks.map((b) => [b.where, b] as const))('%s runs in a fresh shell', (_where, b) => {
        const lines = b.body.replace(/\n$/, '').split('\n');
        const code = lines.filter((l) => !/^#/.test(l));
        // Column 0, so the heredoc terminator still matches when the raw file is copied verbatim.
        expect(b.indent).toBe('');
        expect(code[0]).toBe(`bash -c "$(cat <<'EOF'`);
        expect(code[1]).toBe('set -euo pipefail');
        expect(code.slice(-2)).toEqual(['EOF', ')"']);
        expect(code.slice(2, -2)).not.toContain('EOF');
    });

    it.each(blocks.map((b) => [b.where, b] as const))(
        '%s stops at a failing step where set -e is ignored',
        (_where, b) => {
            let src = b.body;
            for (const [from, to] of PLACEHOLDERS) src = src.split(from).join(to);
            const injected = src.replace(
                /^([ \t]*)set -euo pipefail[ \t]*$/m,
                '$1set -euo pipefail\n$1false\n$1echo SENTINEL-AFTER-FAILURE',
            );
            expect(injected).not.toBe(src);

            const sandbox = mkdtempSync(path.join(tmpdir(), 'ressim-strict-block-'));
            try {
                const bin = path.join(sandbox, 'bin');
                const work = path.join(sandbox, 'work');
                spawnSync('mkdir', ['-p', bin, work]);
                for (const tool of ['bash', 'cat']) {
                    const real = spawnSync('bash', ['-c', `command -v ${tool}`], { encoding: 'utf8' });
                    symlinkSync(real.stdout.trim(), path.join(bin, tool));
                }
                // The block is the left side of `||`, where bash ignores `set -e`.
                const r = spawnSync(
                    path.join(bin, 'bash'),
                    ['-c', 'set -e\n{ eval "$BLOCK"\n} || echo "caller saw status $?"'],
                    { cwd: work, env: { BLOCK: injected, PATH: bin }, encoding: 'utf8', timeout: 20_000 },
                );
                const out = `${r.stdout}${r.stderr}`;
                expect(out).not.toContain('SENTINEL-AFTER-FAILURE');
                expect(out).toContain('caller saw status 1');
            } finally {
                rmSync(sandbox, { recursive: true, force: true });
            }
        },
    );
});
