#!/usr/bin/env bash
set -euo pipefail

# Build the pinned OPM the compositional references use, self-contained (#166).
#
# `flowexp_comp`, OPM's experimental compositional simulator, is the **trajectory oracle** the
# compositional plan's C12 requires. It is not packaged: `libopm-simulators-bin` ships only the
# black-oil `flow`, and Debian does not ship `opm-simulators/flowexperimental/comp/` either. The
# PTFlash harnesses need the same release's opm-common headers.
#
# Until #166 this script compiled `flowexp_comp` against the system's OPM packages. An apt upgrade to
# 2026.10 then removed the 2026.04 libraries it was linked against and a header the harness
# includes. So now all three modules - opm-common, opm-grid and opm-simulators - are built from
# source at the commits pinned in `opm-env.sh` and installed into a private prefix. opm-common and
# opm-grid build as static libraries, so `flowexp_comp`, `convertECL` and `summary` load no OPM
# shared library at all; the RPATH settings only matter if that ever changes. The system's OPM
# packages are neither used nor able to shadow it. Dune, Boost, fmt and the other third-party
# libraries still come from the system.
#
# Everything that could change a result is pinned. Build once; the prefix is reused, and a re-run
# rebuilds only what is missing.
#
# Usage:  bash tools/opm_compositional/build-flowexp-comp.sh
#   OPM_BUILD_DIR   where to build (default ../ressim-opm-build, OUTSIDE the repository: about 1 GB
#                   of sources and build trees, none of which belongs in git; ~18 min on 8 cores)
#   OPM_BUILD_JOBS  parallel compile jobs (default: nproc)

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=tools/opm_compositional/opm-env.sh
source "${here}/opm-env.sh"
jobs="${OPM_BUILD_JOBS:-$(nproc)}"
mkdir -p "${OPM_BUILD_DIR}"

# Clone each module at the pinned tag, and refuse any other revision.
checkout() {
    local module="$1" commit="$2" src="${OPM_BUILD_DIR}/$1"
    if [ ! -d "${src}/.git" ]; then
        echo "cloning ${module} at ${OPM_TAG}" >&2
        git -c advice.detachedHead=false clone --quiet --depth 1 --branch "${OPM_TAG}" \
            "https://github.com/OPM/${module}.git" "${src}"
    fi
    local actual
    actual="$(git -C "${src}" rev-parse HEAD)"
    if [ "${actual}" != "${commit}" ]; then
        echo "FAIL: ${src} is at ${actual}, expected ${commit} (${OPM_TAG})." >&2
        echo "      Refusing to build against an unpinned revision." >&2
        exit 1
    fi
}
checkout opm-common "${OPM_COMMON_COMMIT}"
checkout opm-grid "${OPM_GRID_COMMIT}"
checkout opm-simulators "${OPM_SIMULATORS_COMMIT}"

# The pinned commit is not enough: the working tree must be that commit. A modified, added or
# Git-ignored source file would be built while the stamp names only the official revision, so
# ignored files count too (a stray `config.h` is picked up by the compiler whether or not Git
# tracks it), and so does an index entry flagged assume-unchanged or skip-worktree, which hides
# an edit from `git status`. The one change allowed is the scripted CMakeLists.txt patch below,
# checked for its exact content separately. Build trees (`build/`) are not sources.
#
# Each Git inspection is run on its own and its exit status checked before its output is filtered:
# a failing `git status` prints nothing on stdout, which would otherwise read as a clean tree.
verify_source() {
    local module="$1" allowed="${2:-}" src="${OPM_BUILD_DIR}/$1" status index changes hidden
    if ! status="$(git -C "${src}" status --porcelain --ignored=matching --untracked-files=all)" ||
        ! index="$(git -C "${src}" ls-files -v)"; then
        echo "FAIL: Git could not inspect ${src}, so it cannot be verified as ${OPM_TAG}." >&2
        echo "      Refusing to build or stamp an unverified source tree." >&2
        exit 1
    fi
    changes="$(grep -vE '^(\?\?|!!) build/' <<<"${status}" || true)"
    if [ -n "${allowed}" ]; then
        changes="$(grep -vxF " M ${allowed}" <<<"${changes}" || true)"
    fi
    hidden="$(grep -v '^H ' <<<"${index}" | sed 's/^/hidden by the index: /' || true)"
    changes="$(printf '%s\n%s\n' "${changes}" "${hidden}" | sed '/^$/d')"
    if [ -n "${changes}" ]; then
        echo "FAIL: ${src} differs from ${OPM_TAG}:" >&2
        echo "${changes}" >&2
        echo "      Refusing to build or stamp a modified source tree. Restore it with" >&2
        echo "      git -C ${src} checkout -- . && git -C ${src} clean -fdx -e build/" >&2
        if [ -n "${hidden}" ]; then
            echo "      and clear the index flags with git update-index --no-assume-unchanged" >&2
            echo "      --no-skip-worktree on each file named." >&2
        fi
        exit 1
    fi
}
verify_source opm-common
verify_source opm-grid
verify_source opm-simulators CMakeLists.txt

