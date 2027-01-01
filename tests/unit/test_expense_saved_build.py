"""The installed window consumes exactly the programs exercised by direct DAP."""
import json
from pathlib import Path
import sys

import pytest
import yaml

from scripts.verification import expense_saved_build as saved


def test_workflow_validates_direct_report_before_launching_a_separate_window():
    workflow = yaml.safe_load(Path(".github/workflows/portable-ci.yml").read_bytes())
    producer = workflow["jobs"]["linux"]
    consumer = workflow["jobs"]["saved-editor"]
    assert producer["runs-on"] == "ubuntu-24.04"
    assert consumer["runs-on"] == "ubuntu-22.04" and consumer["needs"] == "linux"
    steps = producer["steps"]
    direct, = [s for s in steps if s.get("id") == "saved_build"]
    transfer, = [s for s in steps if s.get("id") == "direct_upload"]
    assert steps.index(direct) + 1 == steps.index(transfer)
    ready, = [s for s in steps if s.get("id") == "qualified_inputs"]
    push = "github.event_name == 'push' && github.ref == 'refs/heads/main'"
    target = "matrix.python == '3.11' && " + push
    assert ready["if"] == "success() && " + target
    assert ready["with"]["name"] == "semantic-development-linux-py311-x86_64"
    timing = steps[steps.index(ready) + 1:steps.index(direct)]
    assert len(timing) == 4 and all("contains(github.event.head_commit.message," in s["if"] for s in timing)
    assert direct["if"] == target + " && !cancelled() && steps.qualified_inputs.outcome == 'success'"
    assert transfer["if"] == target + " && !cancelled() && steps.saved_build.outcome == 'success'"
    assert consumer["if"] == (push + " && !cancelled() && (needs.linux.result == 'success' || "
                              "(needs.linux.outputs.saved_archive != '' && needs.linux.outputs.saved_report != ''))")
    assert all("continue-on-error" not in s for s in [ready, *timing, direct, transfer])
    assert "xvfb-run" not in direct["run"] and "--replay" not in direct["run"]
    text = direct["run"]
    assert text.index('python -I -B "$script"') < text.index("jq -e") < text.index("mv ") < text.index("$GITHUB_OUTPUT")
    assert transfer["with"]["path"] == "output/saved-expense.json"
    assert producer["outputs"] == {"saved_report": "${{ steps.saved_build.outputs.report }}",
                                   "saved_archive": "${{ steps.direct_upload.outputs.artifact-id }}"}
    steps = consumer["steps"]
    download, = [s for s in steps if "download-artifact@" in s.get("uses", "")]
    assert download["with"] == {"artifact-ids": "${{ needs.linux.outputs.saved_archive }}",
                                "merge-multiple": True, "path": "output/direct"}
    assert consumer["env"]["RENTGEN_DIRECT_REPORT_SHA256"] == "${{ needs.linux.outputs.saved_report }}"
    replay, = [s for s in steps if s.get("id") == "replay"]
    window, = [s for s in steps if "--compare-editor" in s.get("run", "")]
    assert steps.index(download) < steps.index(replay) == steps.index(window) - 1
    text = replay["run"]
    assert text.index("RENTGEN_DIRECT_REPORT_SHA256") < text.index("--replay") < text.index("jq -e")
    assert text.index("exchanges==") < text.index("mv ") < text.index("$GITHUB_OUTPUT")
    assert window["env"]["RENTGEN_SAVED_REPORT_SHA256"] == "${{ steps.replay.outputs.report }}"
    shell = window["run"]
    assert shell.index("RENTGEN_SAVED_REPORT_SHA256") < shell.index("xvfb-run") < shell.rindex("RENTGEN_SAVED_REPORT_SHA256")
    assert "--example notices" in shell and "--bin rentgen-expense" not in shell and "--no-sandbox" not in shell
    upload, = [s for s in steps if "upload-artifact@" in s.get("uses", "")]
    assert upload["if"] == "always()"
    assert upload["with"]["path"].splitlines() == ["output/saved-replay.json", "output/saved-editor.json"]


