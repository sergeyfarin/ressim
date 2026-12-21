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
import run_study


def test_zero_change_is_inconclusive():
    assert judge.judge_sequences({"timestep": [0.0] * 3},
                                 {"timestep": [0.0] * 3})["verdict"] == "inconclusive"


def test_unresolved_change_stays_inconclusive_outside_the_band():
    result = judge.judge_sequences({"timestep": [1.0, 1.0, 1.0]},
                                   {"timestep": [0.5, 0.1, 0.01]})
    assert result["gap"] > result["band"]
    assert result["verdict"] == "inconclusive"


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
