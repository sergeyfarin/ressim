import { describe, expect, it } from 'vitest';
import { readFile } from 'node:fs/promises';
import initWasm, { ReservoirSimulator } from '../../ressim/pkg/simulator.js';
import { computeWellTestOnTimeAxis } from '@ressim/charts/analyticalParamAdapters';
import {
    computeShapeFactor,
    dietzProductivityIndex,
    dietzShapeFactorFromProductivityIndex,
} from '@ressim/analytical/depletionAnalytical';
import { buildCreatePayloadForRun, buildScenarioRunSpecs } from '../../scenario/runModel';
import { configureReservoirSimulator } from '../../workers/configureSimulator';
import { getScenario, getScenarioWithVariantParams } from '../scenarios';

let ready: Promise<unknown> | null = null;
async function ensureReady() {
    ready ??= readFile(new URL('../../ressim/pkg/simulator_bg.wasm', import.meta.url))
        .then((bytes) => initWasm({ module_or_path: bytes }));
    await ready;
}

type Sample = {
    time: number;
    bhp: number;
    avgPressure: number;
    oilRate: number;
    /** Reservoir-volume rate: what Dietz's productivity relation is written in. */
    reservoirRate: number;
};

/** Every distinct run the scenario ships, as [dimension, variant]; the base is `geom_square`. */
const SHIPPED_RUNS: Array<[string, string]> = [
    ['drainage_shape', 'geom_square'],
    ['drainage_shape', 'geom_2to1'],
    ['drainage_shape', 'geom_4to1'],
    ['drainage_shape', 'geom_5to1'],
    ['drainage_shape', 'geom_4to1_offset'],
    ['well_position', 'pos_quarter'],
    ['well_position', 'pos_quadrant'],
    ['skin', 'skin_stimulated'],
    ['skin', 'skin_damaged'],
];

const samplesByRun = new Map<string, Sample[]>();

/**
 * Run a shipped variant exactly as the app does: payload from the run spec, engine set up by the
 * worker's own function. A hand-written setup here once gave the well a BHP floor the app did not
 * (#250). The solver is the one the scenario ships unless a test names one. Each variant is
 * simulated once per solver and shared between tests.
 */
function run(dimensionKey: string, variantKey: string, solver?: 'fim' | 'impes'): Sample[] {
    const [spec] = buildScenarioRunSpecs({ scenarioKey: 'dep_pss', dimensionKey, variantKeys: [variantKey] });
    expect(spec?.variantKey).toBe(variantKey);
    const payload = buildCreatePayloadForRun(spec);
    if (solver) payload.fimEnabled = solver === 'fim';
    const cacheKey = `${variantKey}/${payload.fimEnabled ? 'fim' : 'impes'}`;
    const cached = samplesByRun.get(cacheKey);
    if (cached) return cached;
    const sim = new ReservoirSimulator(payload.nx, payload.ny, payload.nz, Number(payload.porosity));
    configureReservoirSimulator(sim, payload);
    const values: Sample[] = [];
    for (let i = 0; i < spec.steps; i++) {
        sim.step(spec.deltaTDays);
        const producer = (sim.getWellState() as Array<Record<string, any>>).find((well) => !well.injector);
        const pressures = sim.getPressures();
        const latest = sim.getLatestRatePoint() as Record<string, number> | null;
        values.push({
            // The engine's clock, not the requested time: a stalled run stops advancing.
            time: sim.get_time(),
            bhp: Number(producer?.flowing_bhp),
            avgPressure: pressures.reduce((sum: number, pressure: number) => sum + pressure, 0) / pressures.length,
            oilRate: Math.abs(Number(latest?.total_production_oil ?? 0)),
            reservoirRate: Math.abs(Number(latest?.total_production_liquid_reservoir ?? 0)),
        });
    }
    sim.free();
    samplesByRun.set(cacheKey, values);
    return values;
}

function drainageAreaOf(params: Record<string, any>): number {
    return Number(params.nx) * Number(params.cellDx) * Number(params.ny) * Number(params.cellDy);
}

function tabulatedShapeFactor(params: Record<string, any>): number | null {
    return computeShapeFactor({
        nxCells: Number(params.nx),
        nyCells: Number(params.ny),
        aspectRatio: (Number(params.nx) * Number(params.cellDx)) / (Number(params.ny) * Number(params.cellDy)),
        nx: Number(params.nx),
        ny: Number(params.ny),
        producerI: Number(params.producerI),
        producerJ: Number(params.producerJ),
    }).shapeFactor;
}

