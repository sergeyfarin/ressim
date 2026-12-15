from __future__ import annotations

import dataclasses
import json
import shutil
import threading
from pathlib import Path

import pytest

import subprocess

from opm_flow_tool import artifacts
from opm_flow_tool.artifacts import RUN_RECORD_FILE, build_artifact, deck_hash, flow_run_args, run_flow
from opm_flow_tool.cases import CASES

FIXTURES = Path(__file__).parent / "fixtures"


def _wf_bl1d_fixture_case():
    """wf_bl1d as it was when `wf_bl1d_sample.RSM` was captured.

    The fixture is a trimmed real Flow run from before the deck asked for FWCT,
    FWIT and FVIT, so the case is narrowed to the vectors the fixture holds.
    """
    return dataclasses.replace(
        CASES["wf_bl1d"],
        curve_display={
            "FOPR": {"panelKey": "oil_rate", "curveKey": "opm-oil-rate", "label": "OPM Flow — Oil Rate"},
            "FWPR": {"panelKey": "rates", "curveKey": "opm-water-rate", "label": "OPM Flow — Water Rate"},
            "FWIR": {"panelKey": "injection_rate", "curveKey": "opm-injection-rate", "label": "OPM Flow — Injection Rate"},
            "FOPT": {"panelKey": "cumulative", "curveKey": "opm-cum-oil", "label": "OPM Flow — Cum Oil"},
            "FWPT": {"panelKey": "cumulative", "curveKey": "opm-cum-water", "label": "OPM Flow — Cum Water"},
            "FPR": {"panelKey": "diagnostics", "curveKey": "opm-avg-pressure", "label": "OPM Flow — Avg Pressure"},
        },
        cumulative_injection_curve=None,
        cumulative_surface_injection_curve=None,
        pore_volume_m3=None,
    )


def _record_run(run_dir, case, version):
    """What `run_flow` writes beside a successful run of `case`."""
    record = {"flow": version, "deckSha256": deck_hash(case.deck), "flowArgs": flow_run_args(case)}
    (run_dir / RUN_RECORD_FILE).write_text(json.dumps(record), encoding="utf-8")


def _run_with_fixture(tmp_path, case, fixture="wf_bl1d_sample.RSM", text=None):
    run_root = tmp_path / "runs"
    run_dir = run_root / case.key
    run_dir.mkdir(parents=True)
    _record_run(run_dir, case, "flow 2026.10")
    target = run_dir / f"{case.deck_name.removesuffix('.DATA')}.RSM"
    if text is None:
        shutil.copy(FIXTURES / fixture, target)
    else:
        target.write_text(text, encoding="utf-8")
    output = build_artifact(case, artifact_dir=tmp_path / "artifacts", run_root=run_root)
    return json.loads(output.read_text(encoding="utf-8"))


def test_build_artifact_stays_deck_ready_when_no_run_directory_exists(tmp_path):
    case = CASES["wf_bl1d"]
    output = build_artifact(case, artifact_dir=tmp_path / "artifacts", run_root=tmp_path / "runs")

    artifact = json.loads(output.read_text(encoding="utf-8"))
    assert artifact["status"] == "deck-ready"
    assert artifact["series"] == []


def test_build_artifact_names_the_flow_that_ran_the_deck_not_the_installed_one(tmp_path, monkeypatch):
    # #166: a run made by 2026.04 and parsed after an upgrade must still say 2026.04.
    monkeypatch.setattr("opm_flow_tool.artifacts.flow_version", lambda: "flow 2026.10")
    case = _wf_bl1d_fixture_case()
    run_dir = tmp_path / "runs" / case.key
    run_dir.mkdir(parents=True)
    _record_run(run_dir, case, "flow 2026.04")
    shutil.copy(FIXTURES / "wf_bl1d_sample.RSM", run_dir / f"{case.deck_name.removesuffix('.DATA')}.RSM")

    artifact = json.loads(build_artifact(case, artifact_dir=tmp_path / "artifacts", run_root=tmp_path / "runs").read_text())

    assert artifact["flowVersion"] == "flow 2026.04"
    assert artifact["provenance"]["simulator"] == "flow 2026.04"


