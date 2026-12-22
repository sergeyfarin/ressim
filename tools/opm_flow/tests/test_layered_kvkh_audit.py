"""Regressions for the layered-waterflood evidence judge."""

import hashlib
import json
import subprocess
import sys
from pathlib import Path

import pytest

pytest.importorskip("numpy")
sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "layered_kvkh_audit"))
import judge
import prereq
import run_study


def test_zero_change_is_inconclusive():
    assert judge.judge_sequences({"timestep": [0.0] * 3},
                                 {"timestep": [0.0] * 3})["verdict"] == "inconclusive"


def test_unresolved_flow_change_stays_inconclusive_outside_the_band():
    result = judge.judge_sequences({"timestep": [1.0, 1.0, 1.0]},
                                   {"timestep": [0.5, 0.1, 0.01]})
    assert result["gap"] > result["band"]
    assert result["verdict"] == "inconclusive"


def test_zero_ressim_change_contradicts_resolved_flow_outside_the_band():
    result = judge.judge_sequences({"timestep": [0.0, 0.0, 0.0]},
                                   {"timestep": [0.045, 0.049, 0.05]})
    assert result["gap"] > result["band"]
    assert result["verdict"] == "contradicted"


def test_unresolved_ressim_change_within_the_band_stays_inconclusive():
    result = judge.judge_sequences({"timestep": [-0.5, -0.2, -0.01]},
                                   {"timestep": [1.0, 0.7, 0.6]})
    assert result["gap"] <= result["band"]
    assert result["verdict"] == "inconclusive"


def test_band_as_wide_as_flows_change_cannot_support_a_small_response(monkeypatch):
    flow = {"timestep": [1.75, 1.25, 1.0]}  # Richardson error 0.25, so the change resolves.
    ours = {"timestep": [0.8, 0.3, 0.05]}
    monkeypatch.setitem(judge.BANDS, "unresolved_richardson_multiple", 0.1)
    result = judge.judge_sequences(ours, flow)
    assert result["gap"] <= result["band"] == pytest.approx(1.0)
    assert result["verdict"] == "inconclusive"
    assert "band is 100.0 % of Flow's change" in result["reason"]
    # The cap only withholds "supported": an opposite sign stays contradicted.
    opposite = judge.judge_sequences({"timestep": [0.71, 0.21, -0.04]},
                                     {"timestep": [1.79, 1.29, 1.04]})
    assert opposite["verdict"] == "contradicted"


def test_band_narrower_than_flows_change_is_still_supported():
    result = judge.judge_sequences({"timestep": [1.4, 1.2, 1.1]}, {"timestep": [1.3, 1.1, 1.0]})
    assert result["band"] < abs(result["d_flow"])
    assert result["verdict"] == "supported"


def refinement_of(ts_values, flow_ts_values, name):
    def one(values):
        steady = judge.richardson([1.0, 1.0, 1.0], 2.0)
        return {"refinement": {name: {"grid": steady, "ts": judge.richardson(values, 2.0),
                                      "grid_values": [1.0] * 3, "ts_values": values}}}
    return judge.refinement_verdict(name, one(ts_values), one(flow_ts_values))


@pytest.mark.parametrize("name, ours, noise", [
    # FIM inj_L2 at kv/kh 0.1 (#235): steps of 1e-6.
    ("inj_L2", [0.176895, 0.176896, 0.176895], True),
    # Each step is below the floor but the full spread is not.
    ("prod_L4", [0.100000, 0.100015, 0.100030], False),
    ("t_bt", [72.957, 72.974, 72.947], True),
    ("t_bt", [72.832, 72.812, 72.863], False),
    ("bhp_inj", [366.00, 366.01, 366.04], True),
    ("bhp_inj", [366.00, 366.03, 366.06], False),
    # A missing breakthrough is not noise, wherever it falls in the sequence.
    ("t_bt", [60.0, 60.01, float("nan")], False),
    ("t_bt", [float("nan"), 60.0, 60.01], False),
])
def test_sequence_that_does_not_contract_is_a_missing_estimate_not_a_contradiction(name, ours, noise):
    got, reason = refinement_of(ours, [1.0, 1.4, 1.6], name)
    assert got == "inconclusive"
    # Only a sequence above the floor is named as ResSim's own failure to converge.
    assert ("noise floor" in reason) == noise
    assert ("where Flow's does" in reason) == (not noise)


@pytest.mark.parametrize("solver, closure, verdict", [
    ("fim", 1.3e-5, "supported"), ("fim", 2.1e-5, "contradicted"),
    ("impes", 5e-13, "supported"), ("impes", 1.1e-6, "contradicted"),
])
def test_closure_band_is_per_solver(solver, closure, verdict):
    check = {"allocation_sum": 0.0, "closure_water": closure, "closure_oil": 0.0,
             "max_injector_bhp": 366.0}
    point = {"solver": solver, "missing": [], "incomplete": [], "checks": {(1, 0): check}}
    assert judge.run_check_verdict(point)[0] == verdict


def test_both_ladders_carry_the_same_approved_bands():
    folder = Path(judge.__file__).parent
    first, second = (json.loads((folder / name).read_text())
                     for name in ("ladder.json", "ladder-z.json"))
    assert first["bands"] == second["bands"]
    assert first["bands_status"] == second["bands_status"] == "approved"
    assert first["bands_basis"] == second["bands_basis"]


