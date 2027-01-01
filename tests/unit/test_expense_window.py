"""Receipt checks only. Launch the editor in the independent expense workflow."""
from pathlib import Path
import re
import subprocess
import sys
from types import SimpleNamespace

import pytest
import yaml

from scripts.verification.editor_workbench import expense_window as window


PINS = dict(cli_sha256="a" * 64, scenario_sha256="b" * 64, source_sha256="c" * 64)
API = "1.135.0"


def session():
    return dict(schema=1, api_version=API, **PINS, source_reference=1, lines=[67, 71, 93, 92],
                callers=[48] * 4, reasons=["entry", "step", "breakpoint", "step"],
                variables=["ide", "custom", "ide", "ide"], breakpoint="ide", document="RN-002",
                installed=True, command="rentgenExpense.debugDemo", second_start_refused=True, model_before_entry=True,
                language="rentgen-expense-bsl", breakpoint_command="editor.debug.action.toggleBreakpoint",
                disconnect=True, adapter_exit_observed=True, stdout_close_observed=True,
                expected_revision=0, revision=0, sku="CABLE", requested=110000, available=107500,
                movements=0, stale_frame=True, stale_variables=True, terminated=True)


def observed(*, paired=False):
    result = session()
    result.update(schema=2, restart=dict(fresh_session=True, fresh_source_uri=True, points_cleared=True,
                                        reused_numbers=True, old_requests_rejected=["source", "scopes", "variables"],
                                        current_requests_verified=True, observation=session()))
    if not paired:
        result.update(lines=[67, 71, 92, 93, 92], callers=[48] * 5,
                      reasons=["entry", "step", "breakpoint", "breakpoint", "step"],
                      conditional=dict(line=92, sku="CABLE", requested=110000, available=107500, removed=True))
        result["variables"].insert(2, "ide")
    return result


def paired_observation():
    pins = dict(PINS, second_cli_sha256="d" * 64, build_inputs_id="e" * 64, second_build_inputs_id="f" * 64)
    doc = observed(paired=True)
    doc["schema"] = 4
    second = doc["restart"]["observation"]
    for i, session_doc in enumerate((doc, second), 1):
        key = "" if i == 1 else "second_"
        session_doc.update(cli_sha256=pins[key + "cli_sha256"], command="rentgenExpense.debugSave" + str(i),
                           build_inputs_id=pins[key + "build_inputs_id"], loaded_before_model=True,
                           foreign_refused=["source", "setBreakpoints"], lines=[68, 72, 94, 93],
                           callers=[49] * 4, requested=110002, available=107498)
    return pins, doc


def test_paired_editor_requires_both_launch_identities_and_each_refusal():
    pins, doc = paired_observation()
    second = doc["restart"]["observation"]
    assert window.verify_observation(doc, API, pins, paired=True) == doc
    with pytest.raises(window.Rejected, match="^OBSERVATION$"):
        window.verify_observation(doc, API, pins, keyboard=True, paired=True)
    with pytest.raises(window.Rejected, match="^OBSERVATION$"):
        window.verify_observation(doc, API, PINS)
    for key in ("cli_sha256", "build_inputs_id"):
        with pytest.raises(window.Rejected, match="^PINS$"):
            window.verify_observation(doc, API, {**pins, key: pins["second_" + key]}, paired=True)
    for entry in (doc, second):
        for field, bad in (("requested", 110000), ("available", 107500), ("callers", [48] * 4),
                           ("lines", [67, 71, 93, 92]), ("loaded_before_model", 1), ("build_inputs_id", "a" * 64),
                           ("foreign_refused", ["source"]), ("command", "rentgenExpense.debugDemo")):
            saved = entry[field]
            entry[field] = bad
            with pytest.raises(window.Rejected, match="^OBSERVATION$"):
                window.verify_observation(doc, API, pins, paired=True)
            entry[field] = saved
    for key in ("command", "cli_sha256", "build_inputs_id"):
        saved = second[key]
        second[key] = doc[key]
        with pytest.raises(window.Rejected, match="^OBSERVATION$"):
            window.verify_observation(doc, API, pins, paired=True)
        second[key] = saved


