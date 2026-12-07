#!/usr/bin/env node
/**
 * Lists every major-version move between two versions of `pnpm-lock.yaml` and `Cargo.lock`.
 *
 * A patch or minor bump of a direct dependency can move a transitive one to a new major, which
 * `pnpm outdated` never shows (chart.js 4.6.2 moved @kurkle/color from 0.3 to 0.6). A `0.x`
 * version counts its minor and a `0.0.x` version its patch, as semver ranges do.
 *
 * Every line starts with the lockfile. The kinds:
 *   - `<name> <old majors> -> <new majors>`: the majors a package is installed at changed. A
 *     package that was only added or removed shows here.
 *   - `<dependent> needs <name> <old> -> <new>`: one dependent resolves a dependency to a
 *     different major. This catches a caller that moves from 1.x to 2.x while other callers keep
 *     both majors installed, which leaves the package list unchanged. A dependent is matched by
 *     its exact identity first (pnpm snapshot key with its peer suffix; Cargo name, version and
 *     source), so one version's move is never hidden by another's. One that was itself bumped is
 *     matched by name and major line.
 *   - `<root> reaches <dependent> needs <name> <old> -> <new>`: what one workspace root (a pnpm
 *     importer, a Cargo crate without a source) can reach changed major. A root that moves from
 *     wrapper 1.0 to 1.1, both already installed for other callers, gets whatever 1.1 depends on.
 *   - `<dependent> switches <name> <old> -> <new>, so ...`: a dependent now resolves a name to a
 *     different installed version that reaches different majors, though both versions stay
 *     installed and reachable. Printed only for moves no line above reports.
 *   - any of these ending `(ambiguous ...)`: several versions of one dependent line resolve a
 *     dependency to more than one major on both sides, and the versions behind them changed, so
 *     majors alone cannot say whether one moved. Check those by hand.
 *   - `path <root> > a > b > <name> <old> -> <new>`: the complete check, for a package installed
 *     at the same several majors on both sides and not named above. Every name path from every
 *     root to it is compared with the major it ends at; `(none)` means the path is new or gone.
 *   - `check by hand: ...`: the path comparison would take too long; compare by hand.
 *   - `not compared: ...`: a dependency without a semver version (git, tarball, `file:`), or a
 *     resolution that names no entry in the lockfile, which means the parser misread it.
 *
 * The lines above `path` explain most moves briefly, but they compare sets and a symmetric
 * change can fool them; the path comparison closes that gap. A path is labelled with the names
 * dependents import, and an alias also names its package (`xa (x)`), which is what is matched.
 *
 * What no output means, and no more: among dependencies the script read (each with a semver
 * version and resolving to an entry in the lockfile; anything else is printed as `not
 * compared`), every package is installed at the same majors on both sides, and every name path
 * from a root to a package installed at several majors ends at the same major. A package
 * installed at one and the same major cannot have moved for anyone. This rests on the parser
 * reading the pnpm v9 and Cargo formats correctly. A format change that made it skip a whole
 * dependency without leaving a dangling resolution would not show, which is what the tests pin
 * and why a reviewer still skims the lockfile diff. A lockfile that cannot be read is an error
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

/** The snapshot (or, for `link:`, the importer) a pnpm dependency value resolves to. */
/** The package a pnpm dependency resolves to: the alias target for `xa: x@1.2.3`, else its own name. */
function pnpmPackageName(name, value) {
    const head = unquote(value).replace(/^npm:/, '').replace(/\(.*$/, '');
    const at = head.lastIndexOf('@');
    return at > 0 ? head.slice(0, at) : name;
}

function pnpmTarget(name, value, importerPath) {
    const v = unquote(value);
    if (v.startsWith('link:')) {
        return importerPath === null ? null : `importer ${path.posix.normalize(path.posix.join(importerPath, v.slice(5)))}`;
    }
    const bare = v.replace(/^npm:/, '');
    // An alias (`real@1.2.3`) names its package; a peer suffix `(...@...)` does not count.
    return bare.replace(/\(.*$/, '').lastIndexOf('@') > 0 ? bare : `${name}@${bare}`;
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
    const entry = { group, deps: new Map(), targets: [] };
    dependents.set(id, entry);
    return entry;
}

/**
 * Reads a pnpm v9 lockfile: `packages:` for the inventory, `importers:` and `snapshots:` for
 * dependents. pnpm 12 writes the package manager's own lockfile as an earlier YAML document in
 * the same file; its ids are prefixed with its document number so its importer `.` is not merged
 * with the project's.
 */
function pnpmGraph(text) {
    const inventory = new Map();
    const dependents = new Map();
    const roots = [];
    const unparsed = new Set();
    let section = '';
    let current = null;
    let importerPath = null;
    let pendingDep = null;
    let inDepGroup = false;
    const lines = text.split('\n');
    const lastDocument = lines.filter((l) => l === '---').length - 1;
    let document = lines[0] === '---' ? -1 : 0;
    let prefix = '';
    const link = (name, value) => {
        const target = pnpmTarget(name, value, importerPath);
        if (target) current.targets.push([name, prefix + target]);
    };
    for (const line of lines) {
        if (!line.trim()) continue;
        if (line === '---') {
            document += 1;
            prefix = document < lastDocument ? `[document ${document + 1}] ` : '';
            section = '';
            current = null;
            continue;
        }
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
                importerPath = null;
                current = newDependent(dependents, prefix + key, `${k.name}@${majorOf(k.version) ?? k.version}`);
            } else if (section === 'importers:') {
                importerPath = key;
                current = newDependent(dependents, `${prefix}importer ${key}`, `${prefix}importer ${key}`);
                roots.push(`${prefix}importer ${key}`);
            }
            continue;
        }
        if (!current) continue;
        if (indent === 4) {
            // Not `transitivePeerDependencies:` (a list of names) or `resolution:` and the like.
            inDepGroup = /^(dependencies|devDependencies|optionalDependencies|packageManagerDependencies):$/.test(body);
            pendingDep = null;
            continue;
        }
        if (!inDepGroup) continue;
        if (indent === 6) {
            const colon = body.startsWith("'") ? body.indexOf("':") + 1 : body.indexOf(':');
            const name = unquote(body.slice(0, colon));
            const value = body.slice(colon + 1).trim();
            pendingDep = null;
            if (value) {
                // Keyed by the package, not the name it is imported under, so an alias is compared
                // with every other route to the same package.
                const major = majorOfValue(value);
                if (major) addTo(current.deps, pnpmPackageName(name, value), major);
                else if (!unquote(value).startsWith('link:')) unparsed.add(`${name}: ${unquote(value)}`);
                link(name, value);
            } else if (section === 'importers:') {
                pendingDep = name;
            }
        } else if (indent === 8 && pendingDep && body.startsWith('version:')) {
            const major = majorOfValue(body.slice('version:'.length));
            if (major) addTo(current.deps, pnpmPackageName(pendingDep, body.slice('version:'.length)), major);
            else if (!unquote(body.slice('version:'.length)).startsWith('link:')) {
                unparsed.add(`${pendingDep}: ${unquote(body.slice('version:'.length))}`);
            }
            link(pendingDep, body.slice('version:'.length));
            pendingDep = null;
        }
    }
    return { inventory, dependents, roots, unparsed };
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
    const idOf = (p) => `${p.name}@${p.version}${p.source ? ` (${p.source})` : ''}`;
    const byNameVersion = new Map();
    for (const p of packages) {
        const key = `${p.name} ${p.version}`;
        if (!byNameVersion.has(key)) byNameVersion.set(key, []);
        byNameVersion.get(key).push(p);
    }
    const dependents = new Map();
    const roots = [];
    const unparsed = new Set();
    for (const p of packages) {
        const id = idOf(p);
        const entry = newDependent(dependents, id, `${p.name}@${majorOf(p.version) ?? p.version}`);
        if (!p.source) roots.push(id);
        for (const dep of p.deps) {
            // "name", "name version" or "name version (source)"
            const m = /^(\S+)(?: (\S+))?(?: \((.*)\))?$/.exec(dep);
            if (!m) continue;
            const [, name, version, source] = m;
            const resolved = version ?? (versions.get(name) ?? [])[0];
            const major = resolved && majorOf(resolved);
            if (major) addTo(entry.deps, name, major);
            else unparsed.add(`${name}: ${resolved ?? '(no version)'}`);
            // An entry that names no package in the lockfile (a missing version or a source no
            // package has) keeps its edge under the id it asked for, so the `not compared`
            // check below reports it instead of the edge vanishing.
            const candidates = byNameVersion.get(`${name} ${resolved}`) ?? [];
            const target = candidates.find((c) => !source || c.source === source);
            entry.targets.push([
                name,
                target ? idOf(target) : `${name}@${resolved ?? '(no version)'}${source ? ` (${source})` : ''}`,
            ]);
        }
    }
    return { inventory, dependents, roots, unparsed };
}

