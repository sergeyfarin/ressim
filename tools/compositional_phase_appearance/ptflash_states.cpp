// OPM PTFlash as a small command-line oracle for #218: the saturation pressure of a mixture, and
// single flashes at given (p, T, z).
//
// The fluid system is the one `flowexp_comp` runs, `Opm::GenericOilGasWaterFluidSystem`, with the
// component table read from the command line's fluid file, so it can hold either the committed
// deck's constants or the pinned ternary's. `tools/opm_compositional/ptflash_harness.cpp` can
// only do the second: its `ThreeComponentFluidSystem` hard-codes rounder critical constants, which
// move this mixture's saturation pressure by more than #218's 0.05 bar band.
//
// Every number comes out of OPM's Peng-Robinson EOS and PTFlash; no property is defined here.
//
// Usage: ptflash_states FLUID.txt saturation P_SINGLE_PA P_TWO_PA T_K Z1 Z2 Z3
//        ptflash_states FLUID.txt flash            (reads "p_pa T_k z1 z2 z3" lines on stdin)
// FLUID.txt: one line per component, "name molar_mass Tc_K pc_Pa Vc_m3_per_kmol acentric".

// OPM's EOS headers call assert() without including <cassert>; asserts stay enabled.
#include <cassert>

#include <opm/input/eclipse/EclipseState/Compositional/CompositionalConfig.hpp>
#include <opm/material/constraintsolvers/PTFlash.hpp>
#include <opm/material/densead/Evaluation.hpp>
#include <opm/material/densead/Math.hpp>
#include <opm/material/fluidstates/CompositionalFluidState.hpp>
#include <opm/material/fluidsystems/GenericOilGasWaterFluidSystem.hpp>

#include <array>
#include <cmath>
#include <cstdio>
#include <fstream>
#include <iostream>
#include <sstream>
#include <stdexcept>
#include <string>

using Scalar = double;
constexpr int NC = 3;
using FluidSystem = Opm::GenericOilGasWaterFluidSystem<Scalar, NC, false>;
using Eval = Opm::DenseAd::Evaluation<Scalar, NC>;
using FluidState = Opm::CompositionalFluidState<Eval, FluidSystem>;
constexpr int OIL = FluidSystem::oilPhaseIdx;
constexpr int GAS = FluidSystem::gasPhaseIdx;
const auto PR = Opm::CompositionalConfig::EOSType::PR;
using Vec = Dune::FieldVector<Eval, NC>;
using Z = std::array<Scalar, NC>;

// PTFlash's own single-phase threshold on Michelsen's trial sum is 1 + 1e-5. `checkStability_` is
// protected; exposing it lets the vapour trial's sum be read, so the thermodynamic saturation
// pressure (sum exactly 1) can be told apart from the one OPM's threshold implies.
struct Flash : Opm::PTFlash<Scalar, FluidSystem> {
    using Base = Opm::PTFlash<Scalar, FluidSystem>;
    using Base::checkStability_;
    using Base::phaseStabilityTest_;
};

static Scalar wilson(int i, Scalar p, Scalar t)
{
    return std::exp(5.3727 * (1.0 + FluidSystem::acentricFactor(i))
                    * (1.0 - FluidSystem::criticalTemperature(i) / t))
        * (FluidSystem::criticalPressure(i) / p);
}

static FluidState seed(Scalar p, Scalar t, const Z& z)
{
    FluidState fs;
    fs.setTemperature(Eval::createConstant(t));
    const Eval pressure = Eval::createVariable(p, 0);
    fs.setPressure(OIL, pressure);
    fs.setPressure(GAS, pressure);
    Eval last = Eval::createConstant(z[NC - 1]);
    for (int i = 0; i + 1 < NC; ++i) {
        fs.setMoleFraction(i, Eval::createVariable(z[i], 1 + i));
        last.setDerivative(1 + i, -1.0);
    }
    fs.setMoleFraction(NC - 1, last);
    fs.setLvalue(Eval::createConstant(-1.0));  // run the stability test, no warm start
    for (int i = 0; i < NC; ++i) {
        fs.setKvalue(i, Eval::createConstant(wilson(i, p, t)));
    }
    return fs;
}

static bool stable(Scalar p, Scalar t, const Z& z)
{
    FluidState fs = seed(p, t, z);
    Vec k, zv;
    for (int i = 0; i < NC; ++i) {
        k[i] = wilson(i, p, t);
        zv[i] = z[i];
    }
    bool is_stable = false;
    Flash::phaseStabilityTest_(is_stable, k, fs, zv, PR, 0);
    return is_stable;
}

