import { describe, expect, it } from 'vitest';

import { comp_co2_1d } from '../catalog/scenarios/comp_co2_1d';
import { comp_spe5_wag } from '../catalog/scenarios/comp_spe5_wag';
import {
    buildCompositionalRunRecord,
    compositionalWellState,
    toSpatialSnapshot,
} from './runRecord';
import type { CompositionalCaseConfig, CompositionalSnapshot } from './types';

const config = comp_co2_1d.params.compositional as CompositionalCaseConfig;

const snapshot: CompositionalSnapshot = {
    time_days: 2.5,
    component_ids: ['CO2', 'C1', 'C10'],
    pressure: [140, 110, 90, 70, 55],
    composition: [[0.9, 0.5, 0.2, 0.1, 0.1], [0.05, 0.2, 0.3, 0.3, 0.3], [0.05, 0.3, 0.5, 0.6, 0.6]],
    phase_state: ['single-vapour', 'two-phase', 'two-phase', 'single-liquid', 'unresolved'],
    vapour_saturation: [1, 0.6, 0.25, 0, Number.NaN],
    inventory: [1, 2, 3],
    cumulative_well_moles: [],
};

describe('compositionalWellState', () => {
    it('places each completion on its cell and marks the well with a stream as the injector', () => {
        const wells = compositionalWellState(config);
        expect(wells.map((w) => [w.physical_well_id, w.i, w.j, w.k, w.injector])).toEqual([
            ['INJ', 0, 0, 0, true],
            ['PROD', config.grid.cells - 1, 0, 0, false],
        ]);
        expect(wells.map((w) => w.bhp)).toEqual([150, 50]);
    });

    it('takes the direction of a rate well from the sign of its target, not from its stream', () => {
        const injectors = (sign: 1 | -1) => {
            const [injector] = config.wells;
            const well = { id: injector.id, completions: injector.completions, injection_composition: [1, 0, 0] };
            return compositionalWellState({
                ...config,
                wells: [
                    { ...well, control: 'molar-rate', target_moles_per_day: sign * 1000, bhp_limit_bar: 100 },
                    { ...well, control: 'surface-rate', target_m3_per_day: sign * 10, phase: 'vapour', bhp_limit_bar: 100 },
                ],
            }).map((w) => w.injector);
        };
        expect(injectors(1)).toEqual([true, true]);
        expect(injectors(-1)).toEqual([false, false]);
    });
});

describe('compositionalWellState flowing BHP', () => {
    it('reports the snapshot pressure separately from the configured BHP target', () => {
        const wells = compositionalWellState(config, { ...snapshot, well_bhp_bar: [149.25, 49.25] });
        expect(wells.map((w) => w.bhp)).toEqual([150, 50]);
        expect(wells.map((w) => w.flowing_bhp)).toEqual([149.25, 49.25]);
    });

    it('leaves flowing_bhp absent for a snapshot written before the field existed', () => {
        const wells = compositionalWellState(config, snapshot);
        expect(wells.every((w) => w.flowing_bhp === undefined)).toBe(true);
    });
});

describe('toSpatialSnapshot', () => {
    const spatial = toSpatialSnapshot(snapshot, compositionalWellState(config));

    it('carries pressure and time through unchanged', () => {
        expect(spatial.time).toBe(2.5);
        expect([...spatial.grid.pressure]).toEqual(snapshot.pressure);
    });

    it('relabels vapour as gas and liquid as oil, with no water', () => {
        expect([...spatial.grid.sat_gas].slice(0, 4)).toEqual([1, 0.6, 0.25, 0]);
        expect([...spatial.grid.sat_oil].slice(0, 4).map((v) => Number(v.toFixed(12)))).toEqual([0, 0.4, 0.75, 1]);
        expect([...spatial.grid.sat_water]).toEqual([0, 0, 0, 0, 0]);
    });

    it('leaves a cell whose flash did not resolve without a saturation, rather than inventing one', () => {
        expect(Number.isNaN(spatial.grid.sat_gas[4])).toBe(true);
        expect(Number.isNaN(spatial.grid.sat_oil[4])).toBe(true);
    });

    it('carries the overall composition per component, in the engine order', () => {
        expect(spatial.grid.composition?.componentIds).toEqual(['CO2', 'C1', 'C10']);
        expect(spatial.grid.composition?.values.map((values) => [...values])).toEqual(snapshot.composition);
    });
});

describe('toSpatialSnapshot with water and a structured grid', () => {
    const spatialConfig = comp_spe5_wag.params.compositional as CompositionalCaseConfig;
    const cells = spatialConfig.grid.cells;
    const waterSnapshot: CompositionalSnapshot = {
        time_days: 1,
        component_ids: ['C1', 'C3', 'C6', 'C10', 'C15', 'C20'],
        pressure: Array.from({ length: cells }, () => 200),
        composition: Array.from({ length: 6 }, () => Array.from({ length: cells }, () => 1 / 6)),
        phase_state: Array.from({ length: cells }, () => 'two-phase'),
        vapour_saturation: Array.from({ length: cells }, () => 0.2),
        inventory: [1, 1, 1, 1, 1, 1],
        cumulative_well_moles: [],
        water: {
            saturation: Array.from({ length: cells }, () => 0.3),
            inventory_moles: 100,
        },
    };

    it('puts oil at 1 - Sg - Sw rather than 1 - Sg', () => {
        const spatial = toSpatialSnapshot(waterSnapshot, []);
        expect(spatial.grid.sat_water[0]).toBeCloseTo(0.3, 12);
        expect(spatial.grid.sat_gas[0]).toBeCloseTo(0.2, 12);
        expect(spatial.grid.sat_oil[0]).toBeCloseTo(0.5, 12);
    });

    it('decodes a box-grid completion into i, j and k', () => {
        const wells = compositionalWellState(spatialConfig);
        expect(wells.map((well) => [well.physical_well_id, well.i, well.j, well.k, well.injector])).toEqual([
            ['PROD', 6, 6, 2, false],
            ['INJW', 0, 0, 0, true],
            ['INJG', 0, 0, 0, true],
        ]);
    });
});

describe('buildCompositionalRunRecord', () => {
    it('derives the series once and keeps the stop it was given', () => {
        const record = buildCompositionalRunRecord({
            config,
            snapshots: [snapshot],
            stop: { reason: 'failed', message: 'The solver could not converge.' },
        });
        expect(record.series.timeDays).toEqual([2.5]);
        expect(record.series.componentIds).toEqual(['CO2', 'C1', 'C10']);
        expect(record.stop).toEqual({ reason: 'failed', message: 'The solver could not converge.' });
    });

    it('records which report and condition ended a run early', () => {
        const record = buildCompositionalRunRecord({
            config,
            snapshots: [snapshot],
            stop: {
                reason: 'completed',
                message: 'Finished 2 steps early: GOR threshold reached.',
                completedSteps: 2,
                terminationSummary: 'GOR threshold reached.',
            },
        });
        expect(record.stop).toEqual({
            reason: 'completed',
            message: 'Finished 2 steps early: GOR threshold reached.',
            completedSteps: 2,
            terminationSummary: 'GOR threshold reached.',
        });
    });
});
