#!/usr/bin/env node
/**
 * Lists every major-version move between two versions of `pnpm-lock.yaml` and `Cargo.lock`.
 *
 * A patch or minor bump of a direct dependency can move a transitive one to a new major, which
 * `pnpm outdated` never shows (chart.js 4.6.2 moved @kurkle/color from 0.3 to 0.6). A `0.x`
 * version counts its minor and a `0.0.x` version its patch, as semver ranges do.
 *
 * Three kinds of line are printed:
 *   - `<lockfile>: <name> <old majors> -> <new majors>`: the set of majors installed changed. A
 *     package that was only added or removed shows here.
 *   - `<lockfile>: <dependent> needs <name> <old> -> <new>`: one dependent resolves a dependency
 *     to a different major. This catches a caller that moves from 1.x to 2.x while other callers
 *     keep both majors installed, which leaves the package set unchanged.
 *   - the same, ending `(ambiguous ...)`: several versions of a dependent on one major line were
 *     replaced at once and their dependency resolves to more than one major, so which version
 *     moved cannot be told. Check those by hand.
 * A dependent is matched by its exact lockfile identity first (pnpm snapshot key with its peer
 * suffix; Cargo name, version and source), so one version's move is never hidden by another
 * version's. A dependent whose exact identity changed (it was itself bumped) is matched by name
 * and major line. No output means no major moved. A lockfile that cannot be read is an error
 * (non-zero exit), never "no moves".
 *
 * Run: node scripts/dependency-major-moves.mjs --base <git-ref>
 *      node scripts/dependency-major-moves.mjs --pnpm <old> <new> [--cargo <old> <new>]
 */
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';

/** Major line of a version string: "6" for 6.0.4, "0.3" for 0.3.4, "0.0.7" for 0.0.7. */
function majorOf(version) {
    const m = /^(\d+)\.(\d+)\.(\d+)/.exec(version);
    if (!m) return null;
    if (m[1] !== '0') return m[1];
    if (m[2] !== '0') return `0.${m[2]}`;
    return `0.0.${m[3]}`;
}

function unquote(s) {
    return s.trim().replace(/^'(.*)'$/, '$1').replace(/^"(.*)"$/, '$1');
}