const fmt = (set) => (set && set.size ? [...set].sort().join(',') : '(none)');

/** Majors each dependency resolves to, over several dependents. */
function unionDeps(entries) {
    const out = new Map();
    for (const e of entries) for (const [name, majors] of e.deps) for (const m of majors) addTo(out, name, m);
    return out;
}

/** Exact dependents a dependent resolves each name to. */
function targetsByName(entry) {
    const out = new Map();
    for (const [name, t] of entry.targets) addTo(out, name, t);
    return out;
}

/**
 * Over every dependent one root can reach: `<dependent line> needs <name>` -> majors, the same
 * key -> the exact dependents behind it, and each package name below the root -> its majors.
 */
function reach(graph, root) {
    const out = new Map();
    const via = new Map();
    const names = new Map();
    const seen = new Set([root]);
    const stack = [root];
    while (stack.length) {
        const id = stack.pop();
        const entry = graph.dependents.get(id);
        if (!entry) continue;
        for (const [dep, majors] of entry.deps) {
            for (const m of majors) {
                addTo(out, `${entry.group} needs ${dep}`, m);
                addTo(names, dep, m);
            }
            addTo(via, `${entry.group} needs ${dep}`, id);
        }
        for (const [, t] of entry.targets) {
            if (!seen.has(t)) {
                seen.add(t);
                stack.push(t);
            }
        }
    }
    return { majors: out, via, names };
}