def test_windows_rebuild_consumes_only_the_direct_receipt_and_exports_no_programs():
    jobs = yaml.safe_load(Path(".github/workflows/portable-ci.yml").read_bytes())["jobs"]
    windows = jobs["saved-windows"]
    assert windows["runs-on"] == "windows-2022" and windows["needs"] == "linux"
    assert windows["if"] == jobs["saved-editor"]["if"]
    assert windows["env"]["RENTGEN_DIRECT_REPORT_SHA256"] == "${{ needs.linux.outputs.saved_report }}"
    steps = windows["steps"]
    download, = [s for s in steps if "download-artifact@" in s.get("uses", "")]
    upload, = [s for s in steps if "upload-artifact@" in s.get("uses", "")]
    assert download["with"] == {"artifact-ids": "${{ needs.linux.outputs.saved_archive }}",
                                "merge-multiple": True, "path": "output/direct"}
    assert upload["with"]["path"] == "output/saved-editor-windows.json"
    assert upload["with"]["if-no-files-found"] == "error" and steps[-1] is upload
    assert "if" not in upload and all("continue-on-error" not in s for s in steps)
    build, = [s for s in steps if "cargo +1.92.0" in s.get("run", "")]
    window, = [s for s in steps if "expense_windows.py --saved" in s.get("run", "")]
    assert window["env"]["CARGO_NET_OFFLINE"] == "true"
    assert steps.index(download) < steps.index(build) < steps.index(window) < len(steps) - 2
    assert build["run"].index("RENTGEN_DIRECT_REPORT_SHA256") < build["run"].index("cargo +1.92.0")
    assert "build_inputs_id" in steps[-2]["run"] and "executable_sha256" in steps[-2]["run"]


def test_windows_execution_does_not_inherit_the_build_profile(monkeypatch):
    monkeypatch.setenv("SYSTEMROOT", r"D:\Windows")
    monkeypatch.setenv(saved.STAMP, "foreign")
    monkeypatch.setattr(saved, "sys", type("Host", (), {"platform": "win32"}))
    assert saved.runtime_env() == dict(LANG="C.UTF-8", TZ="UTC", SYSTEMROOT=r"D:\Windows")
    assert saved.native_filename("rentgen-expense") == "rentgen-expense.exe"
    assert saved.native_filename("program-2") == "program-2.exe"


def test_replay_restores_only_the_three_public_fixture_inputs():
    snapshot = dict(project_id="e45628fd-d440-493d-a082-d1b4019a285f", snapshot_id="c" * 64, manifest_hash="f" * 64)
    expected = saved.expected_inputs(Path.cwd(), snapshot)
    selected = expected[1][0]["selection"]
    builds = [dict(revision=i, source_sha256=saved.digest(raw), module_input_id=row["proof"]["module_input_id"],
                   build_inputs_id=row["proof"]["build_inputs_id"]) for i, (row, raw) in enumerate(expected)]
    direct = dict(scope="installed-core-linux-owned-dap", original_detached=True, mismatched_module_refused=True,
                  native_session=False, database_applied=False, release_authority=False, rust="1.92.0", profile="dev",
                  retained=selected["source_set"], proposal_content_id=selected["proposal_content_id"], builds=builds)
    entries = saved.replay_inputs(direct, Path.cwd())
    for (result, actual), (source, raw) in zip(entries, expected, strict=True):
        assert actual == raw
        assert result == {"proof": {k: source["proof"][k] for k in
                                    ("build_inputs_id", "module_input_id", "saved_sha256", "origin")}}
    assert entries[1][1] == entries[2][1] and entries[1][0] != entries[2][0]
    for path, value in [
        (("original_detached",), False), (("release_authority",), True), (("proposal_content_id",), "b" * 64),
        (("retained", "other_sha256"), "a" * 64), (("retained", "files"), 4.0),
        (("builds",), [builds[0], builds[2], builds[1]]), (("builds", 1, "revision"), True),
        (("builds", 1, "build_inputs_id"), builds[2]["build_inputs_id"]),
        (("builds", 2, "module_input_id"), builds[1]["module_input_id"]),
        (("builds", 1, "source_sha256"), builds[0]["source_sha256"]),
    ]:
        document = json.loads(saved.canonical(direct))
        node = document
        for key in path[:-1]:
            node = node[key]
        node[path[-1]] = value
        with pytest.raises(AssertionError):
            saved.replay_inputs(document, Path.cwd())


