/**
 * `scripts/dependency-major-moves.mjs` is how a dependency refresh says which majors moved, and
 * "no output" is read as "no major moved". So the cases that matter are the silent ones: a
 * caller that moves to a new major while other callers keep both majors installed, a `0.x` minor
 * that semver treats as breaking, a direct dependency recorded under `importers:`, and a lockfile
 * that cannot be read, which must fail rather than print nothing.
 *
 * Each case runs the real script on lockfile fragments written to a throwaway directory.
 */
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const SCRIPT = fileURLToPath(new URL('./dependency-major-moves.mjs', import.meta.url));

let dir: string;

beforeEach(() => {
    dir = mkdtempSync(path.join(tmpdir(), 'ressim-major-moves-'));
});

afterEach(() => {
    rmSync(dir, { recursive: true, force: true });
});

function run(kind: 'pnpm' | 'cargo', before: string, after: string) {
    writeFileSync(path.join(dir, `old-${kind}`), before);
    writeFileSync(path.join(dir, `new-${kind}`), after);
    const r = spawnSync(process.execPath, [SCRIPT, `--${kind}`, `old-${kind}`, `new-${kind}`], {
        cwd: dir,
        encoding: 'utf8',
    });
    return { status: r.status, lines: r.stdout.split('\n').filter(Boolean), err: r.stderr };
}

/** A pnpm v9 lockfile from `name@version` packages and their `name: version` dependencies. */
function pnpmLock(importer: Record<string, string>, snapshots: Record<string, Record<string, string>>) {
    const lines = ["lockfileVersion: '9.0'", '', 'importers:', '', '  .:', '    dependencies:'];
    for (const [name, version] of Object.entries(importer)) {
        lines.push(`      ${name}:`, `        specifier: ${version}`, `        version: ${version}`);
    }
    lines.push('', 'packages:', '');
    for (const key of Object.keys(snapshots)) lines.push(`  '${key.replace(/\(.*$/, '')}':`, '    resolution: {}', '');
    lines.push('snapshots:', '');
    for (const [key, deps] of Object.entries(snapshots)) {
        const entries = Object.entries(deps);
        lines.push(`  '${key}':${entries.length ? '' : ' {}'}`);
        if (entries.length) lines.push('    dependencies:');
        for (const [name, version] of entries) lines.push(`      '${name}': ${version}`);
        lines.push('');
    }
    return lines.join('\n');
}

function cargoLock(packages: { name: string; version: string; deps?: string[] }[]) {
    const lines = ['version = 4', ''];
    for (const p of packages) {
        lines.push('[[package]]', `name = "${p.name}"`, `version = "${p.version}"`);
        if (p.deps?.length) {
            lines.push('dependencies = [', ...p.deps.map((d) => ` "${d}",`), ']');
        }
        lines.push('');
    }
    return lines.join('\n');
}

