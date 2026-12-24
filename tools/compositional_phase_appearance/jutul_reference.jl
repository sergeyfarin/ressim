# #218's fallback trajectory reference: JutulDarcy on the phase-appearance ladder. Run by
# jutul_reference.py, which writes the committed fixture:
#
#   julia +1.12 --project=tools/jutul tools/compositional_phase_appearance/jutul_reference.jl OUT.json
#
# JutulDarcy shares no code with OPM or ResSim. The same cell, fluids, relative permeability table, connection factor and timesteps as the
# engine (all read from study.json), one backward-Euler step per requested step.
using JutulDarcy, JSON
using JutulDarcy.MultiComponentFlash
using JutulDarcy.Jutul
const MCF = JutulDarcy.MultiComponentFlash

const STUDY = JSON.parsefile(joinpath(@__DIR__, "..", "..", "opm", "compositional", "depletion",
    "appearance", "study.json"))
const PAYLOAD = STUDY["payload"]
const T = STUDY["temperature_c"] + 273.15
const DAY = 86400.0
# ResSim's wells carry no wellbore storage; see water_injection_reference.jl.
const WELL_VOLUME_M3 = 1e-4

function run(fluid, variant, split)
    rows = STUDY["fluids"][fluid]
    mw = [r["molar_mass_g"]/1000 for r in rows]
    props = [MolecularProperty(r["molar_mass_g"]/1000, r["pc_bar"]*1e5, r["tc_k"],
        r["vc_m3_per_kmol"]/1000, r["acentric"]) for r in rows]
    names = [r["id"] for r in rows]
    eos = GenericCubicEOS(MultiComponentMixture(props, names = names), PengRobinson())
    grid = PAYLOAD["grid"]
    mesh = CartesianMesh((1, 1, 1), (grid["dx_m"], grid["dy_m"], grid["dz_m"]))
    domain = reservoir_domain(mesh, porosity = grid["porosity"],
        permeability = grid["permeability_md"]*9.869233e-16, temperature = T)
    # m³·cP/(day·bar) -> SI
    wi = PAYLOAD["wells"][1]["completions"][1]["well_index"]/(DAY*1e8)
    well = setup_well(domain, 1, name = :Producer, WI = [wi], simple_well = true,
        volumes = [WELL_VOLUME_M3])
    sys = MultiPhaseCompositionalSystemLV(eos, (LiquidPhase(), VaporPhase()),
        reference_densities = (1.0, 1.0))
    model, parameters = setup_reservoir_model(domain, sys, wells = [well], extra_out = true)
    # Jutul tabulates each curve on its own phase's saturation.
    table = PAYLOAD["relperm"]
    sl = Float64.(table["liquid_saturation"])
    kr = JutulDarcy.ReservoirRelativePermeabilities(
        og = PhaseRelativePermeability(sl, Float64.(table["kr_liquid"]), label = :og),
        g = PhaseRelativePermeability(reverse(1.0 .- sl), reverse(Float64.(table["kr_vapour"])),
            label = :g))
    model = replace_variables!(model, RelativePermeabilities = kr)
    append!(model[:Reservoir].output_variables,
        [:Saturations, :OverallMoleFractions, :TotalMasses])
    p0 = PAYLOAD["initial_pressure_bar"]
    initial = setup_reservoir_state(model, Pressure = p0*1e5,
        OverallMoleFractions = Float64.(PAYLOAD["initial_composition"]))
    control = Dict(:Producer =>
        ProducerControl(BottomHolePressureTarget(variant["bhp_bar"]*1e5)))
    forces = setup_reservoir_forces(model, control = control)
    dt = Float64[]
    for b in variant["batches"]
        append!(dt, fill(b["dt_days"]/split*DAY, b["steps"]*split))
    end
    # One cell: Jutul's multigrid preconditioner returns NaN on it, ILU(0) is exact. The step
    # growth limit is lifted because the schedule jumps from 0.025 d to 1 d.
    result = simulate_reservoir(initial, model, dt, parameters = parameters, forces = forces,
        info_level = -1, timesteps = :none, linear_solver = :gmres,
        precond = :ilu0, rtol = 1e-12, tol_cnv_well = 1e-4, tol_mb_well = 1e-4,
        tol_cnv = 1e-10, tol_mb = 1e-11, timestep_max_increase = 1e3,
        max_nonlinear_iterations = 40, failure_cuts_timestep = false, error_on_incomplete = false)
    moles(s) = vec(s[:TotalMasses])./mw
    states = [Dict("p" => s[:Pressure][1]/1e5, "sg" => s[:Saturations][2, 1],
        "z" => vec(s[:OverallMoleFractions]), "moles" => moles(s)) for s in result.states]
    # The single-phase cell's moles before the first step, from the same equation of state.
    z0 = Float64.(PAYLOAD["initial_composition"])
    volume = grid["dx_m"]*grid["dy_m"]*grid["dz_m"]*grid["porosity"]
    zf = MCF.mixture_compressibility_factor(eos, (p = p0*1e5, T = T, z = z0))
    initial_moles = volume*p0*1e5/(zf*MCF.IDEAL_GAS_CONSTANT*T).*z0
    # More than one ministep would mean Jutul cut a step and is no longer at the matched timestep.
    ministeps = [length(r[:ministeps]) for r in result.result.reports]
    return Dict("fluid" => fluid, "variant" => variant["key"], "split" => split,
        "steps_requested" => length(dt), "states" => states,
        "worst_ministeps" => maximum(ministeps), "initial_moles" => initial_moles)
end

runs = [run(f, v, n) for f in ("deck", "pinned") for v in STUDY["variants"]
        for n in STUDY["levels"]]
open(ARGS[1], "w") do io
    JSON.print(io, Dict("jutuldarcy" => string(pkgversion(JutulDarcy)),
        "julia" => string(VERSION), "runs" => runs))
end