def test_build_artifact_refuses_a_run_that_does_not_record_its_flow(tmp_path):
    case = CASES["wf_bl1d"]
    (tmp_path / "runs" / case.key).mkdir(parents=True)

    with pytest.raises(RuntimeError, match="has no RUN.json"):
        build_artifact(case, artifact_dir=tmp_path / "artifacts", run_root=tmp_path / "runs")


def test_build_artifact_stays_flow_run_when_run_dir_exists_but_no_rsm(tmp_path):
    case = CASES["wf_bl1d"]
    run_root = tmp_path / "runs"
    (run_root / case.key).mkdir(parents=True)
    _record_run(run_root / case.key, case, "flow 2026.10")

    output = build_artifact(case, artifact_dir=tmp_path / "artifacts", run_root=run_root)

    artifact = json.loads(output.read_text(encoding="utf-8"))
    assert artifact["status"] == "flow-run"
    assert artifact["series"] == []
    assert "no .RSM summary" in artifact["notes"]


def test_build_artifact_parses_real_summary_into_series(tmp_path):
    artifact = _run_with_fixture(tmp_path, _wf_bl1d_fixture_case())

    assert artifact["status"] == "parsed"
    curve_keys = {series["curveKey"] for series in artifact["series"]}
    assert curve_keys == {
        "opm-oil-rate",
        "opm-water-rate",
        "opm-injection-rate",
        "opm-cum-oil",
        "opm-cum-water",
        "opm-avg-pressure",
    }

    oil_rate = next(s for s in artifact["series"] if s["curveKey"] == "opm-oil-rate")
    assert oil_rate["panelKey"] == "oil_rate"
    assert oil_rate["mnemonic"] == "FOPR"
    assert oil_rate["unit"] == "SM3/DAY"
    assert oil_rate["data"] == [
        {"x": 0.25, "y": 14.51805},
        {"x": 0.5, "y": 13.59252},
        {"x": 0.75, "y": 13.44682},
        {"x": 1.0, "y": 13.67147},
        {"x": 1.25, "y": 14.15780},
        {"x": 1.5, "y": 14.62355},
    ]


def test_build_artifact_publishes_time_to_pvi_mapping(tmp_path):
    """The x-axis mapping is what lets reference curves sit on a PVI axis.

    Exercised here through the wf_bl1d fixture with a stand-in cumulative
    vector: the mechanism is curve-agnostic, and which vector a case uses
    (FVIT for a real injector) is the case's own declaration.
    """
    case = dataclasses.replace(
        _wf_bl1d_fixture_case(),
        cumulative_injection_curve="FWPT",
        pore_volume_m3=1000.0,
    )
    run_root = tmp_path / "runs"
    run_dir = run_root / case.key
    run_dir.mkdir(parents=True)
    _record_run(run_dir, case, "flow 2026.10")
    shutil.copy(FIXTURES / "wf_bl1d_sample.RSM", run_dir / f"{case.deck_name.removesuffix('.DATA')}.RSM")

    artifact = json.loads(
        build_artifact(case, artifact_dir=tmp_path / "artifacts", run_root=run_root).read_text(encoding="utf-8")
    )

    x_axis = artifact["xAxis"]
    assert x_axis["cumulativeInjectionCurve"] == "FWPT"
    assert x_axis["poreVolumeM3"] == 1000.0
    assert x_axis["timeDays"] == [0.25, 0.5, 0.75, 1.0, 1.25, 1.5]
    assert len(x_axis["cumulativeInjectionM3"]) == len(x_axis["timeDays"])
    assert x_axis["pvi"] == [value / 1000.0 for value in x_axis["cumulativeInjectionM3"]]