def test_original_snapshot_requires_a_distinct_launch_and_checks_the_previous_source():
    pins, doc = paired_observation()
    pins.update(snapshot_source_sha256="1" * 64, snapshot_cli_sha256="2" * 64,
                snapshot_build_inputs_id="3" * 64)
    original = dict(session(), command="rentgenExpense.debugSnapshot", loaded_before_model=True,
                    foreign_refused=["source", "setBreakpoints", "checksum.source", "checksum.setBreakpoints",
                                     "previous.source", "previous.setBreakpoints"])
    for key in ("source_sha256", "cli_sha256", "build_inputs_id"):
        original[key] = pins["snapshot_" + key]
    doc.update(schema=5, snapshot=dict(doc["restart"], observation=original))
    assert window.verify_observation(doc, API, pins, paired=True) == doc
    for field in ("source_sha256", "cli_sha256", "build_inputs_id"):
        key = "snapshot_" + field
        with pytest.raises(window.Rejected, match="^PINS$"):
            window.verify_observation(doc, API, {k: v for k, v in pins.items() if k != key}, paired=True)
        for prefix in (("",) if field == "source_sha256" else ("", "second_")):
            with pytest.raises(window.Rejected, match="^PINS$"):
                window.verify_observation(doc, API, {**pins, key: pins[prefix + field]}, paired=True)
    saved = doc["restart"]["observation"]
    for field in ("source_sha256", "cli_sha256", "build_inputs_id", "command", "foreign_refused",
                  "lines", "callers", "requested", "available"):
        wrong = dict(doc["snapshot"], observation={**original, field: saved[field]})
        with pytest.raises(window.Rejected, match="^OBSERVATION$"):
            window.verify_observation(dict(doc, snapshot=wrong), API, pins, paired=True)
    for wrong in (None, doc["restart"], dict(doc["snapshot"], fresh_source_uri=False),
                  dict(doc["snapshot"], points_cleared=False), dict(doc["snapshot"], old_requests_rejected=[])):
        with pytest.raises(window.Rejected, match="^OBSERVATION$"):
            window.verify_observation(dict(doc, snapshot=wrong), API, pins, paired=True)
    with pytest.raises(window.Rejected, match="^OBSERVATION$"):
        window.verify_observation(dict(doc, schema=4), API, pins, paired=True)


@pytest.mark.parametrize("restart", [False, True])
def test_observation_schema_precedes_stop_method_checks(restart):
    receipt = observed()
    entry = receipt["restart"]["observation"] if restart else receipt
    correct = entry["schema"]
    entry["variables"] = ["ide"] * (5 if restart else 4)
    for wrong in (None, True, float(correct), 4, "1"):
        entry["schema"] = wrong
        with pytest.raises(window.Rejected, match="^OBSERVATION$"):
            window.verify_observation(receipt, API, PINS)
    entry["schema"] = correct
    with pytest.raises(window.Rejected, match="^METHOD$"):
        window.verify_observation(receipt, API, PINS)


def test_keyboard_evidence_is_required_only_on_the_second_linux_launch():
    receipt = observed()
    with pytest.raises(window.Rejected, match="^OBSERVATION$"):
        window.verify_observation(receipt, API, PINS, keyboard=True)
    receipt["schema"] = 3
    keys = [
        dict(key="F10", line=67, request="next"),
        dict(key="F9", line=93, request="setBreakpoints"),
        dict(key="F5", line=71, request="continue"),
    ]
    receipt["restart"]["shortcuts"] = keys
    assert window.verify_observation(receipt, API, PINS, keyboard=True) == receipt
    with pytest.raises(window.Rejected, match="^OBSERVATION$"):
        window.verify_observation(receipt, API, PINS)
    for bad in (None, keys[:2], keys[::-1], keys + keys, [*keys[:2], {**keys[2], "line": 93}],
                [dict(keys[0], request="stepIn"), *keys[1:]], [dict(keys[0], pid=15), *keys[1:]]):
        receipt["restart"]["shortcuts"] = bad
        with pytest.raises(window.Rejected, match="^OBSERVATION$"):
            window.verify_observation(receipt, API, PINS, keyboard=True)


