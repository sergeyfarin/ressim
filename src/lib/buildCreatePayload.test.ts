import { describe, it, expect } from 'vitest'
import { buildCreatePayloadFromState } from './buildCreatePayload'
import type { SimulatorCreatePayload } from './simulator-types'
import { buildCompositionalCase, isCompositionalCreate } from './compositional/createPayload';

describe('buildCreatePayloadFromState', () => {
  it('produces perms arrays of length nz for uniform permMode', () => {
    const payload = buildCreatePayloadFromState({
      nx: 2, ny: 2, nz: 3,
      permMode: 'uniform',
      uniformPermX: 123,
      uniformPermY: 456,
      uniformPermZ: 7,
    }) as SimulatorCreatePayload

    expect(payload.permsX).toHaveLength(3)
    expect(payload.permsY).toHaveLength(3)
    expect(payload.permsZ).toHaveLength(3)
    expect(payload.permsX.every((v) => v === 123)).toBe(true)
    expect(payload.permsY.every((v) => v === 456)).toBe(true)
    expect(payload.permsZ.every((v) => v === 7)).toBe(true)
  })

  it('accepts perLayer arrays and preserves values', () => {
    const payload = buildCreatePayloadFromState({
      nx: 2, ny: 2, nz: 2,
      permMode: 'perLayer',
      layerPermsX: [1, 2],
      layerPermsY: [3, 4],
      layerPermsZ: [5, 6],
    }) as SimulatorCreatePayload

    expect(payload.permsX).toEqual([1, 2])
    expect(payload.permsY).toEqual([3, 4])
    expect(payload.permsZ).toEqual([5, 6])
  })

  it('coerces string/undefined inputs into numeric defaults', () => {
    const payload = buildCreatePayloadFromState({
      nx: '4' as unknown as number,
      ny: '3' as unknown as number,
      nz: '2' as unknown as number,
      permMode: 'uniform',
      uniformPermX: '10' as unknown as number,
    }) as SimulatorCreatePayload

    expect(payload.nx).toBe(4)
    expect(payload.ny).toBe(3)
    expect(payload.nz).toBe(2)
    expect(payload.permsX.every((v) => v === 10)).toBe(true)
  })

  it('returns required numeric and boolean fields', () => {
    const payload = buildCreatePayloadFromState({ nx: 1, ny: 1, nz: 1 }) as SimulatorCreatePayload
    expect(typeof payload.initialPressure).toBe('number')
    expect(typeof payload.initialSaturation).toBe('number')
    expect(typeof payload.capillaryEnabled).toBe('boolean')
    expect(Array.isArray(payload.permsX)).toBe(true)
  })

  it('defaults the producer to the opposite j-boundary when producerJ is implicit', () => {
    const payload = buildCreatePayloadFromState({
      nx: 5,
      ny: 4,
      nz: 1,
      producerI: 4,
    }) as SimulatorCreatePayload

    expect(payload.producerJ).toBe(3)
  })

  it('passes through optional surface-rate targets', () => {
    const payload = buildCreatePayloadFromState({
      nx: 1,
      ny: 1,
      nz: 1,
      targetInjectorSurfaceRate: 12,
      targetProducerSurfaceRate: 34,
    }) as SimulatorCreatePayload

    expect(payload.targetInjectorSurfaceRate).toBe(12)
    expect(payload.targetProducerSurfaceRate).toBe(34)
  })

  it('does not let unset surface targets override positive reservoir-rate well schedules', () => {
    const payload = buildCreatePayloadFromState({
      nx: 3,
      ny: 3,
      nz: 1,
      injectorEnabled: false,
      producerControlMode: 'rate',
      targetProducerRate: 100,
      targetProducerSurfaceRate: 0,
    }) as SimulatorCreatePayload

    expect(payload.wells?.[0]?.schedule).toMatchObject({
      controlMode: 'rate',
      targetRate: 100,
    })
    expect(payload.wells?.[0]?.schedule?.targetSurfaceRate).toBeUndefined()
  })

  it('defaults fimEnabled to false and preserves explicit FIM opt-in', () => {
    const defaultPayload = buildCreatePayloadFromState({
      nx: 1,
      ny: 1,
      nz: 1,
    }) as SimulatorCreatePayload

    const enabledPayload = buildCreatePayloadFromState({
      nx: 1,
      ny: 1,
      nz: 1,
      fimEnabled: true,
    }) as SimulatorCreatePayload

    expect(defaultPayload.fimEnabled).toBe(false)
    expect(enabledPayload.fimEnabled).toBe(true)
  })

  it('preserves zero water relperm max for immobile-water cases', () => {
    const payload = buildCreatePayloadFromState({
      nx: 1,
      ny: 1,
      nz: 1,
      k_rw_max: 0,
    }) as SimulatorCreatePayload

    expect(payload.k_rw_max).toBe(0)
  })

  it('clones tabular three-phase SCAL inputs', () => {
    const scalTables = {
      swof: [{ sw: 0.12, krw: 0, krow: 1, pcow: 0 }],
      sgof: [{ sg: 0, krg: 0, krog: 1, pcog: 0 }],
    }
    const payload = buildCreatePayloadFromState({
      nx: 1,
      ny: 1,
      nz: 1,
      scalTables,
    }) as SimulatorCreatePayload

    expect(payload.scalTables).toEqual({
      swof: [{ sw: 0.12, krw: 0, krow: 1, pcow: 0 }],
      sgof: [{ sg: 0, krg: 0, krog: 1, pcog: 0 }],
    })
    expect(payload.scalTables?.swof).not.toBe(scalTables.swof)
  })

  it('preserves explicit gas redissolution disable flag', () => {
    const payload = buildCreatePayloadFromState({
      nx: 1,
      ny: 1,
      nz: 1,
      gasRedissolutionEnabled: false,
    }) as SimulatorCreatePayload

    expect(payload.gasRedissolutionEnabled).toBe(false)
  })

  it('clones termination policy metadata for worker consumption', () => {
    const payload = buildCreatePayloadFromState({
      nx: 1,
      ny: 1,
      nz: 1,
      terminationPolicy: {
        mode: 'any',
        conditions: [{ kind: 'watercut-threshold', value: 0.01, scope: 'producer' }],
      },
    }) as SimulatorCreatePayload

    expect(payload.terminationPolicy).toEqual({
      mode: 'any',
      conditions: [{ kind: 'watercut-threshold', value: 0.01, scope: 'producer' }],
    })
  })

  it('synthesizes explicit well definitions with stable ids from legacy fields', () => {
    const payload = buildCreatePayloadFromState({
      nx: 10,
      ny: 10,
      nz: 3,
      producerI: 9,
      producerJ: 9,
      producerKLayers: [2],
      injectorI: 0,
      injectorJ: 0,
      injectorKLayers: [0],
      injectorControlMode: 'rate',
      producerControlMode: 'rate',
      targetInjectorSurfaceRate: 200,
      targetProducerSurfaceRate: 100,
      injectorEnabled: true,
    }) as SimulatorCreatePayload

    expect(payload.wells).toEqual([
      {
        id: 'producer-main',
        injector: false,
        bhp: 100,
        wellRadius: 0.1,
        skin: 0,
        completions: [{ i: 9, j: 9, k: 2 }],
        schedule: {
          controlMode: 'rate',
          targetRate: 350,
          targetSurfaceRate: 100,
          bhpLimit: 100, // its configured BHP is its floor under rate control (#250)
          enabled: true,
        },
      },
      {
        id: 'injector-main',
        injector: true,
        bhp: 500,
        wellRadius: 0.1,
        skin: 0,
        completions: [{ i: 0, j: 0, k: 0 }],
        schedule: {
          controlMode: 'rate',
          targetRate: 350,
          targetSurfaceRate: 200,
          bhpLimit: undefined,
          enabled: true,
        },
      },
    ])
  })

  // The payload is handed to Worker.postMessage, which structured-clones it.
  // Svelte 5 $state values are deep Proxies and structured cloning rejects them
  // with a DataCloneError, so every array reaching the payload must be detached
  // from the caller's state. Proxy stands in for a $state proxy here.
  describe('structured-clone safety', () => {
    const proxied = <T extends object>(value: T): T => new Proxy(value, {})

    it('detaches per-cell permeability fields from the caller', () => {
      const fieldPermX = [1, 2, 3, 4]
      const payload = buildCreatePayloadFromState({
        nx: 2, ny: 2, nz: 1,
        permMode: 'field',
        fieldPermX: proxied(fieldPermX),
        fieldPermY: proxied([5, 6, 7, 8]),
        fieldPermZ: proxied([9, 10, 11, 12]),
      }) as SimulatorCreatePayload

      expect(payload.fieldPermX).toEqual([1, 2, 3, 4])
      expect(payload.fieldPermX).not.toBe(fieldPermX)
      expect(() => structuredClone(payload.fieldPermX)).not.toThrow()
    })

    it('produces a fully cloneable payload from proxied array inputs', () => {
      const payload = buildCreatePayloadFromState({
        nx: 2, ny: 2, nz: 2,
        permMode: 'field',
        fieldPermX: proxied([1, 2, 3, 4, 5, 6, 7, 8]),
        fieldPermY: proxied([1, 2, 3, 4, 5, 6, 7, 8]),
        fieldPermZ: proxied([1, 2, 3, 4, 5, 6, 7, 8]),
        layerPermsX: proxied([1, 2]),
        layerPermsY: proxied([3, 4]),
        layerPermsZ: proxied([5, 6]),
        cellDzPerLayer: proxied([10, 12]),
        producerKLayers: proxied([0, 1]),
        injectorKLayers: proxied([0]),
        pvtMode: 'black-oil',
        pvtTable: proxied([
          proxied({ p_bar: 100, rs_m3m3: 50, bo_m3m3: 1.2, mu_o_cp: 1.0, bg_m3m3: 0.01, mu_g_cp: 0.02 }),
        ]),
      }) as SimulatorCreatePayload

      expect(() => structuredClone(payload)).not.toThrow()
    })
  })
})

describe('the fluid-model discriminator', () => {
  it('is absent when the scenario does not ask for it', () => {
    const payload = buildCreatePayloadFromState({ nx: 5 });
    expect('fluidModel' in payload).toBe(false);
    expect('compositional' in payload).toBe(false);
  });

  it('passes a compositional case through', () => {
    // The builder is an allow-list, so this is the test that stops the case being dropped.
    const compositional = buildCompositionalCase({
      fluid: 'pinned-ternary',
      cells: 5,
      cellDxM: 60,
      cellDyM: 6,
      cellDzM: 6,
      porosity: 0.1,
      permeabilityMd: 100,
      initialPressureBar: 75,
      initialComposition: [0.1, 0.3, 0.6],
      relperm: { model: 'linear' },
      wells: [],
    });
    const payload = buildCreatePayloadFromState({
      nx: 5,
      fluidModel: 'compositional',
      compositional,
    });
    expect(payload.fluidModel).toBe('compositional');
    expect(payload.compositional).toEqual(compositional);
    expect(isCompositionalCreate(payload)).toBe(true);
  });
});