def test_build_artifact_notes_a_declared_but_missing_injection_vector(tmp_path):
    case = dataclasses.replace(
        _wf_bl1d_fixture_case(),
        cumulative_injection_curve="FVIT",
        pore_volume_m3=1000.0,
    )
    run_root = tmp_path / "runs"
    run_dir = run_root / case.key
    run_dir.mkdir(parents=True)
    _record_run(run_dir, case, "flow 2026.10")
    shutil.copy(FIXTURES / "wf_bl1d_sample.RSM", run_dir / f"{case.deck_name.removesuffix('.DATA')}.RSM")

    artifact = json.loads(
        build_artifact(case, artifact_dir=tmp_path / "artifacts", run_root=run_root).read_text(encoding="utf-8")
    )

    # The series are still good; only the axis mapping is unavailable, and the
    # artifact says so rather than shipping a silently absent field.
    assert artifact["status"] == "parsed"
    assert "xAxis" not in artifact
    assert "FVIT" in artifact["notes"]


def test_cases_declaring_a_pore_volume_also_declare_an_injection_vector():
    for key, case in CASES.items():
        assert (case.pore_volume_m3 is None) == (case.cumulative_injection_curve is None), key
        if case.cumulative_injection_curve:
            assert case.cumulative_injection_curve in case.supported_curves, key


def test_build_artifact_parses_well_scoped_vectors_for_spe1(tmp_path):
    # Every row of the fixture, its startup steps included.
    case = dataclasses.replace(CASES["spe1_gas_injection"], report_interval_days=None)
    run_root = tmp_path / "runs"
    run_dir = run_root / case.key
    run_dir.mkdir(parents=True)
    _record_run(run_dir, case, "flow 2026.10")
    shutil.copy(FIXTURES / "spe1_gas_injection_sample.RSM", run_dir / f"{case.deck_name.removesuffix('.DATA')}.RSM")

    output = build_artifact(case, artifact_dir=tmp_path / "artifacts", run_root=run_root)
    artifact = json.loads(output.read_text(encoding="utf-8"))

    assert artifact["status"] == "parsed"
    curve_keys = {series["curveKey"] for series in artifact["series"]}
    assert curve_keys == {
        "opm-oil-rate",
        "opm-gas-injection-rate",
        "opm-cum-oil",
        "opm-cum-gas",
        "opm-avg-pressure",
        "opm-injector-bhp",
        "opm-producer-bhp",
        "opm-gor",
    }

    injector_bhp = next(s for s in artifact["series"] if s["curveKey"] == "opm-injector-bhp")
    assert injector_bhp["data"][1] == {"x": 4.0, "y": 621.0}

    producer_bhp = next(s for s in artifact["series"] if s["curveKey"] == "opm-producer-bhp")
    assert producer_bhp["data"][0] == {"x": 1.0, "y": 69.0}
    assert producer_bhp["data"][1] == {"x": 4.0, "y": 69.0}

    cum_gas = next(s for s in artifact["series"] if s["curveKey"] == "opm-cum-gas")
    assert cum_gas["data"][0] == {"x": 1.0, "y": 6629.687}


def test_build_artifact_keeps_only_the_report_grid_when_the_case_sets_one(tmp_path):
    # The fixture's rows are Flow's steps: 1, 4, 13, then the 30 d reports.
    case = CASES["spe1_gas_injection"]
    assert case.report_interval_days == 30.0
    run_root = tmp_path / "runs"
    run_dir = run_root / case.key
    run_dir.mkdir(parents=True)
    _record_run(run_dir, case, "flow 2026.10")
    shutil.copy(FIXTURES / "spe1_gas_injection_sample.RSM", run_dir / f"{case.deck_name.removesuffix('.DATA')}.RSM")

    output = build_artifact(case, artifact_dir=tmp_path / "artifacts", run_root=run_root)
    artifact = json.loads(output.read_text(encoding="utf-8"))

    assert artifact["status"] == "parsed"
    for series in artifact["series"]:
        assert [point["x"] for point in series["data"]] == [30.0, 60.0, 90.0, 120.0], series["mnemonic"]
    producer_bhp = next(s for s in artifact["series"] if s["curveKey"] == "opm-producer-bhp")
    assert producer_bhp["data"][0] == {"x": 30.0, "y": 69.0}