function inferShapeFactor(params: Record<string, any>, sample: Sample): number | null {
    return dietzShapeFactorFromProductivityIndex({
        // Dietz's relation is in reservoir volumes. Using the surface rate silently assumed Bo = 1,
        // and C_A amplifies a productivity error about 16x: a 0.3% surface-conversion offset
        // (#36) moved the square geometry's inferred C_A by 4%. With reservoir volumes the
        // inferred C_A no longer depends on the FVF convention at all.
        productivityIndex: sample.reservoirRate / (sample.avgPressure - sample.bhp),
        permeabilityMd: Math.sqrt(Number(params.uniformPermX) * Number(params.uniformPermY)),
        thicknessM: Number(params.nz) * Number(params.cellDz),
        mobilityPerCp: 1 / Number(params.mu_o),
        drainageAreaM2: drainageAreaOf(params),
        wellRadiusM: Number(params.well_radius),
        skin: Number(params.well_skin),
    });
}

/**
 * Samples inside the pseudo-steady, still-rate-controlled window — i.e. those
 * where the analytical reference is defined. The reference is null before
 * `analyticalPssStartDays` and again once the producer reaches its BHP floor.
 */
function pssWindow(params: Record<string, any>, samples: Sample[]): Sample[] {
    const reference = computeWellTestOnTimeAxis(params, samples.map((point) => point.time));
    if (!reference) return [];
    return samples.filter((_, index) => reference.pssProductivity[index] != null);
}

/**
 * Flowing BHP must track the analytical curve wherever that curve is defined.
 * Asserted alongside the shape-factor checks rather than in a sweep of its
 * own: each simulation run here is a few hundred timesteps, so re-running the
 * same variants for a second assertion doubles the file's cost for nothing.
 */
function expectFlowingBhpMatchesReference(params: Record<string, any>, samples: Sample[], key: string) {
    const reference = computeWellTestOnTimeAxis(params, samples.map((point) => point.time));
    expect(reference, key).not.toBeNull();
    const errors = samples.flatMap((point, index) => {
        const expected = reference?.flowingBhp[index];
        return expected == null ? [] : [Math.abs(point.bhp - expected)];
    });
    expect(errors.length, key).toBeGreaterThan(20);
    expect(Math.max(...errors), key).toBeLessThan(5);
}

