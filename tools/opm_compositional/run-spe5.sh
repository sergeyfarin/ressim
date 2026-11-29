#!/usr/bin/env bash
# #52/#116: regenerate or verify the SPE5 Case 1 JutulDarcy compositional reference.
# The full 20-year schedule takes about 30 minutes; --check replays it and compares parsed numbers
# and the resolved model configuration (well volumes, timestep cap) with manifest.json. On a clean
# tree, --check records the verifying commit and source hashes in manifest.json's `verification`;
# on a dirty tree it verifies but records nothing.
#
# --shut-in (#154) is the separate sub-monthly fixture in opm/compositional/spe5/shut_in/: reports
# every 30.4375/6 d, the scenario's interval, ending at the first report that fires the declared
# GOR/water-cut shut-in. Without it, the monthly reference and its check are unchanged (#116).
set -euo pipefail
root="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$root"
check=false
shut_in=false
for arg in "$@"; do
    case "$arg" in
        --check) check=true ;;
        --shut-in) shut_in=true ;;
        *) echo "usage: $0 [--shut-in] [--check]" >&2; exit 2 ;;
    esac
done
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
if "$shut_in"; then
    out="opm/compositional/spe5/shut_in"
    mode_flag=" --shut-in"
    export SPE5_REPORTS_PER_MONTH=6 SPE5_STOP_AT_SHUT_IN=1
    mkdir -p "$out"
else
    out="opm/compositional/spe5"
    mode_flag=""
    # The monthly reference is the default configuration; an inherited setting must not leak in.
    unset SPE5_REPORTS_PER_MONTH SPE5_STOP_AT_SHUT_IN
fi
# Neither fixture is generated with a cap or a non-default well volume.
unset SPE5_MAX_DT_DAYS SPE5_WELL_VOLUME_M3

# A caught exception or an incomplete simulate! call still writes a JSON file. Never let that
# replace the committed fixture: require the full 240-report, 7305 d horizon first.
validate_reference() {
    uv run --no-project --offline python - "$1" "$shut_in" <<'PY'
import json, math, sys

path, shut_in = sys.argv[1], sys.argv[2] == "true"
with open(path) as f:
    result = json.load(f)
assert result.get("schema") == "ressim-spe5-reference/1", result.get("schema")
assert result.get("completed") is True, f"completed={result.get('completed')!r}"
assert result.get("failed_at") is None, f"failed_at={result.get('failed_at')!r}"
reports = result.get("reports")
assert isinstance(reports, list), "reports is not a list"
interval = 30.4375/6 if shut_in else 30.4375
if shut_in:
    # Ends at the first firing report: the stop is required, and nothing follows it.
    stop = result.get("stopped")
    assert isinstance(stop, dict), "the run never fired the declared shut-in"
    assert stop.get("reason") in ("gor", "watercut"), f"stop reason={stop.get('reason')!r}"
    assert reports and reports[-1]["day"] == stop["day"], "the last report is not the stop report"
    horizon = stop["day"]
else:
    assert len(reports) == 240, f"expected 240 reports, got {len(reports)}"
    horizon = 7305.0
for i, report in enumerate(reports, start=1):
    expected = interval*i
    assert math.isclose(report["day"], expected, rel_tol=0.0, abs_tol=1e-9), (
        f"report {i} is at {report['day']} d, expected {expected} d")
assert math.isclose(float(result.get("reached_day")), horizon, rel_tol=0.0, abs_tol=1e-9), (
    f"reached_day={result.get('reached_day')!r}, expected {horizon}")
PY
}

start_commit="$(git rev-parse HEAD)"
start_clean=$([ -z "$(git status --porcelain)" ] && echo true || echo false)
julia +1.12 --project=tools/jutul tools/jutul/spe5_reference.jl "$work/reference.json"
validate_reference "$work/reference.json"
if "$check"; then
    # Compare parsed numbers, not JSON dictionary ordering. The same Julia and pinned JutulDarcy
    # replay bit-for-bit; the tolerance only absorbs JSON float formatting noise.
    uv run --no-project --offline python - "$out/reference.json" "$work/reference.json" <<'PY'