def test_build_artifact_reports_error_when_the_report_grid_matches_no_row(tmp_path):
    # A grid none of the fixture's times fall on (1, 4, 13, 30, 60, 90, 120 d) must not publish
    # a `parsed` artifact with empty series (PR #224 review).
    case = dataclasses.replace(CASES["spe1_gas_injection"], report_interval_days=7.0)
    run_root = tmp_path / "runs"
    run_dir = run_root / case.key
    run_dir.mkdir(parents=True)
    _record_run(run_dir, case, "flow 2026.10")
    shutil.copy(FIXTURES / "spe1_gas_injection_sample.RSM", run_dir / f"{case.deck_name.removesuffix('.DATA')}.RSM")

    output = build_artifact(case, artifact_dir=tmp_path / "artifacts", run_root=run_root)
    artifact = json.loads(output.read_text(encoding="utf-8"))

    assert artifact["status"] == "error"
    assert artifact["series"] == []
    assert "report grid" in artifact["notes"]


def test_build_artifact_reports_error_status_on_malformed_summary(tmp_path):
    case = CASES["wf_bl1d"]
    run_root = tmp_path / "runs"
    run_dir = run_root / case.key
    run_dir.mkdir(parents=True)
    _record_run(run_dir, case, "flow 2026.10")
    (run_dir / f"{case.deck_name.removesuffix('.DATA')}.RSM").write_text("not a real summary file", encoding="utf-8")

    output = build_artifact(case, artifact_dir=tmp_path / "artifacts", run_root=run_root)
    artifact = json.loads(output.read_text(encoding="utf-8"))

    assert artifact["status"] == "error"
    assert artifact["series"] == []
    assert "Failed to parse" in artifact["notes"]


def test_every_case_curve_display_key_is_a_subset_of_its_supported_curves():
    for case in CASES.values():
        for curve_id in case.curve_display:
            mnemonic = curve_id.split(":", 1)[0]
            assert mnemonic in case.supported_curves, (
                f"{case.key}: curve_display key '{curve_id}' has mnemonic "
                f"'{mnemonic}' not in supported_curves {case.supported_curves}"
            )


# ---- unit contract (#20) --------------------------------------------------------------------


def test_a_unit_row_that_disagrees_with_the_contract_fails_generation(tmp_path):
    text = (FIXTURES / "wf_bl1d_sample.RSM").read_text(encoding="utf-8")
    # FOPR's column, relabelled as a reservoir rate: same width, so the layout still parses.
    tampered = text.replace(" SM3/DAY      SM3          BARSA", " RM3/DAY      SM3          BARSA", 1)
    assert tampered != text

    artifact = _run_with_fixture(tmp_path, _wf_bl1d_fixture_case(), text=tampered)

    assert artifact["status"] == "error"
    assert artifact["series"] == []
    assert "FOPR is in RM3/DAY, expected SM3/DAY" in artifact["notes"]


def test_a_time_axis_not_in_days_fails_generation(tmp_path):
    text = (FIXTURES / "wf_bl1d_sample.RSM").read_text(encoding="utf-8")
    tampered = text.replace(" DAYS         YEARS", " HOURS        YEARS")
    assert tampered != text

    artifact = _run_with_fixture(tmp_path, _wf_bl1d_fixture_case(), text=tampered)

    assert artifact["status"] == "error"
    assert "TIME is in HOURS" in artifact["notes"]


def test_a_deck_that_is_not_metric_fails_generation(tmp_path):
    case = _wf_bl1d_fixture_case()
    case = dataclasses.replace(case, deck=case.deck.replace("\nMETRIC\n", "\nFIELD\n"))

    artifact = _run_with_fixture(tmp_path, case)

    assert artifact["status"] == "error"
    assert "not METRIC" in artifact["notes"]


def test_a_mapped_vector_without_a_contract_fails_generation(tmp_path):
    case = _wf_bl1d_fixture_case()
    # YEARS is in every summary; pretend a case drew it on a panel, with no contract for it.
    from opm_flow_tool import vectors

    original = vectors.METRIC_VECTORS.pop("YEARS")
    try:
        case = dataclasses.replace(
            case,
            curve_display={**case.curve_display, "YEARS": {"panelKey": "diagnostics", "curveKey": "opm-years", "label": "OPM Flow — Years"}},
        )
        artifact = _run_with_fixture(tmp_path, case)
    finally:
        vectors.METRIC_VECTORS["YEARS"] = original

    assert artifact["status"] == "error"
    assert "YEARS has no unit contract" in artifact["notes"]


