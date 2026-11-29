#!/usr/bin/env bash
set -euo pipefail

# Print what opm-common makes of a deck: the connection transmissibility factors (with the well
# index they imply in ResSim's units), the wellbore radius and equivalent radius, and the SGOF
# table evaluated wherever you ask.
#
# This is the tool that settled C12's connection-rate forensics — see
# docs/COMPOSITIONAL_C12_FORENSICS.md §2. It exists because comparing against a reimplementation
# of Peaceman verifies the formula in the plan, not the number the reference used.
#
# Usage:  bash tools/opm_compositional/deck-probe.sh <deck> [Sg ...]
#   e.g.  bash tools/opm_compositional/deck-probe.sh \
#             opm/compositional/depletion/bhp/DEPLETION.DATA 0.1871 0.22794

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
bin="$(mktemp -d)/deck_probe"
trap 'rm -rf "$(dirname "${bin}")"' EXIT

# The pinned, self-built opm-common, never the system's (#166).
# shellcheck source=tools/opm_compositional/opm-env.sh
source "${here}/opm-env.sh"
opm_require_prefix

# opm-common is a static library here, so its own link dependencies are named too; they are the
# INTERFACE_LINK_LIBRARIES of the installed `opmcommon` target.
"${CXX:-g++}" -std=c++20 -O2 -fopenmp -I"${OPM_PREFIX}/include" "${here}/deck_probe.cpp" \
    -o "${bin}" -L"${OPM_PREFIX}/lib" -lopmcommon -lcjson -lfmt -ldunecommon
"${bin}" "$@"
