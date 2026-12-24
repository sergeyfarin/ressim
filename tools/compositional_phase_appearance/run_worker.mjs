#!/usr/bin/env node
/**
 * #218: run the phase-appearance ladder through the production worker, under Node.
 *
 * Loads the app's own `src/lib/workers/sim.worker.ts` and the shipped wasm bundle and drives it
 * with the `create` and `compositionalRun` messages the UI sends, as
 * `tools/blackoil_control_switch/run_worker.mjs` does for the black-oil path. The worker accepts
 * fluids by name only, so these are the `pinned` runs; `judge.py` compares them bit for bit with
 * the native engine's.
 *
 *     node tools/compositional_phase_appearance/run_worker.mjs
 *
 * Needs a current wasm bundle (`bash scripts/build-wasm.sh`).
 */
import { mkdir, readFile, writeFile } from 'node:fs/promises'
import { fileURLToPath } from 'node:url'
import { runnerImport } from 'vite'

const here = new URL('.', import.meta.url)
const root = fileURLToPath(new URL('../../', here))
const studyPath = new URL('../../opm/compositional/depletion/appearance/study.json', here)
const outPath = fileURLToPath(new URL('records/worker.json', here))
const study = JSON.parse(await readFile(studyPath, 'utf8'))
await mkdir(new URL('records/', here), { recursive: true })

// The bindings' default init fetches the wasm next to `simulator.js`; Node's fetch has no file:.
const realFetch = globalThis.fetch
globalThis.fetch = async (input, init) => {
    const url = input instanceof URL ? input : new URL(String(input?.url ?? input))
    if (url.protocol === 'file:') {
        return new Response(await readFile(url), { headers: { 'content-type': 'application/wasm' } })
    }
    return realFetch(input, init)
}

const posted = []
globalThis.self = { postMessage: (message) => posted.push(structuredClone(message)) }
await runnerImport(fileURLToPath(new URL('src/lib/workers/sim.worker.ts', `file://${root}`)), {
    configFile: false,
    root,
    logLevel: 'error',
})
const send = (type, payload) => self.onmessage({ data: { type, payload } })

const runs = []
for (const variant of study.variants) {
    for (const split of study.levels) {
        const compositional = structuredClone(study.payload)
        compositional.wells[0].target_bar = variant.bhp_bar
        posted.length = 0
        const started = performance.now()
        await send('create', { fluidModel: 'compositional', compositional })
        for (const batch of variant.batches) {
            await send('compositionalRun', { steps: batch.steps * split, dtDays: batch.dt_days / split })
        }
        const wallMs = performance.now() - started
        const states = posted.filter((m) => m.type === 'compositionalState').map((m) => m.data)
        const terminal = posted
            .filter((m) => m.type !== 'compositionalState' && m.type !== 'ready')
            .map((m) => ({
                type: m.type,
                reason: m.reason ?? null,
                completedSteps: m.completedSteps ?? null,
                message: m.message ?? null,
            }))
        runs.push({ fluid: 'pinned', variant: variant.key, split, wallMs, states, terminal })
        const last = states.at(-1)
        console.log(
            `${variant.key} /${split}`.padEnd(10),
            `t=${last?.time_days} p=${last?.pressure[0]} ${wallMs.toFixed(0)} ms`,
            terminal.map((t) => `${t.type}:${t.reason}`).join(','),
        )
    }
}
await send('dispose')
await writeFile(outPath, `${JSON.stringify({ runs })}\n`)
console.log(`wrote ${outPath}: ${runs.length} runs`)