def test_the_cli_exits_nonzero_when_an_artifact_fails(tmp_path, monkeypatch):
    from opm_flow_tool import cli

    case = _wf_bl1d_fixture_case()
    run_dir = tmp_path / "runs" / case.key
    run_dir.mkdir(parents=True)
    _record_run(run_dir, case, "flow 2026.10")
    (run_dir / "WF_BL1D.RSM").write_text("not a summary", encoding="utf-8")
    monkeypatch.setitem(cli.CASES, case.key, case)

    code = cli.main([
        "build-artifacts", case.key,
        "--artifact-dir", str(tmp_path / "artifacts"),
        "--run-root", str(tmp_path / "runs"),
    ])

    assert code == 1


def test_build_artifact_records_provenance(tmp_path):
    artifact = _run_with_fixture(tmp_path, _wf_bl1d_fixture_case())

    assert artifact["schemaVersion"] == 2
    provenance = artifact["provenance"]
    assert provenance["deckSource"] == "tools/opm_flow/opm_flow_tool/cases.py"
    assert "build-artifacts wf_bl1d" in provenance["replay"]
    assert "AGPL-3.0" in provenance["origin"]


class _FakeFlow:
    """Stands in for `flow`: answers `--version`, and writes `files` into the run's output dir."""

    def __init__(self, version="flow 2026.10", version_rc=0, files=None, fail=False):
        self.version, self.version_rc, self.files, self.fail = version, version_rc, files or {}, fail
        self.runs = 0

    def __call__(self, argv, **kwargs):
        if argv[1:] == ["--version"]:
            return subprocess.CompletedProcess(argv, self.version_rc, stdout=self.version, stderr="")
        self.runs += 1
        out = Path(next(a for a in argv if a.startswith("--output-dir=")).split("=", 1)[1])
        for name, text in self.files.items():
            (out / name).write_text(text, encoding="utf-8")
        if self.fail:
            raise subprocess.CalledProcessError(1, argv)
        return subprocess.CompletedProcess(argv, 0)


def _use_fake_flow(monkeypatch, fake):
    monkeypatch.setattr(artifacts.shutil, "which", lambda name: "/usr/bin/flow")
    monkeypatch.setattr(artifacts.subprocess, "run", fake)


def test_a_rerun_never_publishes_a_summary_an_earlier_run_left(tmp_path, monkeypatch):
    # #166 review: a deck that stops asking for RUNSUM produces no .RSM. Reusing the run directory
    # published the previous deck's curves under the new deck's hash.
    case = _wf_bl1d_fixture_case()
    rsm = f"{case.deck_name.removesuffix('.DATA')}.RSM"
    run_root = tmp_path / "runs"
    _use_fake_flow(monkeypatch, _FakeFlow(files={rsm: (FIXTURES / "wf_bl1d_sample.RSM").read_text()}))
    run_flow(case, run_root)
    first = json.loads(build_artifact(case, artifact_dir=tmp_path / "a", run_root=run_root).read_text())
    assert first["status"] == "parsed"

    edited = dataclasses.replace(case, deck=case.deck.replace("RUNSUM", "").replace("SEPARATE", ""))
    _use_fake_flow(monkeypatch, _FakeFlow(files={}))
    run_flow(edited, run_root)
    second = json.loads(build_artifact(edited, artifact_dir=tmp_path / "a", run_root=run_root).read_text())

    assert not (run_root / case.key / rsm).exists()
    assert second["status"] == "flow-run"
    assert second["series"] == []
    assert second["deckHash"] == deck_hash(edited.deck)


