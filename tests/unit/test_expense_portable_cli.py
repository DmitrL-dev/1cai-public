"""Exercise the reference gates without running an expense process or faking a host session."""
from pathlib import Path

import pytest
import yaml

from scripts.verification import expense_portable_cli as cli


ROOT = Path(__file__).resolve().parents[2]
SOURCE = "a" * 40
REFERENCE = dict(schema=1, source=SOURCE, run="42", attempt="2", scope="expense-local-replay",
                 native_session=False, scenario="a" * 64, client_module="b" * 64, debug="c" * 64)


def test_only_the_three_mac_targets_and_windows_are_accepted():
    assert cli.check_host("windows-2022", "Windows", "X64", "win32", "AMD64") == "windows-x64"
    assert cli.check_host("macos-26", "macOS", "ARM64", "darwin", "arm64", "26.1", "arm64") == "macos-arm64"
    assert cli.check_host("macos-15", "macOS", "ARM64", "darwin", "arm64", "15.7.2", "arm64") == "macos-15-arm64"
    with pytest.raises(AssertionError, match="VERSION"):
        cli.check_host("macos-15", "macOS", "ARM64", "darwin", "arm64", "26.1", "arm64")
    with pytest.raises(AssertionError, match="HOST"):
        cli.check_host("macos-15", "macOS", "X64", "darwin", "x86_64", "15.7.2", "x86_64")
    assert cli.check_host("macos-15-intel", "macOS", "X64", "darwin", "x86_64", "15.7.2", "x86_64") == "macos-x64"
    base = ["macos-26", "macOS", "ARM64", "darwin", "arm64", "26.1", "arm64"]
    for index, other in enumerate(["macos-latest", "Linux", "X64", "linux", "x86_64", "15.7", "x86_64"]):
        with pytest.raises(AssertionError):
            cli.check_host(*base[:index], other, *base[index + 1:])
    for version in (None, "26", "26.x", "26.1x", "26.1\n"):
        with pytest.raises(AssertionError, match="VERSION"):
            cli.check_host(*base[:5], version, "arm64")
    with pytest.raises(AssertionError, match="BINARY"):
        cli.check_host(*base[:-1], "arm64 x86_64")


def test_same_run_and_attempt_are_required_even_for_the_same_commit():
    cli.check_origin(REFERENCE, SOURCE, "42", "2")
    for key, value in dict(source="b" * 40, run="43", attempt="1", scope="expense-dap",
                           native_session=0, schema=True).items():
        with pytest.raises(AssertionError):
            cli.check_origin({**REFERENCE, key: value}, SOURCE, "42", "2")
    for key, bad in (("source", "a" * 8), ("run", "0"), ("attempt", "02")):
        invalid = {**REFERENCE, key: bad}
        with pytest.raises(AssertionError):
            cli.check_origin(invalid, invalid["source"], invalid["run"], invalid["attempt"])


def test_each_compared_artifact_is_bound_to_the_linux_replay():
    fields = ("explanation debug register query_input query trial_input trial trial_copy stock_rule stock_register stock_steps stock_paths "
              "workspace_input workspace advance_history advanced_workspace print_form "
              "replay_receipt application notices change prefix corrected").split()
    pins = {key: f"{n:064x}" for n, key in enumerate(fields)}
    result = {(k + "_sha256" if k in {"change", "prefix", "corrected"} else k): v for k, v in pins.items()}
    cli.check_pins(result, pins)
    for key in pins:
        with pytest.raises(AssertionError, match=key):
            cli.check_pins(result, {**pins, key: "f" * 64})


def test_dap_cannot_borrow_a_different_binary_replay_or_conditional_trace():
    checks = ("source_bytes input_pins program_and_path_refused stack locals paging stale_references hover watch "
              "read_only breakpoints stopOnEntry next stepBack reverseContinue source_before_entry one_ready_ack "
              "conditional_breakpoints conditional_reverse conditional_clear terminated disconnect invalid_frame "
              "duplicate_field").split()
    pin = "d" * 64
    hits = dict(lines=[89, 92], event_indexes=[16, 20, 23, 22, 23, 24, 23, 20], refused=4)
    report = dict(schema=1, scope="expense-dap", source=SOURCE, run="42", attempt="2", native_session=False,
                  platform="darwin", cli=pin, scenario=REFERENCE["scenario"], recording=REFERENCE["debug"],
                  module=REFERENCE["client_module"], step=6, events=25, breakpoint_lines=[89, 89, 89, 92, 92, 93],
                  conditional=hits, checks=checks)
    cli.check_dap(report, REFERENCE, pin, "darwin")
    for key, value in dict(source="b" * 40, run="41", attempt="3", native_session=0, platform="win32", cli="",
                           scenario="", module="", recording="", step=6.0, events=24, breakpoint_lines=[92],
                           conditional=dict(hits, refused=0), checks=checks[:-1] + ["disconnect"]).items():
        with pytest.raises(AssertionError):
            cli.check_dap({**report, key: value}, REFERENCE, pin, "darwin")