def test_stop_before_first_report_keeps_terminal_reason(tmp_path, monkeypatch):
    stopped = {
        "solver": "fim",
        "terminal": "nonlinear solve stalled",
        "achieved_days": 0.01,
        "requested_days": 150.0,
        "initial_inventory_sc": [1.0, 1.0],
        "reports": [],
    }
    monkeypatch.setattr(judge, "load", lambda *args, **kwargs: stopped)
    verdict, reasons = judge.run_check_verdict(judge.point(tmp_path, "fim", 0.1))
    assert verdict == "contradicted"
    assert "nonlinear solve stalled at 0.01 d" in reasons[0]


def native_record():
    return {
        "key": judge.key(0.1, 1),
        "kvkh": 0.1,
        "refine": 1,
        "ts_level": 0,
        "solver": "fim",
        "rate": judge.LADDER["injector_rate_rm3_day"],
        "producer_density": None,
    }


def test_native_record_cannot_inherit_a_new_revision_from_the_binary(tmp_path):
    folder = tmp_path / "ressim"
    folder.mkdir()
    (folder / f"{judge.key(0.1, 1)}.ts0.fim.json").write_text(json.dumps(native_record()))
    (tmp_path / "bin").mkdir()
    (tmp_path / "bin" / "REVISION").write_text("46566ccf\n")
    with pytest.raises(SystemExit, match="missing ResSim provenance"):
        judge.load(tmp_path, "fim", 0.1, 1, 0)
    assert judge.load(tmp_path, "fim", 0.1, 1, 0, "dc11b2ee") == native_record()


def test_native_record_is_bound_to_its_deck_and_inputs(tmp_path):
    record = native_record()
    deck_dir = tmp_path / "decks" / record["key"]
    deck_dir.mkdir(parents=True)
    deck = deck_dir / "CASE.DATA"
    original = b"original deck"
    deck.write_bytes(original)
    record["provenance"] = {"revision": "46566ccf", "binary_sha256": "binary hash",
                            "deck_sha256": hashlib.sha256(original).hexdigest()}
    folder = tmp_path / "ressim"
    folder.mkdir()
    path = folder / f"{record['key']}.ts0.fim.json"
    path.write_text(json.dumps(record))
    assert judge.load(tmp_path, "fim", 0.1, 1, 0) == record
    with pytest.raises(SystemExit, match="different injector target or a fixed producer density"):
        path.write_text(json.dumps({**record, "producer_density": 800.0}))
        judge.load(tmp_path, "fim", 0.1, 1, 0)
    path.write_text(json.dumps(record))
    deck.write_text("changed deck")
    with pytest.raises(SystemExit, match="differs from the ResSim build's deck"):
        judge.load(tmp_path, "fim", 0.1, 1, 0)


@pytest.mark.parametrize("second", [
    {"revision": "dc11b2ee", "binary_sha256": "second"},
    {"revision": "46566ccf", "binary_sha256": "second"},
    None,
])
def test_mixed_native_builds_are_refused(second):
    first = {"provenance": {"revision": "46566ccf", "binary_sha256": "first"}}
    points = {("fim", 0.1): {"runs": {0: first, 1: {"provenance": second}}}}
    with pytest.raises(SystemExit, match="more than one build or mix stamped and legacy records"):
        judge.records_build(points, "46566ccf")


def test_flow_version_ignores_startup_diagnostics(monkeypatch):
    result = subprocess.CompletedProcess(["flow", "--version"], 0,
                                         "MPI startup warning\nflow 2026.10\nMPI shutdown warning\n")
    monkeypatch.setattr(run_study.subprocess, "run", lambda *args, **kwargs: result)
    assert run_study.flow_version() == "flow 2026.10"


@pytest.mark.parametrize("changed", [None, "study", "equil"])
def test_prereq_requires_both_flow_runs_to_match_native_decks(tmp_path, changed):
    point = judge.key(0.1, 1)
    stamp = {"revision": "4ba22698", "binary_sha256": "native build"}
    for mode, deck, run, field, max_dt in (
        ("study", point, f"{point}.ts0", "deck_sha256", prereq.LADDER["flow_max_dt_days"]["0"]),
        ("equil", f"{point}-equil", f"{point}-equil", "equil_deck_sha256", None),
    ):
        deck_path = tmp_path / "decks" / deck / "CASE.DATA"
        deck_path.parent.mkdir(parents=True)
        deck_path.write_text(mode)
        actual = hashlib.sha256(mode.encode()).hexdigest()
        stamp[field] = actual
        stamp_path = tmp_path / "flow" / run / "deck.sha"
        stamp_path.parent.mkdir(parents=True)
        digest = "stale stamp" if mode == changed else actual
        stamp_path.write_text(f"{digest}\nflow 2026.10\nmax_dt={max_dt}\n")
    record = {"key": point, "kvkh": 0.1, "refine": 1, "provenance": stamp}
    if changed:
        with pytest.raises(SystemExit, match="Flow deck does not match"):
            prereq.verify_inputs(tmp_path, 0.1, 1, record)
    else:
        prereq.verify_inputs(tmp_path, 0.1, 1, record)


def test_prereq_threshold_flags_are_report_only(tmp_path, monkeypatch, capsys):
    monkeypatch.setattr(sys, "argv", ["prereq.py", "--out", str(tmp_path)])
    monkeypatch.setattr(prereq, "check", lambda out, kvkh, refine: [
        {"point": judge.key(kvkh, refine), "quantity": "CTFAC", "n": 1,
         "max_rel": 3.3e-6, "median_ratio": 1.0000033},
    ])
    assert prereq.main() == 0
    assert "**finding**" in capsys.readouterr().out