@pytest.mark.skipif(sys.platform != "linux", reason="Xvfb screen in the hosted Linux job")
def test_keyboard_driver_refuses_foreign_or_shared_displays(tmp_path, monkeypatch):
    screen = tmp_path / "expense-screen"
    screen.mkdir(mode=0o700)
    authority = screen / "Xauthority"
    authority.write_bytes(b"fixture")
    authority.chmod(0o600)
    env = dict(RENTGEN_EXPENSE_SCREEN="github-hosted", DISPLAY=":99", XAUTHORITY=str(authority))
    for name, value in env.items():
        monkeypatch.setenv(name, value)
    window.private_display(tmp_path)
    for name, value in (("RENTGEN_EXPENSE_SCREEN", "self-hosted"), ("DISPLAY", ":0"),
                        ("DISPLAY", "remote:99"), ("XAUTHORITY", str(tmp_path / "other"))):
        monkeypatch.setenv(name, value)
        with pytest.raises(window.Rejected, match="^DISPLAY$"):
            window.private_display(tmp_path)
        monkeypatch.setenv(name, env[name])
    for item, mode in ((screen, 0o700), (authority, 0o600)):
        item.chmod(mode | 0o004)
        with pytest.raises(window.Rejected, match="^DISPLAY$"):
            window.private_display(tmp_path)
        item.chmod(mode)
    target = screen / "other"
    authority.rename(target)
    authority.symlink_to(target)
    with pytest.raises(window.Rejected, match="^DISPLAY$"):
        window.private_display(tmp_path)


@pytest.mark.parametrize("field", [
    "fresh_session", "fresh_source_uri", "points_cleared", "reused_numbers",
    "old_requests_rejected", "current_requests_verified", "observation",
])
def test_second_session_cannot_be_substituted_or_omitted(field):
    for value in (None, 1, False, ["source", "scopes"]):
        receipt = observed()
        receipt["restart"][field] = value
        with pytest.raises(window.Rejected):
            window.verify_observation(receipt, API, PINS)


@pytest.mark.parametrize("change", [
    dict(source_sha256="d" * 64), dict(lines=[67]), dict(stale_variables=False),
    dict(variables=["custom"] * 3), dict(installed=1), dict(terminated=False),
    dict(breakpoint="custom"), dict(path="private"), dict(schema=2),
])
def test_second_run_requires_all_original_evidence(change):
    receipt = observed()
    receipt["restart"]["observation"].update(change)
    with pytest.raises(window.Rejected):
        window.verify_observation(receipt, API, PINS)


def test_renderer_hints_are_bounded_separate_and_cannot_accept_a_tab(tmp_path, capsys):
    session = tmp_path / "logs" / "20261201T100000" / "window1"
    session.mkdir(parents=True)
    log = session / "renderer.log"
    log.write_bytes(b"[info] RangeError: ignored\n[error] TypeError: private /Module.bsl\n::error::secret\n")
    stage = "TAB_EXACT_G1T1_NO_PANE_67"
    with pytest.raises(window.Rejected, match="^" + stage + "$"):
        window.verify_closed_window({"error": stage}, API, PINS, tmp_path)
    assert capsys.readouterr().out == "EXPENSE_RENDERER_HINTS=TYPE,MODULE\n"
    with pytest.raises(window.Rejected, match="^OBSERVER$"):
        window.verify_closed_window({"error": stage + "\nprivate"}, API, PINS, tmp_path)
    assert window.verify_closed_window(observed(), API, PINS, tmp_path) == observed()
    assert capsys.readouterr().out == ""
    log.write_bytes(b"[error] other failure")
    assert window.renderer_hints(tmp_path) == "UNCLASSIFIED"
    log.write_bytes(b"[info] Module.bsl")
    assert window.renderer_hints(tmp_path) == "NO_ERRORS"
    log.write_bytes(b"x" * (2**20 + 1))
    assert window.renderer_hints(tmp_path) == "UNAVAILABLE"
    (tmp_path / "logs" / "20261202T100000").mkdir()
    assert window.renderer_hints(tmp_path) == "UNAVAILABLE"


@pytest.mark.skipif(sys.platform != "linux", reason="Symlink and hardlink controls on Linux")
def test_renderer_hints_reject_log_aliases(tmp_path):
    logs = tmp_path / "logs"
    window_dir = logs / "20261201T100000" / "window1"
    window_dir.mkdir(parents=True)
    actual = tmp_path / "other"
    actual.write_bytes(b"[error] Unable to open file as text")
    log = window_dir / "renderer.log"
    log.symlink_to(actual)
    assert window.renderer_hints(tmp_path) == "UNAVAILABLE"
    log.unlink()
    log.hardlink_to(actual)
    assert window.renderer_hints(tmp_path) == "UNAVAILABLE"
    (logs / "20261202T100000").mkdir()
    (logs / "20261202T100000" / "window1").symlink_to(tmp_path, target_is_directory=True)
    assert window.renderer_hints(tmp_path) == "UNAVAILABLE"