import json, math, sys
def compare(a, b, path="root"):
    if isinstance(a, dict):
        assert a.keys() == b.keys(), path
        for key in a:
            compare(a[key], b[key], f"{path}.{key}")
    elif isinstance(a, list):
        assert len(a) == len(b), path
        for i, (x, y) in enumerate(zip(a, b)):
            compare(x, y, f"{path}[{i}]")
    elif isinstance(a, (float, int)):
        assert math.isclose(a, b, rel_tol=1e-10, abs_tol=1e-12), (path, a, b)
    else:
        assert a == b, (path, a, b)
compare(*(json.load(open(p)) for p in sys.argv[1:]))
PY
    # The configuration must match what the manifest says generated the reference, and the
    # verification is recorded only for a run that started and ended on the same clean commit.
    uv run --no-project --offline python - "$out" "$work/reference.json.config.json" \
        "$start_commit" "$start_clean" "$mode_flag" <<'PY'
import datetime, hashlib, json, pathlib, subprocess, sys
out, config_path, start_commit, start_clean, mode_flag = sys.argv[1:6]
out = pathlib.Path(out)
manifest_path = out/"manifest.json"
manifest = json.loads(manifest_path.read_text())
config = json.loads(pathlib.Path(config_path).read_text())
recorded = manifest.get("configuration")
if recorded is not None and recorded != config:
    sys.exit(f"configuration differs from manifest.json:\n{json.dumps(recorded)}\n{json.dumps(config)}")
commit = subprocess.check_output(["git", "rev-parse", "HEAD"], text=True).strip()
clean = not subprocess.check_output(["git", "status", "--porcelain"], text=True).strip()
if not (start_clean == "true" and clean and commit == start_commit):
    print("verified on a dirty or moving tree; manifest.json not updated")
    sys.exit(0)
paths = [out/"reference.json", pathlib.Path("opm/compositional/spe5/case.json"),
         pathlib.Path("tools/jutul/spe5_reference.jl"),
         pathlib.Path("tools/jutul/Project.toml"), pathlib.Path("tools/jutul/Manifest.toml")]
manifest["configuration"] = config
manifest["verification"] = {
    "command": f"bash tools/opm_compositional/run-spe5.sh{mode_flag} --check",
    "commit": commit,
    "worktree_clean": True,
    "date": datetime.date.today().isoformat(),
    "result": "reference values and configuration reproduced",
    "sha256": {str(p): hashlib.sha256(p.read_bytes()).hexdigest() for p in paths},
}
manifest_path.write_text(json.dumps(manifest, indent=2)+"\n")
print(f"verification recorded in {manifest_path} for {commit}")
PY
else
    # Build the manifest from the validated temporary reference, then publish both artifacts.
    # A dirty generation is explicitly provisional, never represented as a committed baseline.
    uv run --no-project --offline python - "$out" "$work/reference.json" "$work/manifest.json" \
        "$work/reference.json.config.json" "$mode_flag" <<'PY'
import hashlib, json, pathlib, subprocess, sys
out = pathlib.Path(sys.argv[1])
reference = pathlib.Path(sys.argv[2])
manifest_out = pathlib.Path(sys.argv[3])
config = json.loads(pathlib.Path(sys.argv[4]).read_text())
mode_flag = sys.argv[5]
case = pathlib.Path("opm/compositional/spe5/case.json")
paths = {
    str(out/"reference.json"): reference,
    str(case): case,
    "tools/jutul/spe5_reference.jl": pathlib.Path("tools/jutul/spe5_reference.jl"),
    "tools/jutul/Project.toml": pathlib.Path("tools/jutul/Project.toml"),
    "tools/jutul/Manifest.toml": pathlib.Path("tools/jutul/Manifest.toml"),
}
manifest = {
    "generator": f"bash tools/opm_compositional/run-spe5.sh{mode_flag}",
    "verify": f"bash tools/opm_compositional/run-spe5.sh{mode_flag} --check",
    "generated_from_commit": subprocess.check_output(["git", "rev-parse", "HEAD"], text=True).strip(),
    "worktree_clean_at_generation": not subprocess.check_output(["git", "status", "--porcelain"], text=True).strip(),
    "configuration": config,
    "sha256": {name: hashlib.sha256(path.read_bytes()).hexdigest()
               for name, path in paths.items() if path.exists()},
}
manifest_out.write_text(json.dumps(manifest, indent=2)+"\n")
PY
    cp "$work/reference.json" "$out/reference.json"
    cp "$work/manifest.json" "$out/manifest.json"
fi
echo "SPE5 reference$mode_flag: OK"