def test_second_host_may_only_change_binary_digests():
    first = [dict(revision=i, transcript_sha256=str(i) * 64, executable_sha256=str(i + 3) * 64,
                  refusals=["DAP_INPUT_MISMATCH"]) for i in range(3)]
    second = [dict(row, executable_sha256=str(i + 6) * 64) for i, row in enumerate(first)]
    saved.verify_replay(first, first)
    saved.verify_replay(first, second)
    for mutation in (dict(revision=True), dict(transcript_sha256="a" * 64), dict(refusals=[]),
                     dict(executable_sha256="6" * 64), dict(executable_sha256="z" * 64), dict(extra=True)):
        with pytest.raises(AssertionError):
            saved.verify_replay(first, [second[0], dict(second[1], **mutation), second[2]])


def overlap():
    return dict(overlap=dict(stacks=[[90, 49], [94, 49]], disconnected_revision=1, survivor_revision=2,
                             survivor_lines=[94, 93, 94], foreign_source_refusals=3,
                             position_milli=60000, requested_milli=110002, available_milli=107498),
                client_sha256=saved.file_hash(Path(saved.__file__).with_name("expense_dap.py")),
                same_line=dict(stacks=[[93, 48], [93, 49]], disconnected_revision=2, survivor_revision=0,
                               survivor_lines=[93, 92, 93], draft_lines=[93, 94, 93],
                               foreign_source_refusals=3, foreign_clear_refusals=2,
                               requested_milli=[110000, 110002], available_milli=[107500, 107498]),
                snapshot_recording_sha256="7" * 64, recording_sha256="8" * 64)


def test_overlap_requires_live_frames_and_the_same_survivor_after_disconnect():
    saved.verify_overlap(overlap())
    for field in overlap()["overlap"]:
        record = overlap()
        del record["overlap"][field]
        with pytest.raises(AssertionError):
            saved.verify_overlap(record)
    for change in (dict(disconnected_revision=True), dict(survivor_revision=1), dict(survivor_lines=[94, 94]),
                   dict(stacks=[[90, 49], [90, 49]]), dict(foreign_source_refusals=2), dict(available_milli=107500)):
        record = overlap()
        record["overlap"].update(change)
        with pytest.raises(AssertionError):
            saved.verify_overlap(record)
    for change in (dict(recording_sha256="0" * 63), dict(client_sha256="f" * 64)):
        with pytest.raises(AssertionError):
            saved.verify_overlap(dict(overlap(), **change))


def test_same_line_requires_two_texts_and_the_correct_stacks_before_and_after_disconnect():
    saved.verify_overlap(overlap())
    for field in overlap()["same_line"]:
        changed = overlap()
        del changed["same_line"][field]
        with pytest.raises(AssertionError):
            saved.verify_overlap(changed)
    for delta in (dict(stacks=[[93, 48], [93, 48]]), dict(stacks=[[93, 49], [93, 48]]),
                  dict(survivor_revision=False), dict(disconnected_revision=1),
                  dict(survivor_lines=[93, 94, 93]), dict(draft_lines=[93, 92, 93]),
                  dict(available_milli=[107500, 107500]), dict(requested_milli=[110002, 110000]),
                  dict(foreign_clear_refusals=1), dict(foreign_source_refusals=2)):
        changed = overlap()
        changed["same_line"].update(delta)
        with pytest.raises(AssertionError):
            saved.verify_overlap(changed)
    for pin in ("", "0" * 63, "g" * 64, overlap()["recording_sha256"]):
        with pytest.raises(AssertionError):
            saved.verify_overlap(dict(overlap(), snapshot_recording_sha256=pin))


