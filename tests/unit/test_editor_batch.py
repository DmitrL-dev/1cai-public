"""Control the reducer. The real Windows Host and its replay run in core-ci."""
from copy import deepcopy
import json
from pathlib import Path

import pytest
import yaml

from scripts.verification.editor_workbench import batch


def inputs():
    state = dict(profile=dict(registry="R", project_id="P", python="X", semantic=dict(module="M", sha256="a" * 64)),
                 head=dict(snapshot=dict(project_id="P", snapshot_id="b" * 64, manifest_hash="b" * 64)))
    images = batch.fixture()
    samples = []
    for trial, kind in batch.sequence():
        calls = [dict(ns=30, arguments_sha256=batch.sha(batch.compact(args).encode()))
                 for args, _ in batch.requests(state, images, kind)]
        samples.append(dict(trial=trial, kind=kind, requests=calls))
    observed = dict(schema=1, pid=123, snapshot="b" * 64, stale_last=True, recovered=True, warm_reads=2,
                    payload_sha256="193c1ce6bb43d5fddf3435f2b7b24106702d57f1515905e78d759bf98bdf3020",
                    samples=samples)
    return state, images, observed


def test_windows_job_replay_rebuilds_all_arguments_and_preserves_order():
    state, images, observed = inputs()
    batch.checked_observation(observed, state, images, 123)
    assert len(images) == 1024
    split = list(batch.requests(state, images, "split"))
    (command, full), = batch.requests(state, images, "single")
    assert [len(r["source_batch"]["sources"]) for _, r in split] == [8] * 4
    assert command[:-1] == ["X", "-I", "-m", "rentgen_core", "source-batch", "--registry", "R",
                           "--project", "P", "--snapshot", "b" * 64, "--semantic-module", "M",
                           "--semantic-sha256", "a" * 64]
    refs = json.loads(command[-1].removeprefix("--refs="))
    assert [r["relative_path"] for r in refs] == [f"Templates/T{i*32:04}.xml" for i in reversed(range(32))]
    assert [r for args, _ in split for r in json.loads(args[-1][7:])] == refs
    assert [r for _, page in split for r in page["source_batch"]["sources"]] == full["source_batch"]["sources"]
    assert full["source_batch"]["total_bytes"] == 262560
    assert [s["kind"] for s in observed["samples"]] == ["split", "single", "single", "split"] * 3


def test_untrusted_measurements_never_choose_process_arguments_or_publish_private_values():
    state, images, observed = inputs()
    for change in (dict(pid=124), dict(warm_reads=1), dict(stale_last=False), dict(recovered=1),
                   dict(snapshot="c" * 64), dict(payload_sha256="b" * 64), dict(path="private"),
                   dict(samples=observed["samples"][:-1])):
        with pytest.raises(RuntimeError):
            batch.checked_observation({**observed, **change}, state, images, 123)
    for change in (dict(trial=True), dict(kind="single"), dict(requests=[]), dict(arguments=["private"])):
        broken = deepcopy(observed)
        broken["samples"][0].update(change)
        with pytest.raises(RuntimeError):
            batch.checked_observation(broken, state, images, 123)
    for change in (dict(arguments_sha256="0" * 64), dict(ns=0), dict(ns=True), dict(ns=2**53),
                   dict(executable="private")):
        broken = deepcopy(observed)
        broken["samples"][1]["requests"][0].update(change)
        with pytest.raises(RuntimeError):
            batch.checked_observation(broken, state, images, 123)