describe('pnpm-lock.yaml', () => {
    it('reports a caller that moves major while both majors stay installed', () => {
        const before = pnpmLock({}, {
            'a@1.0.0': { color: '1.4.0' },
            'b@1.0.0': { color: '2.0.0' },
            'color@1.4.0': {},
            'color@2.0.0': {},
        });
        const after = pnpmLock({}, {
            'a@1.1.0': { color: '2.0.0' },
            'b@1.0.0': { color: '2.0.0' },
            'd@1.0.0': { color: '1.4.0' },
            'color@1.4.0': {},
            'color@2.0.0': {},
        });
        const { status, lines } = run('pnpm', before, after);
        expect(status).toBe(0);
        expect(lines).toContain('new-pnpm: a@1 needs color 1 -> 2');
        expect(lines.some((l) => /: color \S+ -> /.test(l))).toBe(false);
    });

    it('counts a 0.x minor and a 0.0.x patch as a major, and nothing else', () => {
        const before = pnpmLock({}, {
            'chart.js@4.6.1': { '@kurkle/color': '0.3.4' },
            '@kurkle/color@0.3.4': {},
            'tiny@0.0.3': {},
            'minor@1.2.0': {},
            'patch0@0.4.1': {},
        });
        const after = pnpmLock({}, {
            'chart.js@4.6.2': { '@kurkle/color': '0.6.6' },
            '@kurkle/color@0.6.6': {},
            'tiny@0.0.4': {},
            'minor@1.9.0': {},
            'patch0@0.4.7': {},
        });
        const { lines } = run('pnpm', before, after);
        expect(lines).toEqual([
            'new-pnpm: @kurkle/color 0.3 -> 0.6',
            'new-pnpm: tiny 0.0.3 -> 0.0.4',
            'new-pnpm: chart.js@4 needs @kurkle/color 0.3 -> 0.6',
        ]);
    });

    it('reads direct dependencies from importers, through peer suffixes and npm aliases', () => {
        const before = pnpmLock({ vite: '7.1.0(@types/node@26.6.6)', shim: 'npm:real@1.0.0' }, {
            'vite@7.1.0(@types/node@26.6.6)': {},
            'real@1.0.0': {},
        });
        const after = pnpmLock({ vite: '8.4.1(@types/node@26.6.11)', shim: 'npm:real@2.0.0' }, {
            'vite@8.4.1(@types/node@26.6.11)': {},
            'real@1.0.0': {},
            'real@2.0.0': {},
        });
        const { lines } = run('pnpm', before, after);
        expect(lines).toContain('new-pnpm: importer . needs vite 7 -> 8');
        expect(lines).toContain('new-pnpm: importer . needs real 1 -> 2');
    });

    it('prints nothing when no major moved', () => {
        const lock = pnpmLock({ svelte: '5.59.1' }, { 'svelte@5.59.1': { devalue: '5.9.4' }, 'devalue@5.9.4': {} });
        const bumped = pnpmLock({ svelte: '5.60.2' }, { 'svelte@5.60.2': { devalue: '5.9.9' }, 'devalue@5.9.9': {} });
        expect(run('pnpm', lock, bumped)).toEqual({ status: 0, lines: [], err: '' });
    });

    it('keeps each snapshot of a dependent separate when several share a major line', () => {
        // wrapper 1.0 moves from color 1 to 2; 1.1 and 1.2 keep 2 and 1, so the union over the
        // three versions is {1,2} on both sides.
        const lock = (color: string) =>
            pnpmLock({}, {
                'wrapper@1.0.0': { color },
                'wrapper@1.1.0': { color: '2.0.0' },
                'wrapper@1.2.0': { color: '1.0.0' },
                'color@1.0.0': {},
                'color@2.0.0': {},
            });
        expect(run('pnpm', lock('1.0.0'), lock('2.0.0')).lines).toEqual([
            'new-pnpm: wrapper@1.0.0 needs color 1 -> 2',
        ]);
    });

    it('flags an ambiguous replacement instead of printing nothing', () => {
        // Two versions of wrapper on one major line are both replaced, and color resolves to
        // both majors on each side: which version moved cannot be told from the lockfile.
        const before = pnpmLock({}, {
            'wrapper@1.0.0': { color: '1.0.0' },
            'wrapper@1.1.0': { color: '2.0.0' },
            'color@1.0.0': {},
            'color@2.0.0': {},
        });
        const after = pnpmLock({}, {
            'wrapper@1.0.1': { color: '2.0.0' },
            'wrapper@1.1.1': { color: '1.0.0' },
            'color@1.0.0': {},
            'color@2.0.0': {},
        });
        const { lines } = run('pnpm', before, after);
        expect(lines).toEqual([
            'new-pnpm: wrapper@1 needs color 1,2 -> 1,2 (ambiguous: 2 versions replaced by 2; check by hand)',
        ]);
    });

    /** Root `.` depends on `wrapper` (and `w2`, an alias of wrapper); `tools` keeps every wrapper installed. */
    function rootLock(rootDeps: Record<string, string>, toolsDeps: Record<string, string>) {
        const importer = (deps: Record<string, string>) =>
            Object.entries(deps).flatMap(([n, v]) => [`      ${n}:`, `        specifier: '*'`, `        version: ${v}`]);
        return [
            "lockfileVersion: '9.0'", '', 'importers:', '',
            '  .:', '    dependencies:', ...importer(rootDeps), '',
            '  tools:', '    dependencies:', ...importer(toolsDeps), '',
            'packages:', '',
            ...['wrapper@1.0.0', 'wrapper@1.1.0', 'wrapper@1.2.0', 'color@1.0.0', 'color@2.0.0'].flatMap((k) => [
                `  ${k}:`, '    resolution: {}', '',
            ]),
            'snapshots:', '',
            '  wrapper@1.0.0:', '    dependencies:', '      color: 1.0.0', '',
            '  wrapper@1.1.0:', '    dependencies:', '      color: 2.0.0', '',
            '  wrapper@1.2.0:', '    dependencies:', '      color: 2.0.0', '',
            '  color@1.0.0: {}', '', '  color@2.0.0: {}', '',
        ].join('\n');
    }

    it('reports a root that switches to another installed version of a dependency', () => {
        // The root moves from wrapper 1.0 to 1.1, both kept installed by `tools`: every package
        // entry is unchanged, but the root now reaches color 2.
        const tools = { a: 'wrapper@1.0.0', b: 'wrapper@1.1.0' };
        const { status, lines } = run('pnpm', rootLock({ wrapper: '1.0.0' }, tools), rootLock({ wrapper: '1.1.0' }, tools));
        expect(status).toBe(0);
        expect(lines).toEqual(['new-pnpm: importer . reaches wrapper@1 needs color 1 -> 2']);
    });

    it('reports a root that swaps which installed version each of its names resolves to', () => {
        // The same versions stay reachable from the root, so only the switch itself shows it.
        const tools = { a: 'wrapper@1.0.0', b: 'wrapper@1.1.0' };
        const { lines } = run(
            'pnpm',
            rootLock({ wrapper: '1.0.0', w2: 'wrapper@1.1.0' }, tools),
            rootLock({ wrapper: '1.1.0', w2: 'wrapper@1.0.0' }, tools),
        );
        expect(lines).toEqual([
            'new-pnpm: importer . switches w2 wrapper@1.1.0 -> wrapper@1.0.0, so wrapper@1 needs color 2 -> 1',
            'new-pnpm: importer . switches wrapper wrapper@1.0.0 -> wrapper@1.1.0, so wrapper@1 needs color 1 -> 2',
        ]);
    });

    it('flags a reached dependent line whose versions changed while it spans two majors', () => {
        const tools = { a: 'wrapper@1.0.0', b: 'wrapper@1.1.0', c: 'wrapper@1.2.0' };
        const { lines } = run(
            'pnpm',
            rootLock({ wrapper: '1.0.0', w2: 'wrapper@1.1.0' }, tools),
            rootLock({ wrapper: '1.0.0', w2: 'wrapper@1.2.0' }, tools),
        );
        expect(lines).toEqual([
            'new-pnpm: importer . reaches wrapper@1 needs color 1,2 -> 1,2 (ambiguous: other versions of the dependent; check by hand)',
        ]);
    });

    /** A pnpm v9 lockfile from importers and snapshots, each `{ name: version }`; every snapshot is installed. */
    function lockYaml(importers: Record<string, Record<string, string>>, snapshots: Record<string, Record<string, string>>) {
        const lines = ["lockfileVersion: '9.0'", '', 'importers:', ''];
        for (const [path, deps] of Object.entries(importers)) {
            lines.push(`  ${path}:`, '    dependencies:');
            for (const [n, v] of Object.entries(deps)) lines.push(`      ${n}:`, `        specifier: '*'`, `        version: ${v}`);
            lines.push('');
        }
        lines.push('packages:', '');
        for (const key of Object.keys(snapshots)) lines.push(`  ${key}:`, '    resolution: {}', '');
        lines.push('snapshots:', '');
        for (const [key, deps] of Object.entries(snapshots)) {
            const entries = Object.entries(deps);
            lines.push(`  ${key}:${entries.length ? '' : ' {}'}`);
            if (entries.length) lines.push('    dependencies:', ...entries.map(([n, v]) => `      ${n}: ${v}`));
            lines.push('');
        }
        return lines.join('\n');
    }

    it('reports a root whose switch reaches the other major through a different package', () => {
        // wrapper 1.0 uses color 1 directly; 1.1 reaches color 2 through an adapter. No color
        // edge is shared between the two, and every snapshot stays installed for `tools`.
        const snapshots = {
            'wrapper@1.0.0': { color: '1.0.0' },
            'wrapper@1.1.0': { adapter: '1.0.0' },
            'adapter@1.0.0': { color: '2.0.0' },
            'color@1.0.0': {},
            'color@2.0.0': {},
        };
        const tools = { a: 'wrapper@1.0.0', b: 'wrapper@1.1.0' };
        const { lines } = run(
            'pnpm',
            lockYaml({ '.': { wrapper: '1.0.0' }, tools }, snapshots),
            lockYaml({ '.': { wrapper: '1.1.0' }, tools }, snapshots),
        );
        expect(lines).toEqual(['new-pnpm: importer . reaches color 1 -> 2']);
    });

    /**
     * p 1.0 reaches x 1 through `a` and x 2 through `c > a`; p 1.1 swaps them. Every set stays
     * equal. With `alias`, `a` imports x under the npm alias `xa`.
     */
    function swapLock(p: string, alias = false) {
        const x = (version: string): Record<string, string> => (alias ? { xa: `x@${version}` } : { x: version });
        return lockYaml(
            { '.': { p }, tools: { p0: 'p@1.0.0', p1: 'p@1.1.0' } },
            {
                'p@1.0.0': { a: '1.0.0', c: '1.0.0' },
                'p@1.1.0': { a: '1.1.0', c: '1.1.0' },
                'c@1.0.0': { a: '1.1.0' },
                'c@1.1.0': { a: '1.0.0' },
                'a@1.0.0': x('1.0.0'),
                'a@1.1.0': x('2.0.0'),
                'x@1.0.0': {},
                'x@2.0.0': {},
            },
        );
    }

    it('compares every path to a package installed at several majors, which no set comparison can fool', () => {
        expect(run('pnpm', swapLock('1.0.0'), swapLock('1.1.0')).lines).toEqual([
            'new-pnpm: path importer . > p > a > x 1 -> 2',
            'new-pnpm: path importer . > p > c > a > x 2 -> 1',
        ]);
    });

    it('follows a path whose last step is an npm alias to the package it resolves to', () => {
        expect(run('pnpm', swapLock('1.0.0', true), swapLock('1.1.0', true)).lines).toEqual([
            'new-pnpm: path importer . > p > a > xa (x) 1 -> 2',
            'new-pnpm: path importer . > p > c > a > xa (x) 2 -> 1',
        ]);
    });

    it('prints what it cannot compare: a dependency without a semver version, a resolution naming no entry', () => {
        const before = lockYaml({ '.': { lib: '1.0.0', gitdep: 'https://codeload.github.com/o/r/tar.gz/abc' } }, {
            'lib@1.0.0': {},
        });
        const after = lockYaml({ '.': { lib: '1.0.0', gitdep: 'https://codeload.github.com/o/r/tar.gz/abc' } }, {
            'lib@1.0.0': { gone: '3.0.0' },
        });
        expect(run('pnpm', before, after).lines).toEqual([
            'new-pnpm: not compared: no lockfile entry (new): importer . > gitdep -> gitdep@https://codeload.github.com/o/r/tar.gz/abc',
            'new-pnpm: not compared: no lockfile entry (new): lib@1.0.0 > gone -> gone@3.0.0',
            'new-pnpm: not compared: no lockfile entry (old): importer . > gitdep -> gitdep@https://codeload.github.com/o/r/tar.gz/abc',
            'new-pnpm: not compared: no semver version (new): gitdep: https://codeload.github.com/o/r/tar.gz/abc',
            'new-pnpm: not compared: no semver version (old): gitdep: https://codeload.github.com/o/r/tar.gz/abc',
        ]);
    });

    it('asks for a hand check, never prints nothing, when the path comparison is too large', () => {
        writeFileSync(path.join(dir, 'old-pnpm'), swapLock('1.0.0'));
        writeFileSync(path.join(dir, 'new-pnpm'), swapLock('1.1.0'));
        const r = spawnSync(process.execPath, [SCRIPT, '--pnpm', 'old-pnpm', 'new-pnpm'], {
            cwd: dir,
            encoding: 'utf8',
            env: { ...process.env, DEPENDENCY_PATH_STEP_LIMIT: '3' },
        });
        expect(r.status).toBe(0);
        expect(r.stdout.trim()).toBe(
            'new-pnpm: check by hand: too many dependency paths to compare (over 3 steps); ' +
                'compare `pnpm why -r` or `cargo tree -i` on both sides for x',
        );
    });

    it('keeps the package manager document of a pnpm 12 lockfile apart from the project', () => {
        const lock = (svelte: string, devalue: string) =>
            [
                '---', "lockfileVersion: '9.0'", '', 'importers:', '',
                '  .:', '    packageManagerDependencies:', '      pnpm:', '        specifier: 12.26.0', '        version: 12.26.0', '',
                'packages:', '', '  pnpm@12.26.0:', '    resolution: {}', '',
                'snapshots:', '', '  pnpm@12.26.0: {}', '',
                '---', "lockfileVersion: '9.0'", '', 'importers:', '',
                '  .:', '    devDependencies:', '      svelte:', `        specifier: ${svelte}`,
                `        version: ${svelte}(@typescript-eslint/types@8.74.0)`, '',
                'packages:', '', `  svelte@${svelte}:`, '    resolution: {}', '', `  devalue@${devalue}:`, '    resolution: {}', '',
                'snapshots:', '',
                `  svelte@${svelte}(@typescript-eslint/types@8.74.0):`,
                '    dependencies:', `      devalue: ${devalue}`,
                '    transitivePeerDependencies:', '      - supports-color', '',
                `  devalue@${devalue}: {}`, '',
            ].join('\n');
        const { lines } = run('pnpm', lock('5.59.1', '5.9.4'), lock('5.60.2', '6.0.4'));
        // The peer suffix carries an `@` and must still name the svelte snapshot, or the root
        // would not reach devalue.
        expect(lines).toEqual([
            'new-pnpm: devalue 5 -> 6',
            'new-pnpm: svelte@5 needs devalue 5 -> 6',
            'new-pnpm: importer . reaches svelte@5 needs devalue 5 -> 6',
        ]);
    });
});