def test_each_mac_runs_both_checks_with_a_single_replay():
    jobs = yaml.safe_load((ROOT / ".github/workflows/expense.yml").read_bytes())["jobs"]
    assert "mac-cli" not in jobs
    job = jobs["portable"]
    assert job["strategy"]["fail-fast"] is False and job["runs-on"] == "${{ matrix.os }}"
    assert job["timeout-minutes"] == "${{ matrix.engine == 'webkit' && 40 || 20 }}"
    rows = job["strategy"]["matrix"]["include"]
    assert [row for row in rows if row["os"].startswith("macos-")] == [
        dict(os="macos-26", engine="chromium", target="macos-arm64"),
        dict(os="macos-15", engine="chromium", target="macos-15-arm64"),
        dict(os="macos-15-intel", engine="chromium", target="macos-x64")]
    assert len(rows) == 8
    assert {(row["os"], row["engine"]) for row in rows if "target" not in row} == {
        ("ubuntu-22.04", "chromium"), ("ubuntu-22.04", "firefox"), ("ubuntu-22.04", "webkit"),
        ("windows-2022", "chromium"), ("windows-2022", "cli")}
    steps = job["steps"]
    inputs, = [s for s in steps if s.get("uses", "").startswith("actions/download-artifact@")]
    assert inputs["id"] == "page_bytes"
    host_setup, driver, publish = [s for s in steps if s.get("if") == "startsWith(matrix.os, 'macos-')"]
    assert host_setup["uses"].startswith("actions/setup-python@")
    assert driver["env"]["HOST_LABEL"] == "${{ matrix.os }}"
    assert "expense_portable_cli.py" in driver["run"]
    assert publish["uses"].startswith("actions/upload-artifact@")
    assert publish["with"]["name"] == "expense-cli-${{ matrix.target }}"
    # A native failure keeps the job red, while the browser still gets a
    # chance to report. Never run the page if an input or install failed.
    previous = inputs
    for key, guard in (("node_runtime", ""), ("browser_bin", " && matrix.engine != 'cli'"), ("portable", "")):
        step, = [s for s in steps if s.get("id") == key]
        assert steps.index(previous) < steps.index(step)
        assert step["if"] == "${{ !cancelled() && steps." + previous["id"] + ".outcome == 'success'" + guard + " }}"
        previous = step
    assert not any(s.get("continue-on-error") for s in steps)
    assert "expense-portable.mjs" in previous["run"]


def test_matrix_uses_the_exact_replay_and_keeps_architectures_separate():
    wf = yaml.safe_load((ROOT / ".github/workflows/expense.yml").read_bytes())
    triggers = wf.get("on", wf.get(True))
    script = "scripts/verification/expense_portable_cli.py"
    for event in ("push", "pull_request"):
        assert {script, "tests/unit/test_expense_portable_cli.py"} <= set(triggers[event]["paths"])
    jobs = wf["jobs"]
    portable = jobs["portable"]
    names = [step["with"]["name"] for step in portable["steps"]
             if step.get("uses", "").startswith("actions/upload-artifact@")
             and "matrix.engine" in step["with"]["name"]]
    assert len(names) == 2 and all("matrix.os == 'macos-15' && '-arm64-15'" in name
                                   and "matrix.os == 'macos-15-intel' && '-intel'" in name for name in names)
    assert portable["needs"] == "replay"
    steps = portable["steps"]
    fetch, = [s["with"] for s in steps if s.get("uses", "").startswith("actions/download-artifact@")]
    assert fetch == {"artifact-ids": "${{ needs.replay.outputs.artifact_id }}",
                     "merge-multiple": True, "path": "output/expense"}
    for label in ('"$HOST_LABEL"', "windows-2022"):
        command = f"python -I -B ../../{script} {label}"
        driver, = [s for s in steps if command in s.get("run", "")]
        assert driver["working-directory"] == "rust/posting-core"
        assert "test --locked --offline --all-targets" in driver["run"]
    upload, = [s["with"] for s in steps if s.get("with", {}).get("name") == "expense-cli-${{ matrix.target }}"]
    assert upload["name"] == "expense-cli-${{ matrix.target }}" and upload["if-no-files-found"] == "error"
    assert upload["path"].splitlines() == [
        "rust/posting-core/target/release/rentgen-expense", "LICENSE", "output/NOTICES.txt",
        "output/${{ matrix.target }}-cli.json", "output/dap-${{ matrix.target }}.json"]