def test_preserve_dap_request_provenance():
    receipt = observed()
    assert window.verify_observation(receipt, API, PINS) == receipt
    receipt.update(variables=["ide"] * 5, breakpoint="ide")
    assert window.verify_observation(receipt, API, PINS) == receipt


@pytest.mark.parametrize("change", [
    dict(lines=[67, 71, 92, 93]), dict(callers=[48] * 3), dict(stale_frame=1),
    dict(lines=[67, 71, 93, 92]), dict(variables=["ide"] * 4), dict(conditional=None),
    dict(conditional=dict(line=92, sku="SWITCH", requested=2000, available=24000, removed=True)),
    dict(conditional=dict(line=92, sku="CABLE", requested=110000, available=107500, removed=1)),
    dict(stale_variables=False), dict(source_reference=True), dict(revision=False),
    dict(requested=107500), dict(available=107500.0), dict(document="RN-001"),
    dict(source_sha256=PINS["cli_sha256"]), dict(movements=1), dict(terminated=False),
    dict(installed=False), dict(command="fake"), dict(second_start_refused=False),
    dict(model_before_entry=False), dict(model_before_entry=1),
    dict(disconnect=False), dict(adapter_exit_observed=0), dict(adapter_exit_observed=False),
    dict(adapter_exit_observed=1), dict(stdout_close_observed=1), dict(breakpoint="custom"),
    dict(breakpoint="skipped"), dict(variables=["ide"] * 3), dict(variables=["unknown"] * 4),
    dict(path="local"), dict(api_version="1.134.0"), dict(cli_sha256="d" * 64),
    dict(reasons=["step"] * 4), dict(scenario_sha256="d" * 64), dict(entryStage="REVEALED"),
])
def test_reject_false_or_unbound_dap_receipt(change):
    with pytest.raises(window.Rejected):
        window.verify_observation({**observed(), **change}, API, PINS)