/**
 * Steps after which path enumeration gives up and asks for a hand check. This repository's
 * lockfiles take about 2,300 (pnpm) and 5,000 (Cargo). DEPENDENCY_PATH_STEP_LIMIT overrides it
 * for tests.
 */
const PATH_STEP_LIMIT = Number(process.env.DEPENDENCY_PATH_STEP_LIMIT) || 5_000_000;

/**
 * Every name path from every root to a package in `wanted` (`importer . > a > b > X`) -> the
 * majors it ends at. A path never revisits a package version. Null when the walk exceeds
 * PATH_STEP_LIMIT steps.
 */
function namePaths(graph, wanted) {
    const out = new Map();
    let steps = 0;
    const walk = (id, chain, onPath) => {
        const entry = graph.dependents.get(id);
        if (!entry) return true;
        for (const [name, target] of entry.targets) {
            if (onPath.has(target)) continue;
            if (++steps > PATH_STEP_LIMIT) return false;
            // Match the package the name resolves to, so an alias (`xa: x@1.2.3`) counts as x;
            // the label keeps both (`xa (x)`).
            const reached = graph.dependents.get(target);
            const at = reached && !reached.group.startsWith('importer ') ? reached.group.lastIndexOf('@') : -1;
            const pkg = at > 0 ? reached.group.slice(0, at) : name;
            const next = `${chain} > ${pkg === name ? name : `${name} (${pkg})`}`;
            if (at > 0 && wanted.has(pkg)) addTo(out, next, reached.group.slice(at + 1));
            onPath.add(target);
            const ok = walk(target, next, onPath);
            onPath.delete(target);
            if (!ok) return false;
        }
        return true;
    };
    for (const root of graph.roots) if (!walk(root, root, new Set([root]))) return null;
    return out;
}