# --- Three build-tree patches. None changes OPM's behaviour; all three exist because this is a
# --- targeted build of one executable in an environment that lacks some optional test dependencies.
#
#   1. `target_sources(test_* ...)` is unconditional, and the test targets do not exist when
#      BUILD_TESTING is off.
#   2. `install(TARGETS flow ...)` runs even when the `flow` target was not created.
#   3. `test_tuning_trgmbe` and `test_tuning_tsinit_nextstep` are added unconditionally and link
#      Boost::unit_test_framework, which `libboost-test-dev` provides and which is not installed
#      here. Guarding them avoids installing a system package for two tests unrelated to
#      `flowexp_comp`.
#
# The patched file is always derived from the pinned commit's own CMakeLists.txt, never from the
# file on disk. The file on disk must be either that pristine file or exactly the patched one:
# anything else is someone's edit, refused before it is overwritten. The pristine file is
# patched, the patched one is left alone, so a re-run neither stacks the patch nor touches the
# build. `check` only verifies, and runs again before the stamp.
cmake_patch() {
python3 - "$1" "${OPM_BUILD_DIR}/opm-simulators" <<'PY'
import os, re, subprocess, sys
mode, src = sys.argv[1:]
path = os.path.join(src, "CMakeLists.txt")
pristine = s = subprocess.run(["git", "-C", src, "show", "HEAD:CMakeLists.txt"],
                              check=True, capture_output=True, text=True).stdout

s = re.sub(
    r"^(\s*)target_sources\((test_[A-Za-z0-9_]+) PRIVATE \$<TARGET_OBJECTS:moduleVersion>\)$",
    r"\1if(TARGET \2)\n\1  target_sources(\2 PRIVATE $<TARGET_OBJECTS:moduleVersion>)\n\1endif()",
    s, flags=re.M)

s = s.replace("""  if (BUILD_FLOW)
    install(TARGETS flow DESTINATION bin)""",
"""  if (BUILD_FLOW AND TARGET flow)
    install(TARGETS flow DESTINATION bin)""")

old = """  opm_add_test(test_tuning_trgmbe
    ONLY_COMPILE
    SOURCES
      tests/test_tuning_TRGMBE.cpp
    LIBRARIES
      Boost::unit_test_framework
  )

  opm_add_test(test_tuning_tsinit_nextstep
    ONLY_COMPILE
    SOURCES
      tests/test_tuning_TSINIT_NEXTSTEP.cpp
     LIBRARIES
      Boost::unit_test_framework opmcommon
  )"""
new = """  # ResSim build-tree patch: these link Boost::unit_test_framework, which is not installed here
  # and is unrelated to flowexp_comp.
  if(TARGET Boost::unit_test_framework)
""" + "\n".join("  " + line if line.strip() else line for line in old.splitlines()) + """
  endif()"""
assert old in s, "the Boost test block moved; re-check the patch against this revision"
s = s.replace(old, new, 1)
with open(path) as f:
    current = f.read()
if current == s:
    print("patches already applied", file=sys.stderr)
elif mode == "apply" and current == pristine:
    with open(path, "w") as f:
        f.write(s)
    print("patches applied", file=sys.stderr)
else:
    sys.exit(f"FAIL: {path} is neither the pinned commit's file nor exactly its scripted patch.\n"
             f"      Refusing to overwrite or build an edit. Restore it with\n"
             f"      git -C {src} checkout -- CMakeLists.txt")
PY
}
cmake_patch apply