@pytest.mark.parametrize("label, code", [
    ("TIMEOUT_CONDITION_ADD", "TIMEOUT_CONDITION_ADD"), ("CONDITION_CLEAR", "CONDITION_CLEAR"),
    ("RESTART_SESSION", "RESTART_SESSION"), ("TIMEOUT_CLEAR_POINT", "TIMEOUT_CLEAR_POINT"),
    ("RESTART_SOURCE", "RESTART_SOURCE"), ("RESTART_SCOPES", "RESTART_SCOPES"),
    ("RESTART_VARIABLES", "RESTART_VARIABLES"), ("RESTART_SESSION_private", "OBSERVER"),
    ("ADAPTER_NO_EXIT", "ADAPTER_NO_EXIT"), ("ADAPTER_CLOSE_ENTRY", "ADAPTER_CLOSE_ENTRY"),
    ("ADAPTER_EXIT2_MODEL_CHECK", "ADAPTER_EXIT2_MODEL_CHECK"), ("ADAPTER_EXIT_0", "OBSERVER"),
    ("ADAPTER_SIGNAL_END", "ADAPTER_SIGNAL_END"), ("ADAPTER_ERROR_/tmp", "OBSERVER"),
    ("TIMEOUT_FOCUS_71", "TIMEOUT_FOCUS_71"), ("STACK_93", "STACK_93"),
    ("BREAKPOINT_RETURN", "BREAKPOINT_RETURN"), ("TIMEOUT_BREAKPOINT_RETURN", "TIMEOUT_BREAKPOINT_RETURN"),
    ("ENTRY_STACK_REQUEST_67", "ENTRY_STACK_REQUEST_67"), ("ENTRY_STACK_REPLY_67", "ENTRY_STACK_REPLY_67"),
    ("ENTRY_COLUMN_67", "ENTRY_COLUMN_67"), ("OPEN_67", "OPEN_67"),
    ("URI_QUERY_67", "URI_QUERY_67"), ("TIMEOUT_URI_QUERY_92", "TIMEOUT_URI_QUERY_92"),
    ("SOURCE_REQUEST_67", "SOURCE_REQUEST_67"), ("SOURCE_REPLY_67", "SOURCE_REPLY_67"),
    ("TIMEOUT_SOURCE_REPLY_67", "TIMEOUT_SOURCE_REPLY_67"), ("DAP_SOURCE", "DAP_SOURCE"),
    ("SOURCE_REQUEST_93", "OBSERVER"), ("SOURCE_67", "OBSERVER"),
    ("ENTRY_STACK_REPLY_71", "OBSERVER"), ("OPEN_93", "OBSERVER"),
    ("LANGUAGE_67", "LANGUAGE_67"), ("CONTENT_67", "CONTENT_67"), ("DIRTY_67", "DIRTY_67"),
    ("NO_EDITOR_67", "NO_EDITOR_67"), ("OTHER_EDITOR_71", "OTHER_EDITOR_71"),
    ("NO_EDITOR_VISIBLE_67", "NO_EDITOR_VISIBLE_67"), ("NO_EDITOR_TAB_67", "NO_EDITOR_TAB_67"),
    ("NO_EDITOR_VISIBLE_TAB_67", "NO_EDITOR_VISIBLE_TAB_67"),
    ("NO_EDITOR_VISIBLE_71", "OBSERVER"), ("NO_EDITOR_TAB_92", "OBSERVER"),
    ("NO_EDITOR_ENTRY_REVEALED_93", "OBSERVER"), ("NO_EDITOR_ENTRY_OTHER_PATH_67", "OBSERVER"),
    ("NO_EDITOR_ENTRY_SHOW\n::error::unexpected_67", "OBSERVER"), ("NO_EDITOR_ENTRY_/tmp_67", "OBSERVER"),
    ("TAB_EXACT_G1T1_WAIT_TAB_71", "OBSERVER"), ("TAB_EXACT_G2T1_SHOW_67", "OBSERVER"),
    ("TAB_SLASH_G1T2_SHOW_67", "OBSERVER"), ("TAB_OTHER_G0T1_SHOW_67", "OBSERVER"),
    ("TAB_EXACT_G1T0_NOT_AUTHORIZED_67", "OBSERVER"), ("TAB_SLASH_G0T0_SHOW\n::error::x_67", "OBSERVER"),
    ("TAB_SLASH_G1T0_LOST_EDITOR_VISIBLE_71", "OBSERVER"), ("NO_EDITOR_ENTRY_NO_PANE_BLUR_VISIBLE_67", "OBSERVER"),
    ("TAB_EXACT_G1T1_SHOW_THROW_AWAY_67", "OBSERVER"), ("NO_EDITOR_ENTRY_NO_PANE_67_BLUR", "OBSERVER"),
    ("HIDDEN_67", "HIDDEN_67"), ("ORIGIN_67", "ORIGIN_67"), ("CARET_93", "CARET_93"),
    ("TIMEOUT_VIEWPORT_92", "TIMEOUT_VIEWPORT_92"), ("CLOSED_71", "CLOSED_71"),
    ("CLOSED_67", "OBSERVER"), ("NO_EDITOR_42", "OBSERVER"), ("CONTENT_/tmp", "OBSERVER"),
    ("URI_QUERY_67?session=other&ref=1", "OBSERVER"),
    ("STACK_93\n::error::unexpected", "OBSERVER"), ({"details": 1}, "OBSERVER"),
])
def test_only_bounded_diagnostics(label, code):
    with pytest.raises(window.Rejected, match="^" + code + "$"):
        window.verify_observation({"error": label}, API, PINS)


@pytest.mark.parametrize("entry", [
    "IDLE", "PENDING", "STACK", "URI", "OPEN", "MODEL", "FOCUS", "OTHER", "WAIT_TAB", "TAB_CHANGED", "SHOW",
    "SHOW_REJECTED", "SHOW_RETURNED", "ACTIVATION_TIMEOUT",
    "SHOW_THROW", "NO_PANE", "NO_PANE_AWAY", "NO_PANE_VISIBLE", "NO_PANE_BLUR",
    "LOST_EDITOR", "LOST_EDITOR_AWAY", "LOST_EDITOR_VISIBLE", "LOST_EDITOR_BLUR", "NATIVE", "REVEALED", "GONE", "FAILED",
])
def test_entry_diagnostic_always_rejects_the_observation(entry):
    labels = [f"NO_EDITOR_ENTRY_{entry}_67"]
    labels.extend(f"TAB_{path}_{active}_{entry}_67" for path in ("EXACT", "SLASH")
                  for active in ("G0T0", "G0T1", "G1T0", "G1T1"))
    for label in labels:
        assert len(label) <= len("NO_EDITOR_ENTRY_LOST_EDITOR_VISIBLE_67")
        with pytest.raises(window.Rejected, match=f"^{label}$"):
            window.verify_observation({"error": label}, API, PINS)