/** Lines describing every major move between two graphs of the same lockfile. */
function majorMoves(label, before, after) {
    const out = [];
    const reported = new Set();
    const reportedNames = new Set();
    const report = (line, depName) => {
        out.push(`${label}: ${line}`);
        reportedNames.add(depName);
    };
    const names = new Set([...before.inventory.keys(), ...after.inventory.keys()]);
    for (const name of [...names].sort()) {
        const a = before.inventory.get(name);
        const b = after.inventory.get(name);
        if (fmt(a) !== fmt(b)) report(`${name} ${fmt(a)} -> ${fmt(b)}`, name);
    }
    // Same exact dependent on both sides: compare it with itself.
    const groups = new Map();
    for (const [id, entry] of before.dependents) {
        const other = after.dependents.get(id);
        if (other) {
            for (const [dep, a] of entry.deps) {
                const b = other.deps.get(dep);
                if (b && fmt(a) !== fmt(b)) {
                    report(`${id} needs ${dep} ${fmt(a)} -> ${fmt(b)}`, dep);
                    reported.add(`${entry.group} needs ${dep}`);
                }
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
                report(`${group} needs ${dep} ${fmt(before)} -> ${fmt(after)}`, dep);
                reported.add(`${group} needs ${dep}`);
            } else if (ambiguous && before.size > 1) {
                report(
                    `${group} needs ${dep} ${fmt(before)} -> ${fmt(after)} ` +
                        `(ambiguous: ${old.length} versions replaced by ${added.length}; check by hand)`,
                    dep,
                );
            }
        }
    }
    // What each workspace root reaches. Its own direct dependencies are compared above.
    for (const root of [...before.roots].sort()) {
        if (!after.roots.includes(root)) continue;
        const a = reach(before, root);
        const b = reach(after, root);
        const own = `${before.dependents.get(root)?.group} needs `;
        for (const key of [...a.majors.keys()].sort()) {
            if (key.startsWith(own) || !b.majors.has(key)) continue;
            const from = fmt(a.majors.get(key));
            const to = fmt(b.majors.get(key));
            const dep = key.slice(key.indexOf(' needs ') + 7);
            if (from !== to) {
                report(`${root} reaches ${key} ${from} -> ${to}`, dep);
                reported.add(key);
            } else if (a.majors.get(key).size > 1 && fmt(a.via.get(key)) !== fmt(b.via.get(key))) {
                // Both majors before and after, through different versions: which one moved
                // cannot be told from majors alone.
                report(`${root} reaches ${key} ${from} -> ${to} (ambiguous: other versions of the dependent; check by hand)`, dep);
                reported.add(key);
            }
        }
        // By package name, whatever path reaches it: a root whose new path to color runs through
        // an adapter has no dependent line in common with the old path.
        for (const name of [...a.names.keys()].sort()) {
            if (reportedNames.has(name) || !b.names.has(name)) continue;
            const from = fmt(a.names.get(name));
            const to = fmt(b.names.get(name));
            if (from !== to) report(`${root} reaches ${name} ${from} -> ${to}`, name);
        }
    }
    // A dependent on both sides that now resolves a name to a different existing version: what
    // the old and the new version reach. This catches a root that swaps which installed version
    // it uses while every version stays reachable. Keys reported above are not repeated.
    for (const [id, entry] of [...before.dependents].sort(([x], [y]) => (x < y ? -1 : 1))) {
        const other = after.dependents.get(id);
        if (!other) continue;
        const was = targetsByName(entry);
        const now = targetsByName(other);
        for (const [name, oldTargets] of [...was].sort(([x], [y]) => (x < y ? -1 : 1))) {
            const newTargets = now.get(name);
            if (!newTargets || oldTargets.size !== 1 || newTargets.size !== 1) continue;
            const [from] = oldTargets;
            const [to] = newTargets;
            if (from === to) continue;
            // Peer suffixes are part of the identity but unreadable in a report line.
            const shown = `${from.replace(/\(.*$/, '')} -> ${to.replace(/\(.*$/, '')}`;
            const reachedBefore = reach(before, from);
            const reachedAfter = reach(after, to);
            const a = reachedBefore.majors;
            const b = reachedAfter.majors;
            for (const key of [...a.keys()].sort()) {
                if (reported.has(key) || !b.has(key) || fmt(a.get(key)) === fmt(b.get(key))) continue;
                const dep = key.slice(key.indexOf(' needs ') + 7);
                report(`${id} switches ${name} ${shown}, so ${key} ${fmt(a.get(key))} -> ${fmt(b.get(key))}`, dep);
            }
            for (const dep of [...reachedBefore.names.keys()].sort()) {
                if (reportedNames.has(dep) || !reachedAfter.names.has(dep)) continue;
                const was = fmt(reachedBefore.names.get(dep));
                const now = fmt(reachedAfter.names.get(dep));
                if (was !== now) report(`${id} switches ${name} ${shown}, so it reaches ${dep} ${was} -> ${now}`, dep);
            }
        }
    }
    // The complete check. A package installed at one and the same major on both sides cannot
    // have moved for anyone, and one whose installed majors changed is printed above. For a
    // package installed at the same several majors on both sides, compare every name path from
    // every root to it (`importer . > a > b > X`) and the major that path ends at. Set
    // comparisons above can be fooled by symmetric changes; this one cannot.
    const multi = [...names].filter((n) => {
        const m = before.inventory.get(n);
        return !reportedNames.has(n) && m && m.size > 1 && fmt(m) === fmt(after.inventory.get(n));
    });
    if (multi.length) {
        const a = namePaths(before, new Set(multi));
        const b = namePaths(after, new Set(multi));
        if (a === null || b === null) {
            out.push(
                `${label}: check by hand: too many dependency paths to compare (over ${PATH_STEP_LIMIT} steps); ` +
                    `compare \`pnpm why -r\` or \`cargo tree -i\` on both sides for ${multi.sort().join(', ')}`,
            );
        } else {
            for (const chain of [...new Set([...a.keys(), ...b.keys()])].sort()) {
                const from = fmt(a.get(chain));
                const to = fmt(b.get(chain));
                if (from !== to) out.push(`${label}: path ${chain} ${from} -> ${to}`);
            }
        }
    }
    // What the comparison above could not see: a dependency without a semver version (git,
    // tarball, file:) has no major, and a resolution naming no entry means the parser misread
    // the lockfile. Either way it is printed, never passed over in silence.
    const notCompared = new Set();
    for (const [side, graph] of [['old', before], ['new', after]]) {
        for (const item of graph.unparsed) notCompared.add(`no semver version (${side}): ${item}`);
        for (const [id, entry] of graph.dependents) {
            for (const [name, target] of entry.targets) {
                if (!graph.dependents.has(target)) notCompared.add(`no lockfile entry (${side}): ${id} > ${name} -> ${target}`);
            }
        }
    }
    for (const item of [...notCompared].sort()) out.push(`${label}: not compared: ${item}`);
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
