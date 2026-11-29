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
#   OPM_HARNESS_CXXFLAGS        flags for the header-only PTFlash harnesses
#   PATH                        with the prefix's `convertECL`, `summary`, ... first
# and the functions `opm_require_prefix` and `opm_binary_loads`.

OPM_RELEASE="2026.04"
OPM_COMMON_COMMIT="0ea62974f24d70fc2b3e30d6aae8b76ef000dac1"
OPM_GRID_COMMIT="d6a1a35c3d770fe50073b9ed866bbec740c8faac"
OPM_SIMULATORS_COMMIT="b82f21dba405286c4c4446614dd3bf9cdebf7a2c"
OPM_TAG="release/${OPM_RELEASE}/final"
export OPM_RELEASE OPM_TAG OPM_COMMON_COMMIT OPM_GRID_COMMIT OPM_SIMULATORS_COMMIT

_opm_env_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
OPM_BUILD_DIR="${OPM_BUILD_DIR:-$(cd "${_opm_env_root}/.." && pwd)/ressim-opm-build}"
OPM_PREFIX="${OPM_BUILD_DIR}/install-${OPM_RELEASE}"
OPM_STAMP="${OPM_PREFIX}/ressim-opm-commits"
FLOWEXP_COMP="${FLOWEXP_COMP:-${OPM_BUILD_DIR}/opm-simulators/build/bin/flowexp_comp}"
export PATH="${OPM_PREFIX}/bin:${PATH}"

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
