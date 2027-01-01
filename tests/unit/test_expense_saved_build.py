"""The installed window consumes exactly the programs exercised by direct DAP."""
import json
from pathlib import Path
import sys

import pytest
import yaml

from scripts.verification import expense_saved_build as saved


def test_workflow_validates_direct_report_before_launching_a_separate_window():
    workflow = yaml.safe_load(Path(".github/workflows/portable-ci.yml").read_bytes())
    steps = workflow["jobs"]["linux"]["steps"]
    direct, = [s for s in steps if s.get("id") == "saved_build"]
    window, = [s for s in steps if "--compare-editor" in s.get("run", "")]
    assert direct["if"] == window["if"] and steps.index(direct) + 1 == steps.index(window)
    assert all(term in direct["if"] for term in ("3.11", "push", "refs/heads/main"))
    assert "xvfb-run" not in direct["run"] and "--retain-programs" in direct["run"]
    text = direct["run"]
    assert text.index("--retain-programs") < text.index("jq -e") < text.index("mv ") < text.index("$GITHUB_OUTPUT")
    assert window["env"]["RENTGEN_SAVED_REPORT_SHA256"] == "${{ steps.saved_build.outputs.report }}"
    shell = window["run"]
    assert shell.index("RENTGEN_SAVED_REPORT_SHA256") < shell.index("xvfb-run") < shell.rindex("RENTGEN_SAVED_REPORT_SHA256")
    assert "--example notices" in shell and "--bin rentgen-expense" not in shell
    upload, = [s for s in steps if "output/saved-expense.json" in s.get("with", {}).get("path", "")]
    paths = upload["with"]["path"].splitlines()
    assert upload["if"] == "always()" and "output/saved-editor.json" in paths
    assert all("expense-saves" not in p and "RUNNER_TEMP" not in p for p in paths)


@pytest.fixture
def handoff(tmp_path):
    if sys.platform != "linux":
        pytest.skip("Only the Linux window receives these two private programs")
    folder = tmp_path / "expense-saves"
    folder.mkdir(mode=0o700)
    rows = [dict(revision=0, source_sha256=saved.file_hash(saved.MODULE))]
    for number in (1, 2):
        path = folder / f"program-{number}"
        path.write_bytes(f"synthetic {number}".encode())
        path.chmod(0o500)
        rows.append(dict(revision=number, build_inputs_id=str(number) * 64,
                         source_sha256="c" * 64, executable_sha256=saved.file_hash(path)))
    report = tmp_path / "saved-expense.json"
    document = dict(schema="rentgen.expense.saved-build/1", source_commit="a" * 40,
                    source_tree="b" * 40, run="42/1", verifier_sha256=saved.file_hash(Path(saved.__file__)),
                    lock_sha256=saved.file_hash(saved.PRODUCT / "Cargo.lock"),
                    scenario_sha256=saved.file_hash(saved.PRODUCT / "fixtures/expense.json"), builds=rows)
    report.write_bytes(saved.canonical(document) + b"\n")
    return folder, report, document["source_commit"], document["source_tree"], document["run"], saved.file_hash(report)


def test_handoff_rejects_replaced_files_and_reordered_builds(handoff):
    folder, report, *_, pin = handoff
    original = json.loads(report.read_bytes())
    assert saved.retained_builds(*handoff) == original["builds"][1:]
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
    "source_commit", "source_tree", "run", "verifier_sha256", "lock_sha256", "scenario_sha256",
    "reversed", "duplicate", "text", "boolean", "canonical", "repinned", "extra",
])
def test_other_report_even_with_a_fresh_file_digest_is_refused(handoff, key):
    folder, report, *identity, pin = handoff
    doc = json.loads(report.read_bytes())
    _, first, second = doc["builds"]
    if key == "reversed":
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


@pytest.mark.parametrize("mode", ["alias", "link", "writable", "folder", "report"])
def test_only_private_regular_files_are_eligible(handoff, mode):
    folder, report, *_ = handoff
    path = folder / "program-2"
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
