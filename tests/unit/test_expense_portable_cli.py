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
    fields = ("explanation debug register query_input query trial_input trial trial_copy stock_rule "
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


def test_mac_pairs_share_only_their_own_runner_queue():
    jobs = yaml.safe_load((ROOT / ".github/workflows/expense.yml").read_bytes())["jobs"]
    # At most one job running and one pending. A third could evict a waiting job.
    groups = {}
    for key, suffix in (("mac-cli", "native"),
                        ("portable", "${{ startsWith(matrix.os, 'macos-') && 'native' || matrix.engine }}")):
        job = jobs[key]
        assert job["strategy"]["fail-fast"] is False
        assert job["concurrency"] == {
            "group": "expense-${{ github.run_id }}-${{ github.run_attempt }}-${{ matrix.os }}-" + suffix,
            "cancel-in-progress": False,
        }
        for row in job["strategy"]["matrix"]["include"]:
            host = row["os"]
            kind = "native" if host.startswith("macos-") else row["engine"]
            groups.setdefault((host, kind), []).append(row.get("engine", key))
    for (host, _), jobs_in_group in groups.items():
        if host.startswith("macos-"):
            assert jobs_in_group == ["mac-cli", "chromium"]
        else:
            assert len(jobs_in_group) == 1


def test_matrix_uses_the_exact_replay_and_keeps_architectures_separate():
    wf = yaml.safe_load((ROOT / ".github/workflows/expense.yml").read_bytes())
    triggers = wf.get("on", wf.get(True))
    script = "scripts/verification/expense_portable_cli.py"
    for event in ("push", "pull_request"):
        assert {script, "tests/unit/test_expense_portable_cli.py"} <= set(triggers[event]["paths"])
    jobs = wf["jobs"]
    mac = jobs["mac-cli"]
    assert mac["runs-on"] == "${{ matrix.os }}"
    assert mac["strategy"]["matrix"]["include"] == [
        dict(os="macos-26", target="macos-arm64"), dict(os="macos-15", target="macos-15-arm64"),
        dict(os="macos-15-intel", target="macos-x64")]
    portable = jobs["portable"]
    hosts = [row["os"] for row in portable["strategy"]["matrix"]["include"]
             if row["engine"] == "chromium" and row["os"].startswith("macos-")]
    assert hosts == [row["os"] for row in mac["strategy"]["matrix"]["include"]]
    names = [step["with"]["name"] for step in portable["steps"]
             if step.get("uses", "").startswith("actions/upload-artifact@")
             and "matrix.engine" in step["with"]["name"]]
    assert len(names) == 2 and all("matrix.os == 'macos-15' && '-arm64-15'" in name
                                   and "matrix.os == 'macos-15-intel' && '-intel'" in name for name in names)
    for job, label in ((mac, '"$HOST_LABEL"'), (jobs["portable"], "windows-2022")):
        assert job["needs"] == "replay"
        steps = job["steps"]
        fetch, = [s["with"] for s in steps if s.get("uses", "").startswith("actions/download-artifact@")]
        assert fetch == {"artifact-ids": "${{ needs.replay.outputs.artifact_id }}",
                         "merge-multiple": True, "path": "output/expense"}
        driver, = [s for s in steps if script in s.get("run", "")]
        assert driver["working-directory"] == "rust/posting-core"
        assert "test --locked --offline --all-targets" in driver["run"]
        assert f"python -I -B ../../{script} {label}" in driver["run"]
    upload = mac["steps"][-1]["with"]
    assert upload["name"] == "expense-cli-${{ matrix.target }}" and upload["if-no-files-found"] == "error"
    assert upload["path"].splitlines() == [
        "rust/posting-core/target/release/rentgen-expense", "LICENSE", "output/NOTICES.txt",
        "output/${{ matrix.target }}-cli.json", "output/dap-${{ matrix.target }}.json"]