@pytest.fixture
def handoff(tmp_path, monkeypatch):
    monkeypatch.setenv("RENTGEN_DIRECT_REPORT_SHA256", "d" * 64)
    if sys.platform != "linux":
        pytest.skip("Only the Linux runner uses a two-step file handoff")
    folder = tmp_path / "expense-saves"
    folder.mkdir(mode=0o700)
    rows = []
    for number in (0, 1, 2):
        path = folder / f"program-{number}"
        path.write_bytes(f"synthetic {number}".encode())
        path.chmod(0o500)
        sha = "c" * 64 if number else saved.file_hash(saved.MODULE)
        rows.append(dict(revision=number, build_inputs_id=str(number) * 64,
                         source_sha256=sha, executable_sha256=saved.file_hash(path)))
    report = tmp_path / "saved-replay.json"
    document = dict(schema="rentgen.expense.saved-replay/3", source_commit="a" * 40, **overlap(),
                    scope="replayed-saves-linux-owned-dap", direct_sha256="d" * 64,
                    source_tree="b" * 40, run="42/1", verifier_sha256=saved.file_hash(Path(saved.__file__)),
                    lock_sha256=saved.file_hash(saved.PRODUCT / "Cargo.lock"),
                    scenario_sha256=saved.file_hash(saved.PRODUCT / "fixtures/expense.json"), builds=rows)
    report.write_bytes(saved.canonical(document) + b"\n")
    return folder, report, document["source_commit"], document["source_tree"], document["run"], saved.file_hash(report)


def test_handoff_rejects_replaced_files_and_reordered_builds(handoff):
    folder, report, *_, pin = handoff
    original = json.loads(report.read_bytes())
    assert saved.retained_builds(*handoff) == original["builds"]
    first, second = folder / "program-1", folder / "program-2"
    third = folder / "swap"
    first.rename(third)
    second.rename(first)
    third.rename(second)
    with pytest.raises(AssertionError):
        saved.retained_builds(*handoff)
    first.unlink()
    first.symlink_to(second)
    with pytest.raises(AssertionError):
        saved.retained_builds(*handoff)
    assert saved.file_hash(report) == pin


@pytest.mark.parametrize("key", [
    "schema", "scope", "direct_sha256", "source_commit", "source_tree", "run", "verifier_sha256", "lock_sha256", "scenario_sha256",
    "reversed", "duplicate", "text", "boolean", "canonical", "repinned", "extra",
    "base-id", "base-digest", "base-text", "base-revision",
])
def test_other_report_even_with_a_fresh_file_digest_is_refused(handoff, key):
    folder, report, *identity, pin = handoff
    doc = json.loads(report.read_bytes())
    baseline, first, second = doc["builds"]
    if key == "base-id":
        baseline["build_inputs_id"] = first["build_inputs_id"]
    elif key == "base-digest":
        baseline["executable_sha256"] = second["executable_sha256"]
    elif key == "base-text":
        baseline["source_sha256"] = second["source_sha256"]
    elif key == "base-revision":
        baseline["revision"] = False
    elif key == "reversed":
        doc["builds"][1:] = [second, first]
    elif key == "duplicate":
        first["build_inputs_id"] = second["build_inputs_id"]
    elif key == "text":
        second["source_sha256"] = "d" * 64
    elif key == "boolean":
        first["revision"] = True
    elif key == "extra":
        doc["builds"].append(dict(first))
    elif key == "repinned":
        first["executable_sha256"] = "a" * 64
    elif key != "canonical":
        doc[key] = "different"
    report.write_bytes(saved.canonical(doc) + (b"\n\n" if key == "canonical" else b"\n"))
    for expected in (pin, saved.file_hash(report)):
        with pytest.raises((AssertionError, ValueError)):
            saved.retained_builds(folder, report, *identity, expected)


@pytest.mark.parametrize("number", [0, 2])
@pytest.mark.parametrize("mode", ["alias", "link", "writable", "folder", "report"])
def test_only_private_regular_files_are_eligible(handoff, mode, number):
    folder, report, *_ = handoff
    path = folder / f"program-{number}"
    if mode == "alias":
        (folder / "copy").hardlink_to(path)
    elif mode in ("link", "report"):
        path = report if mode == "report" else path
        moved = path.rename(path.with_suffix(".other"))
        path.symlink_to(moved)
    elif mode == "writable":
        path.chmod(0o700)
    else:
        folder.chmod(0o755)
    with pytest.raises(AssertionError):
        saved.retained_builds(*handoff)