/** Splits a pnpm package key such as `@scope/x@1.2.3(peer@4.0.0)` into name and version. */
function splitKey(key) {
    const bare = unquote(key).replace(/\(.*$/, '');
    const at = bare.lastIndexOf('@');
    if (at <= 0) return null;
    return { name: bare.slice(0, at), version: bare.slice(at + 1) };
}

/** A pnpm dependency value: `1.2.3(peer)`, an alias `npm:x@1.2.3` or `x@1.2.3`, or `link:`. */
function majorOfValue(value) {
    const v = unquote(value).replace(/\(.*$/, '');
    const at = v.lastIndexOf('@');
    return majorOf(at > 0 ? v.slice(at + 1) : v);
}

function addTo(map, key, value) {
    if (!map.has(key)) map.set(key, new Set());
    map.get(key).add(value);
}

/**
 * A lockfile as `inventory` (package name -> majors installed) and `dependents` (exact identity
 * -> { group: "<name>@<major>", deps: dependency name -> majors it resolves to }).
 */
function newDependent(dependents, id, group) {
    const entry = { group, deps: new Map() };
    dependents.set(id, entry);
    return entry;
}

/** Reads a pnpm v9 lockfile: `packages:` for the inventory, `importers:` and `snapshots:` for dependents. */
function pnpmGraph(text) {
    const inventory = new Map();
    const dependents = new Map();
    let section = '';
    let current = null;
    let pendingDep = null;
    for (const line of text.split('\n')) {
        if (!line.trim()) continue;
        if (!line.startsWith(' ')) {
            section = line.trim();
            current = null;
            continue;
        }
        const indent = line.length - line.trimStart().length;
        const body = line.trim();
        if (indent === 2) {
            pendingDep = null;
            current = null;
            const key = unquote(body.replace(/:( \{\})?$/, ''));
            const k = section === 'importers:' ? null : splitKey(key);
            if (section === 'packages:') {
                const major = k && majorOf(k.version);
                if (major) addTo(inventory, k.name, major);
            } else if (section === 'snapshots:' && k) {
                current = newDependent(dependents, key, `${k.name}@${majorOf(k.version) ?? k.version}`);
            } else if (section === 'importers:') {
                current = newDependent(dependents, `importer ${key}`, `importer ${key}`);
            }
            continue;
        }
        if (!current) continue;
        if (indent === 6) {
            const colon = body.startsWith("'") ? body.indexOf("':") + 1 : body.indexOf(':');
            const name = unquote(body.slice(0, colon));
            const value = body.slice(colon + 1).trim();
            pendingDep = null;
            if (value) {
                const major = majorOfValue(value);
                if (major) addTo(current.deps, name, major);
            } else if (section === 'importers:') {
                pendingDep = name;
            }
        } else if (indent === 8 && pendingDep && body.startsWith('version:')) {
            const major = majorOfValue(body.slice('version:'.length));
            if (major) addTo(current.deps, pendingDep, major);
            pendingDep = null;
        }
    }
    return { inventory, dependents };
}

/**
 * Reads a Cargo.lock. Only `[[package]]` tables are installed packages; any other table header
 * (`[[patch.unused]]`, `[metadata]`) ends the record. An unversioned dependency entry names the
 * only version of that crate in the file.
 */
function cargoGraph(text) {
    const packages = [];
    let current = null;
    let inDeps = false;
    for (const raw of text.split('\n')) {
        const line = raw.trim();
        if (line.startsWith('[') && !inDeps) {
            current = line === '[[package]]' ? { name: '', version: '', source: '', deps: [] } : null;
            if (current) packages.push(current);
        } else if (!current) {
            continue;
        } else if (inDeps) {
            if (line === ']') inDeps = false;
            else if (line) current.deps.push(unquote(line.replace(/,$/, '')));
        } else if (line.startsWith('name = ')) {
            current.name = unquote(line.slice(7));
        } else if (line.startsWith('version = ')) {
            current.version = unquote(line.slice(10));
        } else if (line.startsWith('source = ')) {
            current.source = unquote(line.slice(9));
        } else if (line.startsWith('dependencies = [')) {
            inDeps = !line.endsWith(']');
            for (const d of line.slice(16).replace(/\]$/, '').split(',')) {
                if (d.trim()) current.deps.push(unquote(d));
            }
        }
    }
    const versions = new Map();
    for (const p of packages) {
        if (!versions.has(p.name)) versions.set(p.name, []);
        versions.get(p.name).push(p.version);
    }
    const inventory = new Map();
    for (const [name, list] of versions) {
        inventory.set(name, new Set(list.map(majorOf).filter(Boolean)));
    }
    const dependents = new Map();
    for (const p of packages) {
        const id = `${p.name}@${p.version}${p.source ? ` (${p.source})` : ''}`;
        const entry = newDependent(dependents, id, `${p.name}@${majorOf(p.version) ?? p.version}`);
        for (const dep of p.deps) {
            const [name, version] = dep.split(' ');
            const resolved = version ?? (versions.get(name) ?? [])[0];
            const major = resolved && majorOf(resolved);
            if (major) addTo(entry.deps, name, major);
        }
    }
    return { inventory, dependents };
}

const fmt = (set) => (set && set.size ? [...set].sort().join(',') : '(none)');

/** Majors each dependency resolves to, over several dependents. */
function unionDeps(entries) {
    const out = new Map();
    for (const e of entries) for (const [name, majors] of e.deps) for (const m of majors) addTo(out, name, m);
    return out;
}

/** Lines describing every major move between two graphs of the same lockfile. */
function majorMoves(label, before, after) {
    const out = [];
    const names = new Set([...before.inventory.keys(), ...after.inventory.keys()]);
    for (const name of [...names].sort()) {
        const a = before.inventory.get(name);
        const b = after.inventory.get(name);
        if (fmt(a) !== fmt(b)) out.push(`${label}: ${name} ${fmt(a)} -> ${fmt(b)}`);
    }
    // Same exact dependent on both sides: compare it with itself.
    const groups = new Map();
    for (const [id, entry] of before.dependents) {
        const other = after.dependents.get(id);
        if (other) {
            for (const [dep, a] of entry.deps) {
                const b = other.deps.get(dep);
                if (b && fmt(a) !== fmt(b)) out.push(`${label}: ${id} needs ${dep} ${fmt(a)} -> ${fmt(b)}`);
            }
        } else {
            if (!groups.has(entry.group)) groups.set(entry.group, { old: [], new: [] });
            groups.get(entry.group).old.push(entry);
        }
    }
    for (const [id, entry] of after.dependents) {
        if (before.dependents.has(id)) continue;
        if (!groups.has(entry.group)) groups.set(entry.group, { old: [], new: [] });
        groups.get(entry.group).new.push(entry);
    }
    // Dependents that were themselves bumped: pair them by name and major line.
    for (const group of [...groups.keys()].sort()) {
        const { old, new: added } = groups.get(group);
        if (!old.length || !added.length) continue;
        const a = unionDeps(old);
        const b = unionDeps(added);
        const ambiguous = old.length > 1 || added.length > 1;
        for (const dep of [...a.keys()].sort()) {
            const before = a.get(dep);
            const after = b.get(dep);
            if (!after) continue;
            if (fmt(before) !== fmt(after)) {
                out.push(`${label}: ${group} needs ${dep} ${fmt(before)} -> ${fmt(after)}`);
            } else if (ambiguous && before.size > 1) {
                out.push(
                    `${label}: ${group} needs ${dep} ${fmt(before)} -> ${fmt(after)} ` +
                        `(ambiguous: ${old.length} versions replaced by ${added.length}; check by hand)`,
                );
            }
        }
    }
    return out;
}

function gitShow(ref, file) {
    return execFileSync('git', ['show', `${ref}:${file}`], {
        encoding: 'utf8',
        maxBuffer: 256 * 1024 * 1024,
    });
}

function main(argv) {
    const pairs = [];
    for (let i = 0; i < argv.length; i++) {
        const arg = argv[i];
        if (arg === '--base' && argv[i + 1]) {
            const ref = argv[++i];
            const top = execFileSync('git', ['rev-parse', '--show-toplevel'], { encoding: 'utf8' }).trim();
            for (const [file, kind] of [['pnpm-lock.yaml', 'pnpm'], ['Cargo.lock', 'cargo']]) {
                pairs.push([file, kind, gitShow(ref, file), fs.readFileSync(path.join(top, file), 'utf8')]);
            }
        } else if ((arg === '--pnpm' || arg === '--cargo') && argv[i + 2]) {
            const kind = arg.slice(2);
            const [oldFile, newFile] = [argv[++i], argv[++i]];
            pairs.push([newFile, kind, fs.readFileSync(oldFile, 'utf8'), fs.readFileSync(newFile, 'utf8')]);
        } else {
            throw new Error(`usage: --base <ref> | --pnpm <old> <new> | --cargo <old> <new> (got ${arg})`);
        }
    }
    if (!pairs.length) throw new Error('usage: --base <ref> | --pnpm <old> <new> | --cargo <old> <new>');
    for (const [label, kind, oldText, newText] of pairs) {
        const graph = kind === 'pnpm' ? pnpmGraph : cargoGraph;
        for (const line of majorMoves(label, graph(oldText), graph(newText))) console.log(line);
    }
}

try {
    main(process.argv.slice(2));
} catch (error) {
    console.error(`dependency-major-moves: ${error instanceof Error ? error.message : error}`);
    process.exit(1);
}