def test_a_failed_run_keeps_the_previous_run_and_publishes_nothing_new(tmp_path, monkeypatch):
    case = _wf_bl1d_fixture_case()
    rsm = f"{case.deck_name.removesuffix('.DATA')}.RSM"
    run_root = tmp_path / "runs"
    _use_fake_flow(monkeypatch, _FakeFlow(files={rsm: (FIXTURES / "wf_bl1d_sample.RSM").read_text()}))
    run_flow(case, run_root)
    before = (run_root / case.key / rsm).read_text()

    edited = dataclasses.replace(case, deck=case.deck + "\n-- edited\n")
    _use_fake_flow(monkeypatch, _FakeFlow(files={rsm: "half-written\n"}, fail=True))
    with pytest.raises(subprocess.CalledProcessError):
        run_flow(edited, run_root)

    assert (run_root / case.key / rsm).read_text() == before
    assert sorted(p.name for p in run_root.iterdir() if p.is_dir()) == [case.key]
    with pytest.raises(RuntimeError, match="not wf_bl1d's current deck"):
        build_artifact(edited, artifact_dir=tmp_path / "a", run_root=run_root)


def test_build_artifact_refuses_a_run_of_another_deck(tmp_path):
    case = _wf_bl1d_fixture_case()
    run_dir = tmp_path / "runs" / case.key
    run_dir.mkdir(parents=True)
    _record_run(run_dir, dataclasses.replace(case, deck=case.deck + "\n-- other\n"), "flow 2026.10")

    with pytest.raises(RuntimeError, match="current deck"):
        build_artifact(case, artifact_dir=tmp_path / "a", run_root=tmp_path / "runs")


@pytest.mark.parametrize("version, rc", [("Error: unknown option\n", 2), ("", 0)])
def test_a_flow_that_cannot_report_its_version_records_nothing(tmp_path, monkeypatch, version, rc):
    case = _wf_bl1d_fixture_case()
    fake = _FakeFlow(version=version, version_rc=rc)
    _use_fake_flow(monkeypatch, fake)

    with pytest.raises(RuntimeError, match="flow --version"):
        run_flow(case, tmp_path / "runs")
    assert fake.runs == 0
    assert not (tmp_path / "runs" / case.key).exists()
    with pytest.raises(RuntimeError, match="flow --version"):
        build_artifact(case, artifact_dir=tmp_path / "a", run_root=tmp_path / "runs")


def test_a_run_with_other_flow_options_is_not_published(tmp_path, monkeypatch):
    # #166 review: a gravity-off run, then only the case's Flow option changed to gravity on. The
    # gravity-off curves were published with `--enable-gravity=true` in their provenance.
    case = dataclasses.replace(_wf_bl1d_fixture_case(), flow_args=("--enable-gravity=false",))
    rsm = f"{case.deck_name.removesuffix('.DATA')}.RSM"
    run_root = tmp_path / "runs"
    _use_fake_flow(monkeypatch, _FakeFlow(files={rsm: (FIXTURES / "wf_bl1d_sample.RSM").read_text()}))
    run_flow(case, run_root)
    assert json.loads(build_artifact(case, artifact_dir=tmp_path / "a", run_root=run_root).read_text())["status"] == "parsed"

    gravity_on = dataclasses.replace(case, flow_args=("--enable-gravity=true",))
    with pytest.raises(RuntimeError, match="was run with Flow options"):
        build_artifact(gravity_on, artifact_dir=tmp_path / "a", run_root=run_root)


def test_flow_reads_the_deck_staged_in_its_own_run_directory(tmp_path, monkeypatch):
    # #166 review: two overlapping runs of one case shared one input deck path, so the first could
    # run the second's deck under its own deck hash. Each run now stages its deck privately.
    case = _wf_bl1d_fixture_case()
    other = dataclasses.replace(case, deck=case.deck + "\n-- porosity 0.30\n")
    run_root = tmp_path / "runs"
    seen = {}

    class Overlapping(_FakeFlow):
        def __call__(self, argv, **kwargs):
            if argv[1:] != ["--version"] and "first" not in seen:
                seen["first"] = True
                # A second run of the same case starts and finishes while the first is paused just
                # before Flow opens its deck.
                run_flow(other, run_root)
                seen["first_deck"] = Path(argv[1]).read_text(encoding="utf-8")
                seen["first_deck_dir"] = Path(argv[1]).parent
                seen["first_out"] = Path(next(a for a in argv if a.startswith("--output-dir=")).split("=", 1)[1])
            return super().__call__(argv, **kwargs)

    _use_fake_flow(monkeypatch, Overlapping())
    run_flow(case, run_root)

    assert seen["first_deck"] == case.deck
    assert seen["first_deck_dir"] == seen["first_out"]
    record = json.loads((run_root / case.key / RUN_RECORD_FILE).read_text())
    assert record["deckSha256"] == deck_hash(case.deck)