@pytest.mark.parametrize("error,label", [
    (subprocess.TimeoutExpired("private", 120), "INSTALL_TIMEOUT"),
    (subprocess.CalledProcessError(124, "private"), "INSTALL_TIMEOUT"),
    (subprocess.CalledProcessError(125, "private"), "INSTALL"),
    (subprocess.CalledProcessError(1, "private"), "INSTALL"),
])
def test_installer_expiry_is_distinct_from_a_failed_install(error, label):
    def fail(root, package, *, settings):
        raise error

    with pytest.raises(window.Rejected, match="^" + label + "$"):
        window.install_editor(SimpleNamespace(_install=fail), None, None)


@pytest.mark.parametrize("status,label", [(124, "TREE_TIMEOUT"), (125, "TREE"), (-9, "TREE"), (1, "TREE")])
def test_tree_failure_takes_precedence_even_with_a_result(tmp_path, status, label, capsys):
    original = tmp_path.lstat()
    for present in (False, True):
        if present:
            (tmp_path / "observation.json").write_bytes(b"{}")
        with pytest.raises(window.Rejected, match="^" + label + "$"):
            window.observation_path(tmp_path, original, status)
        captured = capsys.readouterr()
        assert captured.err == f"EXPENSE_WINDOW_TREE_EXIT={status}\n" and not captured.out


@pytest.mark.skipif(sys.platform != "linux", reason="Linux directory identity and private mode")
def test_clean_exit_still_requires_one_observation_in_the_original_profile(tmp_path):
    profile = tmp_path / "profile"
    profile.mkdir(mode=0o700)
    original = profile.lstat()
    with pytest.raises(window.Rejected, match="^NO_OBSERVATION$"):
        window.observation_path(profile, original, 0)
    result = profile / "observation.json"
    result.write_bytes(b"{}")
    assert window.observation_path(profile, original, 0) == result
    profile.rename(tmp_path / "previous")
    profile.mkdir(mode=0o700)
    result.write_bytes(b"{}")
    with pytest.raises(window.Rejected, match="^PROFILE$"):
        window.observation_path(profile, original, 0)


def test_local_vsix_install_uses_id_and_version_but_keeps_the_target_pin():
    assert window.DIRECTORY == "rentgen.expense-debug-0.0.1"
    assert window.TARGET == "linux-x64"


def test_only_known_verifier_lines_reach_diagnostics():
    try:
        window.require(False, "sensitive path")
    except window.Rejected as error:
        assert re.fullmatch(r"expense_window line [1-9][0-9]*", window.failure_site(error))
    assert window.failure_site(OSError("sensitive path")) == "observer"


