import { readFile } from 'node:fs/promises';
import { describe, expect, it } from 'vitest';
import initWasm, { ReservoirSimulator } from '../../ressim/pkg/simulator.js';
import type { RateHistoryPoint } from '../../simulator-types';
import { buildCreatePayloadForRun, buildScenarioRunSpecs } from '../../scenario/runModel';
import { configureReservoirSimulator } from '../../workers/configureSimulator';
import { listDeclaredOpmFlowArtifactKeys, listOpmFlowArtifacts } from '../opmFlowArtifacts';
import { getScenario } from '../scenarios';

let wasmReady: Promise<unknown> | null = null;

async function ensureWasmReady() {
    wasmReady ??= readFile(new URL('../../ressim/pkg/simulator_bg.wasm', import.meta.url))
        .then((wasmBytes) => initWasm({ module_or_path: wasmBytes }));
    await wasmReady;
}

/**
 * Worst relative gap against the Flow run of the same deck, by reported quantity.
 *
 * The Flow artifact is converged in time: Flow's steps are capped at 0.3 d on the 30 d
 * report grid (#219). Producing GOR at 720 d reads 276.9 there, 276.3 at 0.1 d steps and
 * 360.3 at Flow's default steps, which reach 30 d. Against the default-step run, ResSim
 * matched to 2.5 % only because both took the same long steps through breakthrough.
 *
 * WGOR was 0.025 against that run. The scenario's 0.01 saturation limit, the smallest the
 * panel allows, leaves FIM 7.1 % above converged Flow at 720 d, on the breakthrough ramp,
 * where a few days of front arrival time are tens of percent of GOR; FIM at 0.3 d steps
 * is within 0.5 % there. The band is that measured gap with 1 % headroom.
 */
const FLOW_BANDS: Record<string, number> = {
    FPR: 0.005,
    FOPR: 0.01,
    'WGOR:PROD': 0.08,
};

function runValue(point: RateHistoryPoint, mnemonic: string): number {
    if (mnemonic === 'FPR') return Number(point.avg_reservoir_pressure);
    if (mnemonic === 'FOPR') return Number(point.total_production_oil);
    if (mnemonic === 'WGOR:PROD') return Number(point.producing_gor);
    throw new Error(`no scenario quantity for ${mnemonic}`);
}

describe('spe1_gas_injection scenario definition', () => {
    it('declares the published series and the OPM Flow run over the shipped horizon', () => {
        const scenario = getScenario('spe1_gas_injection');

        expect(scenario?.referenceSources?.map((source) => source.kind)).toEqual(['published', 'opm-flow']);
        expect(listDeclaredOpmFlowArtifactKeys(scenario?.referenceSources)).toEqual(['spe1_gas_injection']);

        const artifact = listOpmFlowArtifacts().find((candidate) => candidate.caseKey === 'spe1_gas_injection');
        expect(artifact?.status).toBe('parsed');
        expect(artifact?.scenarioKey).toBe('spe1_gas_injection');
        const horizon = Number(scenario?.params.steps) * Number(scenario?.params.delta_t_days);
        expect(horizon).toBe(3600);
        // Exactly the scenario's report dates: Flow's ministeps are filtered out, and a grid that
        // matched nothing would leave the series empty (PR #224 review).
        const reportDates = Array.from(
            { length: Number(scenario?.params.steps) },
            (_, index) => (index + 1) * Number(scenario?.params.delta_t_days),
        );
        expect(artifact!.series.length).toBeGreaterThan(0);
        for (const series of artifact!.series) {
            expect(series.data.map((point) => point.x), series.mnemonic).toEqual(reportDates);
        }
    });
});

describe('spe1_gas_injection against its OPM Flow twin', () => {
    /**
     * The shipped run, through the worker's own setup, against Flow on the same
     * `spe1-10x10x3` deck (#55), at every one of the 120 30-day reports.
     *
     * Measured 2026-12-14 against the time-converged artifact (#219): pressure 0.296 % worst
     * (t=990 d), oil rate 0.937 % (t=1140 d), GOR 7.06 % (t=720 d). The scenario's former 0.05
     * saturation limit gives 1.03 %, 1.66 % and 29.0 %.
     */
    it('runs the shipped case to the Flow run of the same model', async () => {
        await ensureWasmReady();
        const [spec] = buildScenarioRunSpecs({
            scenarioKey: 'spe1_gas_injection',
            dimensionKey: null,
            variantKeys: [],
        });
        expect(spec.steps).toBe(120);

        const payload = buildCreatePayloadForRun(spec);
        const sim = new ReservoirSimulator(payload.nx, payload.ny, payload.nz, Number(payload.porosity));
        let history: RateHistoryPoint[];
        let warning: string;
        try {
            configureReservoirSimulator(sim, payload);
            for (let step = 0; step < Number(spec.steps); step += 1) sim.step(Number(spec.deltaTDays));
            history = sim.getRateHistorySince(0) as RateHistoryPoint[];
            warning = sim.getLastSolverWarning();
        } finally {
            sim.free();
        }
        expect(warning).toBe('');

        const artifact = listOpmFlowArtifacts().find((candidate) => candidate.caseKey === 'spe1_gas_injection')!;
        for (const [mnemonic, band] of Object.entries(FLOW_BANDS)) {
            const series = artifact.series.find((candidate) => candidate.mnemonic === mnemonic);
            expect(series, `${mnemonic} in the Flow artifact`).toBeDefined();

            let compared = 0;
            let worst = 0;
            let worstAt = 0;
            for (const flowPoint of series!.data) {
                const runPoint = history.find((point) => Math.abs(Number(point.time) - flowPoint.x) < 1e-6);
                if (!runPoint) continue;
                const run = runValue(runPoint, mnemonic);
                const flow = flowPoint.y;
                const where = `${mnemonic} at t=${flowPoint.x} d`;
                expect(Number.isFinite(run), `finite run value, ${where}`).toBe(true);
                expect(Number.isFinite(flow), `finite Flow value, ${where}`).toBe(true);
                const error = Math.abs(run - flow) / Math.abs(flow);
                expect(Number.isFinite(error), `finite relative error, ${where}`).toBe(true);
                if (error > worst) {
                    worst = error;
                    worstAt = flowPoint.x;
                }
                compared += 1;
            }

            expect(compared, `${mnemonic} shared reports`).toBeGreaterThanOrEqual(Number(spec.steps));
            expect(worst, `${mnemonic} worst at t=${worstAt} d`).toBeLessThan(band);
        }
    }, 300_000);
});