# A build tree configured against anything but the private prefix (the pre-#166 package-linked one)
# is discarded rather than reconfigured, because CMake caches every package location it found.
fresh_build_dir() {
    local build="$1"
    if [ -f "${build}/CMakeCache.txt" ] && ! grep -qxF \
        "RESSIM_PRIVATE_OPM_PREFIX:UNINITIALIZED=ResSim private OPM prefix: ${OPM_PREFIX}" \
        "${build}/CMakeCache.txt"; then
        echo "discarding ${build}: not configured against ${OPM_PREFIX}" >&2
        rm -rf "${build}"
    fi
}

# Configure and install one module into the prefix. SIBLING_SEARCH is off and the prefix is the
# only search root that names OPM, so CMake cannot fall back to the system's opm-common/opm-grid.
# The install RPATH points into the prefix, so installed programs and libraries resolve OPM there.
install_module() {
    local module="$1"; shift
    local src="${OPM_BUILD_DIR}/${module}" build="${OPM_BUILD_DIR}/${module}/build"
    fresh_build_dir "${build}"
    cmake -S "${src}" -B "${build}" \
        -DCMAKE_BUILD_TYPE=Release \
        -DCMAKE_INSTALL_PREFIX="${OPM_PREFIX}" \
        -DCMAKE_PREFIX_PATH="${OPM_PREFIX}" \
        -DCMAKE_INSTALL_RPATH="${OPM_PREFIX}/lib" \
        -DCMAKE_INSTALL_RPATH_USE_LINK_PATH=ON \
        -DSIBLING_SEARCH=OFF \
        -DBUILD_TESTING=OFF \
        -DOPM_ENABLE_PYTHON=OFF \
        -DRESSIM_PRIVATE_OPM_PREFIX="ResSim private OPM prefix: ${OPM_PREFIX}" \
        "$@"
    cmake --build "${build}" -j "${jobs}"
    cmake --install "${build}"
}

install_module opm-common -DENABLE_MOCKSIM=OFF -DOPM_ENABLE_EMBEDDED_PYTHON=OFF
install_module opm-grid


# opm-simulators: only `flowexp_comp` is built, in its build tree, not installed.
# OPM_COMPILE_COMPONENTS restricts the instantiated component counts. ResSim's V1 is N=2 and N=3,
# and every extra count is a substantial compile.
sim_build="${OPM_BUILD_DIR}/opm-simulators/build"
fresh_build_dir "${sim_build}"
cmake -S "${OPM_BUILD_DIR}/opm-simulators" -B "${sim_build}" \
    -DCMAKE_BUILD_TYPE=Release \
    -DCMAKE_PREFIX_PATH="${OPM_PREFIX}" \
    -DSIBLING_SEARCH=OFF \
    -DOPM_COMPILE_COMPONENTS="2;3" \
    -DOPM_ENABLE_PYTHON=OFF \
    -DBUILD_TESTING=OFF \
    -DRESSIM_PRIVATE_OPM_PREFIX="ResSim private OPM prefix: ${OPM_PREFIX}"
cmake --build "${sim_build}" --target flowexp_comp -j "${jobs}"

# Every OPM package CMake resolved must be the private one.
for cache in "${OPM_BUILD_DIR}/opm-grid/build/CMakeCache.txt" "${sim_build}/CMakeCache.txt"; do
    if grep -E "^opm-(common|grid)_DIR:" "${cache}" | grep -vF "${OPM_PREFIX}/"; then
        echo "FAIL: ${cache} resolved an OPM package outside ${OPM_PREFIX}." >&2
        exit 1
    fi
done

# Nothing changed under the build either.
verify_source opm-common
verify_source opm-grid
verify_source opm-simulators CMakeLists.txt
cmake_patch check
opm_expected_stamp > "${OPM_STAMP}"

for binary in "${FLOWEXP_COMP}" "${OPM_PREFIX}/bin/convertECL" "${OPM_PREFIX}/bin/summary"; do
    if ! opm_binary_loads "${binary}"; then
        echo "FAIL: ${binary} is missing, does not load, or links an OPM library outside" >&2
        echo "      ${OPM_PREFIX}:" >&2
        ldd "${binary}" >&2 || true
        exit 1
    fi
done

echo
echo "built: ${FLOWEXP_COMP}"
echo "prefix: ${OPM_PREFIX} ($(tr '\n' ' ' < "${OPM_STAMP}"))"
# A smoke run on a real deck, not `--help`: this build's help path calls MPI before initialising
# it and aborts, while deck runs are unaffected. The 1d_comp fixture must reproduce byte for byte.
bash "${here}/run-1d-comp.sh" --check
echo "runs: yes"