def test_real_editor_uses_same_run_adapter_without_workspace_program():
    assert "contributes" not in window.manifest()
    product = window.ROOT / "integrations/expense-debug/package.json"
    import json
    contribution, = json.loads(product.read_bytes())["contributes"]["debuggers"]
    assert set(contribution) == {"type", "label"} and contribution["type"] == "rentgen-expense"
    probe = (window.HERE / "expense-window.cjs").read_text("utf-8")
    assert all(name not in probe for name in ("DebugAdapterExecutable", "startDebugging(",
                                               "registerDebugConfigurationProvider", "openTextDocument(",
                                               "showTextDocument(",
                                               "request(state, 'stackTrace'", "registerTextDocumentContentProvider"))
    # A saved-build refusal and reread must never prime the workbench's source
    # provider. First require the visible model and both frames in the live IDE.
    # Limit the positive source read by function boundaries. Parameters may
    # change, but the launch must pass the preceding session to both guards.
    before, after = probe.split("async function rejectOtherBuild(")
    checks, rest = after.split("async function previousSession(")
    assert "request(state, 'source'" not in before + rest
    assert checks.count("request(state, 'source'") == 1
    assert checks.index("state.modelReady") < checks.index("visible(state,") < checks.index(
        "await request(state, cmd, args)") < checks.index("await request(state, 'source'")
    assert "const old = previous.stops[0].frames[0].source;" in checks
    assert rest.index("command(launchCommand)") < rest.index("await inspect(state, 0") < rest.index(
        "if (state.save) state.crossed = await rejectOtherBuild(state, previous)") < rest.index(
        "if (previous) state.rejected = await previousSession(state, previous)")
    assert "const launchCommand = state.save?.command ?? 'rentgenExpense.debugDemo';" in rest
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
    assert 'xvfb-run -a -f "$screen/Xauthority"' in commands and "expense_window.py" in commands
    assert "-nolisten tcp" in commands and "--no-sandbox" not in commands and "xdotool" in commands
    keyboard, = [step for step in job["steps"] if "expense_window.py" in step.get("run", "")]
    assert keyboard["env"]["RENTGEN_EXPENSE_SCREEN"] == "${{ runner.environment }}"
    script = (root / "scripts/verification/expense_users.py").read_text("utf-8")
    pinned, = re.findall(r'^IMAGE = "(ubuntu@sha256:[0-9a-f]{64})"$', script, re.M)
    assert "docker pull " + pinned in commands
    users, = [step for step in job["steps"] if "expense_users.py" in step.get("run", "")]
    assert users["env"]["RENTGEN_PEER_CUT_SHA256"] == "${{ needs.replay.outputs.peer_cut_sha256 }}"
    assert jobs["replay"]["outputs"]["peer_cut_sha256"] == "${{ steps.cli.outputs.peer_cut_sha256 }}"
    assert users["run"].index("sha256sum -c -") < users["run"].index("chmod 755") < users["run"].index("expense_users.py")
    assert '"$RENTGEN_PEER_CUT_SHA256" "$peer"' in users["run"]


def test_upgrade_rebuilds_the_pinned_reader_and_publishes_only_synthetic_outputs():
    import json

    root = window.ROOT
    workflow = yaml.safe_load((root / ".github/workflows/expense.yml").read_text("utf-8"))
    job = workflow["jobs"]["independent"]
    assert job["strategy"]["matrix"]["check"].count("upgrade") == 1
    previous = job["env"]["EXPENSE_PREVIOUS_SHA"]
    assert re.fullmatch("[0-9a-f]{40}", previous)
    prior = json.loads((root / f"docs/product/evidence/expense-{previous[:7]}.json").read_bytes())
    assert prior["source"] == previous and re.fullmatch("[0-9a-f]{64}", prior["local"]["cli"])
    script = (root / "scripts/verification/expense_upgrade.py").read_text("utf-8")
    assert re.findall(r'^PREVIOUS = "([0-9a-f]{40})"$', script, re.M) == [previous]
    steps = [s for s in job["steps"] if s.get("if") == "matrix.check == 'upgrade'"]
    checkout, build, publish = steps
    assert checkout["uses"].startswith("actions/checkout@")
    assert checkout["with"] == {"ref": "${{ env.EXPENSE_PREVIOUS_SHA }}",
                                 "path": "expense-previous", "persist-credentials": False}
    assert build["env"]["EXPENSE_CURRENT_CLI_SHA256"] == "${{ needs.replay.outputs.cli_sha256 }}"
    assert build["env"]["MANIFEST"] == "rust/posting-core/Cargo.toml"
    commands = build["run"]
    order = ["git -C expense-previous rev-parse HEAD", "cd expense-previous", "fetch --locked",
             "build --locked --offline", "git diff --exit-code HEAD", 'sha256sum "$EXPENSE_PREVIOUS_CLI"',
             "python -I -B scripts/verification/expense_upgrade.py", "node tests/gui/browser/expense-upgrade.mjs"]
    offsets = [commands.index(step) for step in order]
    assert offsets == sorted(offsets)
    assert publish["uses"].startswith("actions/upload-artifact@")
    assert publish["with"]["name"] == "expense-upgrade-linux" and publish["with"]["if-no-files-found"] == "error"
    assert publish["with"]["path"].splitlines() == [
        "output/expense/" + name for name in ("warehouse-upgrade.json", "upgrade-scenario.json",
                                             "upgrade-comparison.json", "upgrade-browser.json", "upgrade.png")
    ]
