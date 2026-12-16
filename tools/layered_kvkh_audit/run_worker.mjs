#!/usr/bin/env node
/**
 * #217: run the study's base grid through the production worker, under Node.
 *
 * Loads the app's own `src/lib/workers/sim.worker.ts` and the shipped wasm bundle and drives it
 * with the `create` and `run` messages the UI sends, the same way as
 * `tools/blackoil_control_switch/run_worker.mjs` (#216). The state is the shipped
 * `sweep_vertical` scenario's `params` with only the study's changes on top (gravity, the
 * hydrostatic datum, the rate-controlled injector, kv/kh, the solver), turned into a payload by the
 * app's own `buildCreatePayloadFromState`. #217 asks for a record, not a budget (#155 owns
 * browser budgets): achieved time, terminal status, solver work and wall time, plus the end
 * cumulatives so the judge can set them beside the native run of the same point.
 *
 *     node tools/layered_kvkh_audit/run_worker.mjs <out.json>
 *
 * Needs a current wasm bundle (`bash scripts/build-wasm.sh`).
 */
import { readFile, writeFile } from 'node:fs/promises'
import { fileURLToPath } from 'node:url'
import { runnerImport } from 'vite'

const here = new URL('.', import.meta.url)
const root = fileURLToPath(new URL('../../', here))
const outPath = process.argv[2]
if (!outPath) throw new Error('usage: run_worker.mjs <out.json>')
const ladder = JSON.parse(await readFile(new URL('ladder.json', here), 'utf8'))

const realFetch = globalThis.fetch
globalThis.fetch = async (input, init) => {
    const url = input instanceof URL ? input : new URL(String(input?.url ?? input))
    if (url.protocol === 'file:') {
        return new Response(await readFile(url), { headers: { 'content-type': 'application/wasm' } })
    }
    if (realFetch) return realFetch(input, init)
    throw new Error(`no fetch for ${url}`)
}

const posted = []
globalThis.self = { postMessage: (message) => posted.push(structuredClone(message)) }

const load = (path) =>
    runnerImport(fileURLToPath(new URL(path, `file://${root}/`)), { configFile: false, root, logLevel: 'error' })
await load('src/lib/workers/sim.worker.ts')
const { module: payloadModule } = await load('src/lib/buildCreatePayload.ts')
const { module: scenarioModule } = await load('src/lib/catalog/scenarios/sweep_vertical.ts')
const base = scenarioModule.sweep_vertical.params

async function send(type, payload) {
    await self.onmessage({ data: { type, payload } })
}

const steps = Math.round(ladder.horizon_days / ladder.report_dt_days)
const out = { scenario: 'sweep_vertical', overrides: null, runs: [] }
for (const kvkh of ladder.kvkh) {
    for (const solver of ['fim', 'impes']) {
        const overrides = {
            gravityEnabled: true,
            initialPressureDatumDepth: 0,
            injectorControlMode: 'rate',
            targetInjectorRate: ladder.injector_rate_rm3_day,
            layerPermsZ: base.layerPermsX.map((k) => k * kvkh),
            fimEnabled: solver === 'fim',
        }
        out.overrides ??= { ...overrides, layerPermsZ: 'kv/kh x layerPermsX', fimEnabled: 'per run' }
        const payload = payloadModule.buildCreatePayloadFromState({ ...base, ...overrides })
        posted.length = 0
        const started = performance.now()
        await send('create', payload)
        await send('run', { steps, deltaTDays: ladder.report_dt_days, historyInterval: 1, chunkYieldInterval: 1 })
        const wallMs = performance.now() - started
        const states = posted.filter((m) => m.type === 'state')
        const history = states.flatMap((m) => m.rateHistoryDelta ?? [])
        const terminal = posted
            .filter((m) => ['batchComplete', 'stopped', 'error', 'warning'].includes(m.type))
            .map((m) => ({ type: m.type, message: m.message ?? m.terminationSummary ?? null }))
        const last = states.at(-1)
        // Cumulatives from the rate history, integrated exactly as the native driver does.
        let previous = 0
        const cum = [0, 0, 0]
        for (const row of history) {
            const dt = row.time - previous
            previous = row.time
            cum[0] += row.total_production_oil * dt
            cum[1] += (row.total_production_liquid - row.total_production_oil) * dt
            cum[2] += row.total_injection * dt
        }
        const injector = (last?.wells ?? []).find((well) => well.injector)
        const run = {
            kvkh,
            solver,
            requestedDays: steps * ladder.report_dt_days,
            achievedDays: last?.time ?? 0,
            reports: states.length,
            substeps: history.length,
            terminal,
            solverWarnings: [...new Set(states.map((m) => m.solverWarning).filter(Boolean))],
            wallMs,
            cumulative: cum,
            injectorFlowingBhp: injector?.flowing_bhp ?? null,
        }
        out.runs.push(run)
        console.log(
            `kv/kh ${String(kvkh).padEnd(6)} ${solver.padEnd(6)} t=${run.achievedDays} substeps=${run.substeps} ` +
                `${terminal.map((t) => t.type).join(',')} wall=${(wallMs / 1000).toFixed(1)} s`,
        )
    }
}
await send('dispose')
await writeFile(outPath, `${JSON.stringify(out)}\n`)
console.log(`wrote ${outPath}: ${out.runs.length} runs`)