@pytest.mark.parametrize("count", [1, 2, 4])
def test_one_job_per_cli_replay_and_only_its_exact_payload(count):
    state, images, _ = inputs()
    pages = list(batch.requests(state, images, "split"))
    expected = pages[0][1]
    envelope = dict(request_id="d35cc38f-60d4-4ea2-bf81-22e38c003a77", result=expected)
    clean = dict(peak_job_bytes=1234, elapsed_us=15, processes=count, payload=envelope)
    assert batch.checked_job(clean, expected) == {"peak_job_bytes": 1234, "processes": count}
    for change in (dict(peak_job_bytes=0), dict(processes=True), dict(processes=0), dict(processes=1.5),
                   dict(processes=2**32), dict(elapsed_us=-1), dict(refused="active_job")):
        with pytest.raises(batch.ReplayFailure) as err:
            batch.checked_job({**clean, **change}, expected)
        assert err.value.args == (46,)
    for change in (dict(payload={**envelope, "result": pages[1][1]}),
                   dict(payload={**envelope, "request_id": "-" * 36})):
        with pytest.raises(batch.ReplayFailure) as err:
            batch.checked_job({**clean, **change}, expected)
        assert err.value.args == (47,)


def test_diagnostic_stage_retains_the_first_failure_and_omits_private_data():
    with pytest.raises(batch.ReplayFailure) as err:
        with batch.stage(43), batch.stage(45):
            raise RuntimeError("private command")
    assert err.value.args == (45,) and "private" not in str(err.value)
    assert batch.REPLAY_STAGES[45] == "Job launch and drain"
    assert set(batch.REPLAY_STAGES) == set(range(41, 50))
    state, images, observed = inputs()
    observed["samples"][-1]["requests"][-1]["arguments_sha256"] = "0" * 64
    with pytest.raises(batch.ReplayFailure) as err:
        batch.checked_observation(observed, state, images, 123)
    assert err.value.args == (43,)


def test_each_sample_uses_the_sum_of_latencies_and_largest_replayed_peak(tmp_path):
    state, _, observed = inputs()
    batch.save(tmp_path / "inputs.json", state)
    batch.save(tmp_path / "observed.json", observed)
    pin = batch.sha((tmp_path / "inputs.json").read_bytes())
    jobs = tmp_path / "jobs.json"
    replay = [dict(peak_job_bytes=i, processes=2) for i in range(1, 31)]
    batch.save(jobs, replay)
    public = batch.report(tmp_path, pin, 123)
    assert [r["ns"] for r in public["samples"]] == [120, 30, 30, 120] * 3
    assert [r["peak_job_bytes"] for r in public["samples"]] == [4, 5, 6, 10, 14, 15, 16, 20, 24, 25, 26, 30]
    assert all(k not in json.dumps(public) for k in ["arguments_sha256", "registry", "project_id", "profile"])
    with pytest.raises(RuntimeError):
        batch.report(tmp_path, "0" * 64, 123)
    assert public["schema"] == 2
    assert public["inputs_sha256"] == "49a6d86a2379c4546eb813a2156c9d17edeb98bdd79b47fe06c34e43416928b9"
    assert [r["total_processes"] for r in public["samples"]] == [8, 2, 2, 8] * 3
    assert [count for row in public["samples"] for count in row["replay_processes"]] == [2] * 30
    for value in (replay[:-1], replay + replay[:1], [1, 2],
                  replay[:-1] + [dict(replay[-1], processes=True)],
                  replay[:-1] + [dict(replay[-1], argv="private")]):
        jobs.write_text(json.dumps(value), encoding="utf-8")
        with pytest.raises(RuntimeError):
            batch.report(tmp_path, pin, 123)


def test_real_installed_windows_observer_is_conditional_on_main_and_only_uploads_reduced_output():
    jobs = yaml.safe_load(Path(".github/workflows/core-ci.yml").read_bytes())["jobs"]
    steps = jobs["native-editor-workbench"]["steps"]
    run, = [step for step in steps if "BATCH_INVENTORY" in step.get("env", {})]
    assert run["env"]["BATCH_INVENTORY"] == run["env"]["PROJECT_PEER"].replace("[editor-projects]", "[batch-inventory]")
    assert "if ($env:BATCH_INVENTORY -eq 'true') { $projectArgs += '--batch-inventory' }" in run["run"]
    assert "editor_workbench/run.py @projectArgs" in run["run"]
    upload, = [step for step in steps if step.get("id") == "editor_evidence"]
    assert [p.split("/")[-1] for p in upload["with"]["path"].splitlines() if "batch" in p] == ["editor-batch.json"]
