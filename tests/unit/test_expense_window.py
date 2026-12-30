"""Receipt checks only. Launch the editor in the independent expense workflow."""
from pathlib import Path
import re

import pytest
import yaml

from scripts.verification.editor_workbench import expense_window as window


PINS = dict(cli_sha256="a" * 64, scenario_sha256="b" * 64, source_sha256="c" * 64)
API = "1.135.0"


def observed():
    return dict(schema=1, api_version=API, **PINS, source_reference=1, lines=[67, 71, 93, 92],
                callers=[48] * 4, reasons=["entry", "step", "breakpoint", "step"],
                variables=["ide", "custom", "ide", "ide"], breakpoint="ide", document="RN-002",
                installed=True, command="rentgenExpense.debugDemo", second_start_refused=True,
                language="rentgen-expense-bsl", breakpoint_command="editor.debug.action.toggleBreakpoint",
                disconnect=True, adapter_exit_observed=True,
                expected_revision=0, revision=0, sku="CABLE", requested=110000, available=107500,
                movements=0, stale_frame=True, stale_variables=True, terminated=True)


def test_preserve_dap_request_provenance():
    receipt = observed()
    assert window.verify_observation(receipt, API, PINS) == receipt
    receipt.update(variables=["ide"] * 4, breakpoint="ide")
    assert window.verify_observation(receipt, API, PINS) == receipt


@pytest.mark.parametrize("change", [
    dict(lines=[67, 71, 92, 93]), dict(callers=[48] * 3), dict(stale_frame=1),
    dict(stale_variables=False), dict(source_reference=True), dict(revision=False),
    dict(requested=107500), dict(available=107500.0), dict(document="RN-001"),
    dict(source_sha256=PINS["cli_sha256"]), dict(movements=1), dict(terminated=False),
    dict(installed=False), dict(command="fake"), dict(second_start_refused=False),
    dict(disconnect=False), dict(adapter_exit_observed=0), dict(breakpoint="custom"),
    dict(breakpoint="skipped"), dict(variables=["ide"] * 3), dict(variables=["unknown"] * 4),
    dict(path="local"), dict(api_version="1.134.0"), dict(cli_sha256="d" * 64),
    dict(reasons=["step"] * 4), dict(scenario_sha256="d" * 64),
])
def test_reject_false_or_unbound_dap_receipt(change):
    with pytest.raises(window.Rejected):
        window.verify_observation({**observed(), **change}, API, PINS)


@pytest.mark.parametrize("label, code", [
    ("TIMEOUT_FOCUS_71", "TIMEOUT_FOCUS_71"), ("STACK_93", "STACK_93"),
    ("STACK_93\n::error::unexpected", "OBSERVER"), ({"details": 1}, "OBSERVER"),
])
def test_only_bounded_diagnostics(label, code):
    with pytest.raises(window.Rejected, match="^" + code + "$"):
        window.verify_observation({"error": label}, API, PINS)


def test_real_editor_uses_same_run_adapter_without_workspace_program():
    assert "contributes" not in window.manifest()
    product = window.ROOT / "integrations/expense-debug/package.json"
    import json
    contribution, = json.loads(product.read_bytes())["contributes"]["debuggers"]
    assert set(contribution) == {"type", "label"} and contribution["type"] == "rentgen-expense"
    probe = (window.HERE / "expense-window.cjs").read_text("utf-8")
    assert all(name not in probe for name in ("DebugAdapterExecutable", "startDebugging(", "registerDebugConfigurationProvider"))
    assert "command(launchCommand)" in probe
    root = Path(__file__).resolve().parents[2]
    assert root == window.ROOT
    workflow = yaml.safe_load((root / ".github/workflows/expense.yml").read_text("utf-8"))
    jobs = workflow["jobs"]
    assert jobs["replay"]["outputs"]["cli_sha256"] == "${{ steps.cli.outputs.sha256 }}"
    job = jobs["independent"]
    assert job["needs"] == "replay"
    assert job["env"]["RENTGEN_CLI_SHA256"] == "${{ needs.replay.outputs.cli_sha256 }}"
    download, = [s for s in job["steps"] if s.get("uses", "").startswith("actions/download-artifact@")]
    assert download["with"]["artifact-ids"] == "${{ needs.replay.outputs.artifact_id }}"
    commands = "\n".join(s.get("run", "") for s in job["steps"])
    assert commands.index("sha256sum -c -") < commands.index("chmod 755")
    assert "xvfb-run" in commands and "expense_window.py" in commands and "--no-sandbox" not in commands
    script = (root / "scripts/verification/expense_users.py").read_text("utf-8")
    pinned, = re.findall(r'^IMAGE = "(ubuntu@sha256:[0-9a-f]{64})"$', script, re.M)
    assert "docker pull " + pinned in commands