describe('Cargo.lock', () => {
    it('reports a crate that moves major while both majors stay in the lockfile', () => {
        const before = cargoLock([
            { name: 'engine', version: '0.1.0', deps: ['rand 0.8.5', 'other'] },
            { name: 'other', version: '1.0.0', deps: ['rand 0.9.1'] },
            { name: 'rand', version: '0.8.5' },
            { name: 'rand', version: '0.9.1' },
        ]);
        const after = cargoLock([
            { name: 'engine', version: '0.1.0', deps: ['rand 0.9.2', 'other'] },
            { name: 'other', version: '1.0.0', deps: ['rand 0.9.2'] },
            { name: 'tool', version: '1.0.0', deps: ['rand 0.8.5'] },
            { name: 'rand', version: '0.8.5' },
            { name: 'rand', version: '0.9.2' },
        ]);
        const { status, lines } = run('cargo', before, after);
        expect(status).toBe(0);
        // rand keeps both majors installed, so only the caller's own line shows the move; the
        // added crate is listed as added.
        expect(lines).toEqual(['new-cargo: tool (none) -> 1', 'new-cargo: engine@0.1.0 needs rand 0.8 -> 0.9']);
    });

    it('resolves an unversioned dependency entry to the only version present', () => {
        const before = cargoLock([{ name: 'app', version: '1.0.0', deps: ['faer'] }, { name: 'faer', version: '0.24.4' }]);
        const after = cargoLock([{ name: 'app', version: '1.0.0', deps: ['faer'] }, { name: 'faer', version: '0.25.0' }]);
        expect(run('cargo', before, after).lines).toEqual([
            'new-cargo: faer 0.24 -> 0.25',
            'new-cargo: app@1.0.0 needs faer 0.24 -> 0.25',
        ]);
    });

    it('does not let a trailing [[patch.unused]] table overwrite the last package', () => {
        const lock = (lib: string) =>
            cargoLock([{ name: 'app', version: '0.1.0', deps: ['lib'] }, { name: 'lib', version: lib }]) +
            '\n[[patch.unused]]\nname = "other"\nversion = "3.0.0"\n';
        const { status, lines } = run('cargo', lock('1.0.0'), lock('2.0.0'));
        expect(status).toBe(0);
        expect(lines).toEqual(['new-cargo: lib 1 -> 2', 'new-cargo: app@0.1.0 needs lib 1 -> 2']);
    });

    it('prints a dependency entry that names no package in the lockfile', () => {
        const registry = 'registry+https://github.com/rust-lang/crates.io-index';
        const lock = (dep: string) =>
            cargoLock([{ name: 'app', version: '1.0.0', deps: [dep] }, { name: 'lib', version: '2.0.0' }]);
        expect(run('cargo', lock('lib 2.0.0'), lock('lib 2.1.0')).lines).toEqual([
            'new-cargo: not compared: no lockfile entry (new): app@1.0.0 > lib -> lib@2.1.0',
        ]);
        expect(run('cargo', lock('lib 2.0.0'), lock(`lib 2.0.0 (${registry})`)).lines).toEqual([
            `new-cargo: not compared: no lockfile entry (new): app@1.0.0 > lib -> lib@2.0.0 (${registry})`,
        ]);
    });

    it('reports a workspace crate that switches to another installed version of a dependency', () => {
        const registry = 'registry+https://github.com/rust-lang/crates.io-index';
        const lock = (wrapper: string) =>
            cargoLock([{ name: 'app', version: '0.1.0', deps: [`wrapper ${wrapper}`] }]) +
            [
                ['t1', '1.0.0', ['wrapper 1.0.0']],
                ['t2', '1.0.0', ['wrapper 1.1.0']],
                ['wrapper', '1.0.0', ['color 1.0.0']],
                ['wrapper', '1.1.0', ['color 2.0.0']],
                ['color', '1.0.0', []],
                ['color', '2.0.0', []],
            ]
                .map(([name, version, deps]) =>
                    [
                        '[[package]]', `name = "${name}"`, `version = "${version}"`, `source = "${registry}"`,
                        ...((deps as string[]).length ? ['dependencies = [', ...(deps as string[]).map((d) => ` "${d}",`), ']'] : []),
                        '',
                    ].join('\n'),
                )
                .join('\n');
        const { status, lines } = run('cargo', lock('1.0.0'), lock('1.1.0'));
        expect(status).toBe(0);
        expect(lines).toEqual(['new-cargo: app@0.1.0 reaches wrapper@1 needs color 1 -> 2']);
    });
});

it('fails, printing nothing on stdout, when a lockfile cannot be read', () => {
    const r = spawnSync(process.execPath, [SCRIPT, '--pnpm', path.join(dir, 'missing'), path.join(dir, 'missing')], {
        encoding: 'utf8',
    });
    expect(r.status).not.toBe(0);
    expect(r.stdout).toBe('');
});

it('fails on a git ref that does not exist instead of reporting no moves', () => {
    const r = spawnSync(process.execPath, [SCRIPT, '--base', 'refs/heads/no-such-branch-for-this-test'], {
        encoding: 'utf8',
        cwd: path.dirname(SCRIPT),
    });
    expect(r.status).not.toBe(0);
    expect(r.stdout).toBe('');
});