// Michelsen's sum for the vapour-like trial, started from the K values of a two-phase
// neighbour rather than Wilson's: near the boundary it is just above or below one.
static Scalar vapour_sum(Scalar p, Scalar t, const Z& z)
{
    FluidState fs = seed(p, t, z);
    Vec k, y, zv;
    for (int i = 0; i < NC; ++i) {
        k[i] = wilson(i, p, t);
        zv[i] = z[i];
    }
    bool trivial = false;
    Eval sum = 0.0;
    Flash::checkStability_(fs, trivial, k, y, sum, zv, /*isGas=*/true, PR, 0);
    if (trivial) {
        throw std::runtime_error("the vapour trial collapsed to the feed");
    }
    return sum.value();
}

template <class SinglePhase>
static std::array<Scalar, 2> bisect(Scalar single, Scalar two, SinglePhase&& is_single)
{
    if (!is_single(single) || is_single(two)) {
        throw std::runtime_error("the given pressures do not bracket the saturation pressure");
    }
    while (std::abs(single - two) > 1e-3) {  // Pa: 1e-8 bar
        const Scalar mid = 0.5 * (single + two);
        (is_single(mid) ? single : two) = mid;
    }
    return {single, two};
}

static void load_fluid(const char* path)
{
    std::ifstream in(path);
    std::string line;
    FluidSystem::init();
    int count = 0;
    while (std::getline(in, line)) {
        std::istringstream row(line);
        std::string name;
        Scalar mw, tc, pc, vc, acf;
        if (!(row >> name >> mw >> tc >> pc >> vc >> acf)) {
            throw std::runtime_error("bad fluid row: " + line);
        }
        FluidSystem::addComponent(FluidSystem::ComponentParam{name, mw, tc, pc, vc, acf});
        ++count;
    }
    if (count != NC) {
        throw std::runtime_error("the fluid file must have three components");
    }
}

static void flash_line(Scalar p, Scalar t, const Z& z)
{
    for (const char* method : {"ssi+newton", "ssi"}) {
        FluidState fs = seed(p, t, z);
        try {
            const bool single = Flash::solve(fs, method, 1e-9, PR, 0);
            const Scalar l = fs.L().value();
            FluidSystem::template ParameterCache<Eval> cache(PR);
            std::array<Scalar, 2> vm;
            for (int ph : {OIL, GAS}) {
                cache.updatePhase(fs, ph);
                vm[ph] = cache.molarVolume(ph).value();
            }
            std::printf("{\"status\":\"ok\",\"method\":\"%s\",\"single_phase\":%s,\"L\":%.17g,"
                        "\"x\":[%.17g,%.17g,%.17g],\"y\":[%.17g,%.17g,%.17g],"
                        "\"vm_liquid\":%.17g,\"vm_vapour\":%.17g}\n",
                        method, single ? "true" : "false", l, fs.moleFraction(OIL, 0).value(),
                        fs.moleFraction(OIL, 1).value(), fs.moleFraction(OIL, 2).value(),
                        fs.moleFraction(GAS, 0).value(), fs.moleFraction(GAS, 1).value(),
                        fs.moleFraction(GAS, 2).value(), vm[OIL], vm[GAS]);
            return;
        } catch (const std::exception&) {
            continue;  // the next method; a state neither resolves is reported as failed
        }
    }
    std::printf("{\"status\":\"failed\"}\n");
}

int main(int argc, char** argv)
try {
    if (argc < 3) {
        throw std::runtime_error("usage: ptflash_states FLUID.txt {saturation ...|flash}");
    }
    load_fluid(argv[1]);
    const std::string mode = argv[2];
    if (mode == "flash") {
        Scalar p, t;
        Z z;
        while (std::cin >> p >> t >> z[0] >> z[1] >> z[2]) {
            flash_line(p, t, z);
        }
        return 0;
    }
    if (mode != "saturation" || argc != 9) {
        throw std::runtime_error("saturation takes P_SINGLE_PA P_TWO_PA T_K Z1 Z2 Z3");
    }
    const Scalar single = std::stod(argv[3]), two = std::stod(argv[4]), t = std::stod(argv[5]);
    const Z z{std::stod(argv[6]), std::stod(argv[7]), std::stod(argv[8])};
    const auto verdict = bisect(single, two, [&](Scalar p) { return stable(p, t, z); });
    const auto exact = bisect(single, two, [&](Scalar p) { return vapour_sum(p, t, z) <= 1.0; });
    std::printf("{\"stability_verdict_pa\":[%.17g,%.17g],\"trial_sum_one_pa\":[%.17g,%.17g]}\n",
                verdict[0], verdict[1], exact[0], exact[1]);
    return 0;
} catch (const std::exception& e) {
    std::cerr << "ptflash_states: " << e.what() << "\n";
    return 1;
}