describe('Dietz PSS productivity scenario', () => {
    it('lists every shipped run', () => {
        const distinct = new Set<string>();
        for (const dimension of getScenario('dep_pss')!.sensitivities) {
            for (const variant of dimension.variants) {
                distinct.add(JSON.stringify(variant.paramPatch));
            }
        }
        const listed = SHIPPED_RUNS.map(([dimensionKey, variantKey]) => JSON.stringify(
            getScenario('dep_pss')!.sensitivities
                .find((dimension) => dimension.key === dimensionKey)!.variants
                .find((variant) => variant.key === variantKey)!.paramPatch,
        ));
        expect(new Set(listed)).toEqual(distinct);
    });

    it.each(SHIPPED_RUNS)('%s/%s completes on BHP control at the configured floor', async (dimension, key) => {
        await ensureReady();
        const params = getScenarioWithVariantParams('dep_pss', dimension, key);
        const samples = run(dimension, key);
        const final = samples.at(-1)!;
        const floor = Number(params.producerBhp);
        // FIM accepts a well equation at a residual of 1e-5, scaled by the BHP limit: 5e-4 bar here.
        const solverBand = 1e-5 * floor;

        expect(final.time).toBeCloseTo(Number(params.steps) * Number(params.delta_t_days), 6);
        expect(Math.min(...samples.map((sample) => sample.bhp))).toBeGreaterThan(floor - solverBand);
        expect(Math.abs(final.bhp - floor)).toBeLessThan(solverBand);
        expect(final.reservoirRate).toBeLessThan(0.95 * Number(params.targetProducerRate));
    }, 120_000);

    // The solver rationale shown in the scenario picker says this; IMPES used to stall here (#209).
    it('IMPES completes the switch to the BHP floor and matches FIM', async () => {
        await ensureReady();
        const fim = run('drainage_shape', 'geom_square', 'fim');
        const impes = run('drainage_shape', 'geom_square', 'impes');

        expect(impes).toHaveLength(fim.length);
        expect(impes.at(-1)!.time).toBeCloseTo(fim.at(-1)!.time, 6);
        const largestGap = (key: 'bhp' | 'oilRate') =>
            Math.max(...fim.map((sample, index) => Math.abs(sample[key] - impes[index][key])));
        // Measured over the nine shipped runs: at most 0.0016 bar and 0.0045 m³/day at any report.
        expect(largestGap('bhp')).toBeLessThan(0.01);
        expect(largestGap('oilRate')).toBeLessThan(0.01);
    }, 120_000);

    it('recovers the tabulated shape factor of every geometry and well position', async () => {
        await ensureReady();
        const cases = SHIPPED_RUNS.filter(([dimension]) => dimension !== 'skin');
        for (const [dimension, key] of cases) {
            const params = getScenarioWithVariantParams('dep_pss', dimension, key);
            const expected = tabulatedShapeFactor(params);
            expect(expected, key).not.toBeNull();

            const samples = run(dimension, key);
            expectFlowingBhpMatchesReference(params, samples, key);

            const window = pssWindow(params, samples);
            expect(window.length, key).toBeGreaterThan(20);

            const inferred = window.slice(-20)
                .map((sample) => inferShapeFactor(params, sample))
                .filter((value): value is number => value !== null);
            const mean = inferred.reduce((sum, value) => sum + value, 0) / inferred.length;

            // Measured error is ~1% for every geometry. 3% leaves headroom for
            // engine changes while still failing loudly if a geometry resolves
            // to the wrong table entry — the entries are 6.8x apart.
            expect(Math.abs(mean - Number(expected)) / Number(expected), key).toBeLessThan(0.03);

            const analyticalPi = dietzProductivityIndex({
                permeabilityMd: Math.sqrt(Number(params.uniformPermX) * Number(params.uniformPermY)),
                thicknessM: Number(params.nz) * Number(params.cellDz),
                mobilityPerCp: 1 / Number(params.mu_o),
                drainageAreaM2: drainageAreaOf(params),
                shapeFactor: Number(expected),
                wellRadiusM: Number(params.well_radius),
                skin: Number(params.well_skin),
            });
            const final = window.at(-1)!;
            const numericalPi = final.reservoirRate / (final.avgPressure - final.bhp);
            expect(Math.abs(numericalPi - analyticalPi) / analyticalPi, key).toBeLessThan(0.01);
        }
    }, 300_000);

    it('separates geometry from completion: skin moves productivity but not inferred C_A', async () => {
        await ensureReady();
        const productivity: number[] = [];
        const shapeFactors: number[] = [];
        const cases: Array<[string, string]> = [
            ['skin', 'skin_stimulated'],
            ['drainage_shape', 'geom_square'], // the clean completion, s = 0
            ['skin', 'skin_damaged'],
        ];
        for (const [dimension, key] of cases) {
            const params = getScenarioWithVariantParams('dep_pss', dimension, key);
            const samples = run(dimension, key);
            expectFlowingBhpMatchesReference(params, samples, key);
            const final = pssWindow(params, samples).at(-1)!;
            productivity.push(final.reservoirRate / (final.avgPressure - final.bhp));
            shapeFactors.push(Number(inferShapeFactor(params, final)));
        }
        // Stimulated > clean > damaged in productivity …
        expect(productivity[0]).toBeGreaterThan(productivity[1] * 1.1);
        expect(productivity[1]).toBeGreaterThan(productivity[2] * 1.1);
        // … while the shape factor, which is a property of the geometry alone,
        // stays put. This is the claim the scenario's skin dimension makes.
        const spread = (Math.max(...shapeFactors) - Math.min(...shapeFactors)) / Math.min(...shapeFactors);
        expect(spread).toBeLessThan(0.05);
    }, 180_000);

    it('stops the analytical reference at the end of the constant-rate period', async () => {
        await ensureReady();
        const params = getScenarioWithVariantParams('dep_pss', 'drainage_shape', 'geom_square');
        const numerical = run('drainage_shape', 'geom_square');
        const reference = computeWellTestOnTimeAxis(params, numerical.map((point) => point.time))!;

        const lastReferenced = reference.flowingBhp.reduce(
            (last: number, value, index) => (value == null ? last : index), -1,
        );
        expect(lastReferenced).toBeGreaterThan(0);
        expect(lastReferenced).toBeLessThan(numerical.length - 1);

        // The reference must end because the well leaves rate control, not
        // because the run does: the producer is still on target at the last
        // referenced point and off target by the end of the run.
        const target = Number(params.targetProducerRate);
        expect(numerical[lastReferenced].oilRate).toBeGreaterThan(0.95 * target);
        expect(numerical.at(-1)!.oilRate).toBeLessThan(0.95 * target);
        expect(numerical.at(-1)!.bhp).toBeLessThan(Number(params.producerBhp) + 1);
    }, 120_000);
});
