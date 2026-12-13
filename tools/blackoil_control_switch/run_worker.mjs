#!/usr/bin/env node
/**
 * #216: run the control-switch ladder through the production worker, under Node.
 *
 * Loads the app's own `src/lib/workers/sim.worker.ts` and the shipped wasm bundle and drives it
 * with the same `create` and `run` messages the UI sends. Payloads come from the app's own
 * `buildCreatePayloadFromState`. Nothing here configures or steps the engine directly: what
 * this records is what a browser user gets.
 *
 * It also records, for each run, the exact ordered setter calls the worker's
 * `configureReservoirSimulator` makes (the parity gate's recorder, #64), so `run_native.py` can
 * replay the identical configuration through `ressim-py` and check native = wasm bit for bit.
 *
 *     node tools/blackoil_control_switch/run_worker.mjs [ladder.json] [out.json]
 *
 * Needs a current wasm bundle (`bash scripts/build-wasm.sh`).
 */
import { mkdir, readFile, writeFile } from 'node:fs/promises'
import { fileURLToPath } from 'node:url'
import { runnerImport } from 'vite'

const here = new URL('.', import.meta.url)
const root = fileURLToPath(new URL('../../', here))
const ladderPath = process.argv[2] ?? fileURLToPath(new URL('ladder.json', here))
const outPath = process.argv[3] ?? fileURLToPath(new URL('records/worker.json', here))
const ladder = JSON.parse(await readFile(ladderPath, 'utf8'))
await mkdir(new URL('records/', here), { recursive: true })

// The bindings' default init fetches `simulator_bg.wasm` next to `simulator.js`. Node's fetch has
// no file: scheme, so serve file URLs from disk; everything else is refused.
const realFetch = globalThis.fetch
globalThis.fetch = async (input, init) => {
    const url = input instanceof URL ? input : new URL(String(input?.url ?? input))
    if (url.protocol === 'file:') {
        return new Response(await readFile(url), { headers: { 'content-type': 'application/wasm' } })
    }
    if (realFetch) return realFetch(input, init)
    throw new Error(`no fetch for ${url}`)
}

// The worker global: `postMessage` is captured, `onmessage` is what the module installs. The
// structured clone is what a real `postMessage` does, and it matters: `getGridState` returns
// views over engine memory, which later steps overwrite.
const posted = []
globalThis.self = { postMessage: (message) => posted.push(structuredClone(message)) }

const load = (path) =>
    runnerImport(fileURLToPath(new URL(path, `file://${root}/`)), { configFile: false, root, logLevel: 'error' })
await load('src/lib/workers/sim.worker.ts')
const { module: payloadModule } = await load('src/lib/buildCreatePayload.ts')
const { module: configureModule } = await load('src/lib/workers/configureSimulator.ts')

/** catalogCases.ts's encoding, so the native replay decodes these calls with the same code. */
function encodeArg(value) {
    if (typeof value === 'bigint') return { $bigint: value.toString() }
    if (typeof value === 'number' && !Number.isFinite(value)) return { $num: String(value) }
    if (value instanceof Float64Array) return { $f64: Array.from(value, encodeArg) }
    if (Array.isArray(value)) return value.map(encodeArg)
    if (value && typeof value === 'object') {
        return Object.fromEntries(Object.entries(value).map(([k, v]) => [k, encodeArg(v)]))
    }
    return value
}

function recordCalls(payload) {
    const calls = []
    const recorder = new Proxy({}, {
        get: (_target, prop) => (...args) => { calls.push([String(prop), args.map(encodeArg)]) },
    })
    configureModule.configureReservoirSimulator(recorder, payload)
    return calls
}

async function send(type, payload) {
    await self.onmessage({ data: { type, payload } })
}

/** One state snapshot, reduced to what the audit reads. */
function snapshot(message) {
    const producer = (message.wells ?? []).find((well) => !well.injector) ?? null
    return {
        stepIndex: message.stepIndex,
        time: message.time,
        pressure: message.grid?.pressure?.[0] ?? null,
        satWater: message.grid?.sat_water?.[0] ?? null,
        producerFlowingBhp: producer?.flowing_bhp ?? null,
        producerProductivityIndex: producer?.productivity_index ?? null,
        solverWarning: message.solverWarning ?? '',
        rateHistoryDelta: message.rateHistoryDelta ?? [],
    }
}

const out = { revision: ladder.revision ?? null, base: ladder.base, runs: [] }
for (const run of ladder.runs) {
    const state = { ...ladder.base, ...run.state }
    const payload = payloadModule.buildCreatePayloadFromState(state)
    posted.length = 0
    const started = performance.now()
    await send('create', payload)
    await send('run', {
        steps: run.steps,
        deltaTDays: run.deltaTDays,
        historyInterval: 1,
        chunkYieldInterval: 1,
    })
    const wallMs = performance.now() - started
    const states = posted.filter((m) => m.type === 'state').map(snapshot)
    const terminal = posted.filter((m) => ['batchComplete', 'stopped', 'error', 'warning'].includes(m.type))
        .map((m) => ({ type: m.type, message: m.message ?? m.terminationSummary ?? null, completedSteps: m.completedSteps ?? null }))
    out.runs.push({
        id: run.id,
        state,
        steps: run.steps,
        deltaTDays: run.deltaTDays,
        requestedDays: run.steps * run.deltaTDays,
        nx: payload.nx,
        ny: payload.ny,
        nz: payload.nz,
        porosity: Number(payload.porosity),
        calls: recordCalls(payload),
        wallMs,
        states,
        terminal,
    })
    const last = states.at(-1)
    console.log(
        `${run.id.padEnd(28)} t=${String(last?.time).padEnd(22)} p=${String(last?.pressure).padEnd(20)} ` +
            `${terminal.map((t) => t.type).join(',')} ${last?.solverWarning ? `warn: ${last.solverWarning.slice(0, 80)}` : ''}`,
    )
}
await send('dispose')
await writeFile(outPath, `${JSON.stringify(out)}\n`)
console.log(`wrote ${outPath}: ${out.runs.length} runs`)
