# shellcheck shell=bash
# The self-built, pinned OPM that every compositional OPM reference uses (#166). Source it; do not
# run it.
#
# The compositional fixtures come from OPM 2026.04: the PTFlash harnesses compile against its
# headers, and `flowexp_comp` is built from its source. That OPM is built from source at the commits
# below and installed into its own prefix, with its own libraries, so the system's OPM packages
# (which follow the current release for black-oil `flow`, now 2026.10) can neither replace nor
# shadow it. An apt upgrade on 2026-11-29 did exactly that to the earlier package-linked build.
#
# Build it once with `bash tools/opm_compositional/build-flowexp-comp.sh`.
#
# Defines:
#   OPM_RELEASE, OPM_*_COMMIT   the pinned revisions
#   OPM_BUILD_DIR               where the sources and build trees live (default ../ressim-opm-build)
#   OPM_PREFIX                  the private install prefix
#   FLOWEXP_COMP                the binary (an existing FLOWEXP_COMP in the environment wins)
#   OPM_SUMMARY, OPM_CONVERTECL the prefix's `summary` and `convertECL`, which every reference run
#                               calls by these absolute paths, never by name from PATH
#   OPM_HARNESS_CXXFLAGS        flags for the header-only PTFlash harnesses
# and the functions `opm_require_prefix`, `opm_binary_loads` and `opm_runtime_loads`. Every path
# is canonical (GNU `realpath -m`): a relative OPM_BUILD_DIR or FLOWEXP_COMP is resolved against the
# directory this is sourced from, before any runner changes into its scratch directory, and `..`
# or a symlink in an override names the same prefix as its plain spelling.

OPM_RELEASE="2026.04"
OPM_COMMON_COMMIT="0ea62974f24d70fc2b3e30d6aae8b76ef000dac1"
OPM_GRID_COMMIT="d6a1a35c3d770fe50073b9ed866bbec740c8faac"
OPM_SIMULATORS_COMMIT="b82f21dba405286c4c4446614dd3bf9cdebf7a2c"
OPM_TAG="release/${OPM_RELEASE}/final"
export OPM_RELEASE OPM_TAG OPM_COMMON_COMMIT OPM_GRID_COMMIT OPM_SIMULATORS_COMMIT

# "$1" made canonical: absolute against the current directory, `.`, `..` and symlinks resolved,
# without requiring that it exists yet. The prefix is recorded in the build trees' CMake caches
# and compared there, so two spellings of one directory must give one string.
_opm_absolute() {
    realpath -m -- "$1"
}

_opm_env_root="$(_opm_absolute "$(dirname "${BASH_SOURCE[0]}")/../..")"
OPM_BUILD_DIR="$(_opm_absolute "${OPM_BUILD_DIR:-${_opm_env_root}/../ressim-opm-build}")"
OPM_PREFIX="${OPM_BUILD_DIR}/install-${OPM_RELEASE}"
OPM_STAMP="${OPM_PREFIX}/ressim-opm-commits"
FLOWEXP_COMP="$(_opm_absolute "${FLOWEXP_COMP:-${OPM_BUILD_DIR}/opm-simulators/build/bin/flowexp_comp}")"
# The reference extraction reads summaries and restarts through these. They are named by absolute
# path, not found on PATH: with the prefix's copies missing, PATH would fall through to the system
# OPM's (`/usr/bin/summary`, linked to whatever release apt installed), and the run would still
# claim the pinned build.
OPM_SUMMARY="${OPM_PREFIX}/bin/summary"
OPM_CONVERTECL="${OPM_PREFIX}/bin/convertECL"
export OPM_BUILD_DIR OPM_PREFIX FLOWEXP_COMP OPM_SUMMARY OPM_CONVERTECL

# -std=c++20 is required, not preferred: opm/material/Constants.hpp and PolynomialUtils.hpp use
# std::numbers, and dune/common/std/algorithm.hh hard-errors without three-way comparison. The
# prefix comes first and /usr/include is never named, so the system's OPM headers cannot be picked
# up ahead of the pinned ones; gcc searches /usr/include itself, last.
OPM_HARNESS_CXXFLAGS=(-std=c++20 -O2 -I"${OPM_PREFIX}/include" -I/usr/include/dune)

# The stamp the build script writes once all three modules are installed.
opm_expected_stamp() {
    printf 'opm-common %s\nopm-grid %s\nopm-simulators %s\n' \
        "${OPM_COMMON_COMMIT}" "${OPM_GRID_COMMIT}" "${OPM_SIMULATORS_COMMIT}"
}

# Fail unless the pinned OPM is installed in the private prefix.
opm_require_prefix() {
    if [ ! -f "${OPM_STAMP}" ] || [ "$(cat "${OPM_STAMP}")" != "$(opm_expected_stamp)" ]; then
        echo "FAIL: the pinned OPM ${OPM_RELEASE} is not installed in ${OPM_PREFIX}." >&2
        echo "      Build it with: bash tools/opm_compositional/build-flowexp-comp.sh" >&2
        return 1
    fi
}

# True when "$1" loads and every OPM library it needs resolves inside the private prefix.
opm_binary_loads() {
    local binary="$1" libs
    [ -x "${binary}" ] || return 1
    libs="$(ldd "${binary}" 2>/dev/null)" || return 1
    if grep -q "not found" <<<"${libs}"; then
        return 1
    fi
    if grep -E "libopm[a-z]*\.so" <<<"${libs}" | grep -vq "${OPM_PREFIX}/"; then
        return 1
    fi
}

# True when the binary and both helpers a reference run needs load from the private prefix. On
# failure it names the first one that does not.
opm_runtime_loads() {
    local program
    for program in "${FLOWEXP_COMP}" "${OPM_SUMMARY}" "${OPM_CONVERTECL}"; do
        if ! opm_binary_loads "${program}"; then
            echo "not usable: ${program} (missing, not loadable, or linked to an OPM library outside ${OPM_PREFIX})" >&2
            return 1
        fi
    done
}