def test_a_rerun_cannot_replace_a_run_while_build_artifacts_reads_it(tmp_path, monkeypatch):
    # #166 review: build-artifacts validated RUN.json, a rerun of another deck replaced the
    # directory, and the other deck's curves were published under this deck's hash.
    case = _wf_bl1d_fixture_case()
    other = dataclasses.replace(case, deck=case.deck + "\n-- porosity 0.30\n")
    rsm = f"{case.deck_name.removesuffix('.DATA')}.RSM"
    sample = (FIXTURES / "wf_bl1d_sample.RSM").read_text()

    class ByDeck(_FakeFlow):
        """The 0.30 deck writes no summary, so publishing its run shows up as `flow-run`."""

        def __call__(self, argv, **kwargs):
            if argv[1:] != ["--version"]:
                self.files = {} if "porosity 0.30" in Path(argv[1]).read_text() else {rsm: sample}
            return super().__call__(argv, **kwargs)

    run_root = tmp_path / "runs"
    _use_fake_flow(monkeypatch, ByDeck())
    run_flow(case, run_root)

    rerun = {}
    parse = artifacts._build_series

    def paused(c, run_dir):
        # The record is checked; a rerun of the other deck starts before the summary is parsed.
        rerun["thread"] = threading.Thread(target=run_flow, args=(other, run_root))
        rerun["thread"].start()
        rerun["thread"].join(timeout=0.5)
        rerun["blocked"] = rerun["thread"].is_alive()
        return parse(c, run_dir)

    monkeypatch.setattr(artifacts, "_build_series", paused)
    artifact = json.loads(build_artifact(case, artifact_dir=tmp_path / "a", run_root=run_root).read_text())
    rerun["thread"].join(timeout=10)

    assert rerun["blocked"]
    assert artifact["status"] == "parsed"
    assert artifact["deckHash"] == deck_hash(case.deck)
    assert json.loads((run_root / case.key / RUN_RECORD_FILE).read_text())["deckSha256"] == deck_hash(other.deck)


def test_build_artifacts_during_a_rerun_swap_waits_for_the_new_run(tmp_path, monkeypatch):
    # #166 review: an identical rerun had removed the old run directory and not yet renamed the
    # new one in. build-artifacts took that gap for a case never run and overwrote the parsed
    # artifact with empty deck-ready metadata.
    case = _wf_bl1d_fixture_case()
    rsm = f"{case.deck_name.removesuffix('.DATA')}.RSM"
    run_root = tmp_path / "runs"
    _use_fake_flow(monkeypatch, _FakeFlow(files={rsm: (FIXTURES / "wf_bl1d_sample.RSM").read_text()}))
    run_flow(case, run_root)

    gap = {}
    remove = shutil.rmtree

    def build():
        path = build_artifact(case, artifact_dir=tmp_path / "a", run_root=run_root)
        gap["artifact"] = json.loads(path.read_text())

    def rmtree(path, *args, **kwargs):
        remove(path, *args, **kwargs)
        if Path(path) == run_root / case.key and "thread" not in gap:
            # The old run is gone and the new one is not yet in place.
            gap["thread"] = threading.Thread(target=build)
            gap["thread"].start()
            gap["thread"].join(timeout=0.5)
            gap["blocked"] = gap["thread"].is_alive()

    monkeypatch.setattr(artifacts.shutil, "rmtree", rmtree)
    run_flow(case, run_root)
    gap["thread"].join(timeout=10)

    assert gap["blocked"]
    assert gap["artifact"]["status"] == "parsed"
    assert gap["artifact"]["series"]

