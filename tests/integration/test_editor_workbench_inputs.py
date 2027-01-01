"""Portable verifier guards; never substitutes for real editor acceptance."""
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import sys
import urllib.request
from zipfile import ZipFile

import pytest

HERE = Path(__file__).resolve().parents[2] / "scripts/verification/editor_workbench"


def test_attachment_probe_keeps_the_durable_editor_fixture_byte_identical(tmp_path):
    spec = importlib.util.spec_from_file_location("attachment_fixture", HERE / "fixture.py")
    fixture = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(fixture)
    for name in ("normal", "attachment"):
        fixture.write_sources(tmp_path / name, attachment=name == "attachment")
    def files(root):
        return {p.relative_to(root).as_posix(): p.read_bytes() for p in root.rglob("*") if p.is_file()}
    before, after = files(tmp_path / "normal"), files(tmp_path / "attachment")
    raw = after.pop("base/" + fixture.ATTACHMENT)
    assert hashlib.sha256(raw).hexdigest() == fixture.ATTACHMENT_SHA256
    assert raw.decode().splitlines()[8][13:].startswith("РассчитатьСрок(")
    assert raw.decode().splitlines()[1][4:].startswith("ПодключитьВнешнююКомпоненту(")
    assert b"DeliveryProbe" in after.pop("base/CommonModules/DeliveryProbe.xml")
    assert len(before) == 14 and before == after


@pytest.mark.skipif(not os.getenv("RENTGEN_TEST_EDITOR_GIT"), reason="Requires compiled editor_git")
def test_rust_editor_git_fixture_exact_bytes_all_three_captures(tmp_path):
    spec = importlib.util.spec_from_file_location("synthetic_fixture", HERE / "fixture.py")
    fixture = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(fixture)
    executable = Path(os.environ["RENTGEN_TEST_EDITOR_GIT"]).resolve(strict=True)
    source = tmp_path / "Снимки для проверки"
    source.mkdir()
    fixture.write_sources(source)
    module = source / "base" / fixture.MODULE
    module.write_bytes(b"unknown")
    with pytest.raises(subprocess.CalledProcessError):
        fixture.prepare_git(source, executable)
    assert not (source / ".git").exists()
    with pytest.raises(subprocess.CalledProcessError):
        fixture.fixture_version(executable, source, "--ancestor")
    assert not (tmp_path / "editor-pinned-input").exists()
    module.write_bytes(fixture.ORIGINAL.encode())
    files = {p.relative_to(source).as_posix(): p.read_bytes() for p in source.rglob("*") if p.is_file()}
    assert len(files) == 14
    addon = "addon/Documents/Order/Forms/Item/Ext/Form"
    assert files[addon + ".xml"].splitlines()[1].startswith(b'<Event name="OnClose">Withdrawn</Event>')
    assert files[addon + "/Module.bsl"].splitlines()[4] == b"// Procedure Withdrawn()"
    fixture.fixture_version(executable, source, "--ancestor")
    initial = {p.relative_to(source).as_posix(): p.read_bytes() for p in source.rglob("*") if p.is_file()}
    assert len(initial) == 14
    before = "base/" + fixture.MODULE.replace("/Item/", "/Entry/")
    assert initial[before] == fixture.ORIGINAL.replace("Value = 1;", "Value = 0;").encode()
    assert "base/" + fixture.MODULE not in initial
    assert "base/" + fixture.UPDATE_PATH not in initial
    assert initial["addon/" + fixture.UPDATE_PATH] == files["base/" + fixture.UPDATE_PATH]
    assert initial["addon/CommonModules/WorkbenchProbe.xml"] == files["base/CommonModules/WorkbenchProbe.xml"]
    assert b"<Form>Entry</Form>" in initial["base/Documents/Order.xml"]
    assert b"<Name>Entry</Name>" in initial["base/Documents/Order/Forms/Entry.xml"]
    assert sorted(k for k in set(initial) & set(files) if initial[k] != files[k]) == [
        "addon/Documents/Order.xml", "base/Documents/Order.xml", "edt/Catalogs/EdtProducts/EdtProducts.mdo"]
    with pytest.raises(subprocess.CalledProcessError):
        fixture.fixture_version(executable, source, "--ancestor")
    historical = source / before
    historical.write_bytes(b"incomplete")
    with pytest.raises(subprocess.CalledProcessError):
        fixture.fixture_version(executable, source, "--restore")
    assert historical.read_bytes() == b"incomplete" and not (tmp_path / "editor-earlier-input").exists()
    historical.write_bytes(initial[before])
    fixture.fixture_version(executable, source, "--restore")
    assert all((source / p).read_bytes() == raw for p, raw in files.items())
    assert all((tmp_path / "editor-earlier-input" / p).read_bytes() == raw for p, raw in initial.items())
    profile, ids = fixture.prepare_git(source, executable)
    assert profile["sha256"] == hashlib.sha256(Path(profile["executable"]).read_bytes()).hexdigest()
    assert profile["repository"] == str(source)

    def git(*args):
        env = {k: v for k, v in os.environ.items() if not k.upper().startswith("GIT_")}
        return subprocess.check_output([profile["executable"], "-C", source, *args], timeout=15, env=env)

    revisions = [ids[name] for name in ("base_commit", "intermediate_commit", "tip_commit")]
    assert git("rev-list", "--reverse", "HEAD").decode().splitlines() == [ids["ancestor_commit"], *revisions]
    assert all((source / p).read_bytes() == raw for p, raw in files.items())

    def verify(rev, contents):
        expected = {p: hashlib.sha1(f"blob {len(raw)}\0".encode() + raw, usedforsecurity=False).hexdigest()
                    for p, raw in contents.items()}
        objects = git("ls-tree", "-rz", "--full-tree", rev).rstrip(b"\0").split(b"\0")
        assert len(objects) == len(expected)
        assert {line.split(b"\t")[1].decode(): line.split(b"\t")[0].split()[2].decode()
                for line in objects} == expected

    verify(ids["ancestor_commit"], initial)
    assert git("merge-base", "--all", ids["renamed_commit"], revisions[2]).decode().splitlines() == [ids["ancestor_commit"]]
    path = "base/" + fixture.UPDATE_PATH
    for name, local in [
        ("preview_commit", fixture.UPDATE_BASE.replace("Value = 10;", "Value = 11;")),
        ("resolution_commit", fixture.UPDATE_BASE.replace("Value = 10;", "Value = 12;").replace("Return 20;", "Return 90;")),
    ]:
        current = ids[name]
        assert git("merge-base", "--all", current, revisions[2]).decode().splitlines() == [revisions[0]]
        assert git("rev-parse", current+"^").decode().strip() == revisions[0]
        verify(current, files | {path: local.encode()})
    for i, rev in enumerate(revisions):
        if i == 1:
            files["base/" + fixture.MODULE] = fixture.LATER.encode()
            local = ids["current_commit"]
            assert local != rev
            assert git("merge-base", "--all", local, revisions[2]).decode().splitlines() == [revisions[0]]
            assert git("rev-parse", local+"^{tree}") == git("rev-parse", rev+"^{tree}")
            verify(local, files)
            verify(ids["renamed_commit"], files)
        if i == 2:
            files[path] = fixture.UPDATE_BASE.replace("Return 20;", "Return 21;").encode()
        verify(rev, files)
    with pytest.raises(subprocess.CalledProcessError):
        fixture.prepare_git(source, executable)
    assert git("rev-parse", "HEAD").decode().strip() == ids["tip_commit"]


def test_windows_benchmark_waits_for_accounting_and_never_prints_child_messages(monkeypatch):
    monkeypatch.syspath_prepend(str(HERE))
    from semantic_probe import wait_drained, failure_label
    from types import SimpleNamespace

    assert failure_label(b'{"error":{"code":"SOURCE_REF_MISMATCH","message":"secret"}}',
                         b"private") == "SOURCE_REF_MISMATCH"
    assert failure_label(b'{"error":{"code":"PRIVATE_PATH"}}', b"private") == "cli_refused"
    assert failure_label(b"secret", b"rentgen-semantic: InvalidSource\r\n") == "baseline_InvalidSource"
    assert failure_label(b"secret", b"rentgen-semantic: PRIVATE\r\n") == "child_failed"
    ticks = iter([0, 1, 2, 6])
    delays = []
    assert not wait_drained(SimpleNamespace(active=lambda: 1), clock=lambda: next(ticks), delay=delays.append)
    assert len(delays) == 2
    active = iter([1, 0])
    assert wait_drained(SimpleNamespace(active=lambda: next(active)), delay=delays.append)
    assert len(delays) == 3


def test_installed_counter_observes_duplicates_and_restores_profiler_after_failure(monkeypatch):
    monkeypatch.syspath_prepend(str(HERE))
    from semantic_probe import count_session_calls

    class Session:
        def __enter__(self):
            return self
        def read_source(self):
            pass
        def __exit__(self, *args):
            pass

    def cli(args):
        for _ in range(2):
            with Session() as session:
                session.read_source()
        if args:
            raise RuntimeError("interrupted")
        print('{"result":{"ok":true}}')
        return 0

    prior = sys.getprofile()
    result = count_session_calls(cli, [], Session)
    assert result == {"counts": {"__enter__": 2, "__exit__": 2, "read_source": 2}, "result": {"ok": True}}
    assert sys.getprofile() is prior
    with pytest.raises(RuntimeError, match="interrupted"):
        count_session_calls(cli, ["interrupt"], Session)
    assert sys.getprofile() is prior


def test_editor_member_control_only_uses_the_isolated_attempt_and_normal_audited_transactions(tmp_path):
    from uuid import uuid4
    from rentgen_core.authorization import OWNER_PERMISSIONS
    from rentgen_core.context import Principal
    from rentgen_core.errors import CoreError
    from rentgen_core.state import ProjectState
    spec=importlib.util.spec_from_file_location("editor_control",HERE/"fixture.py")
    fixture=importlib.util.module_from_spec(spec)
    spec.loader.exec_module(fixture)
    base=tmp_path.resolve()/"rg-editor-0123456789ab"
    folder=base/"profile"/"state"
    folder.mkdir(parents=True)
    exe=base/"python"/"python.exe"
    exe.parent.mkdir()
    exe.touch()
    project=str(uuid4())
    reader=Principal("fixture-reader","local_os")
    admin=Principal("fixture-admin:"+project,"local_os")
    target=folder/"state.sqlite3"
    state=ProjectState.create(target,project,reader)
    def change(mode,revision):
        return fixture.control_member(exe,project,reader,mode,revision,str(uuid4()))
    with pytest.raises(CoreError, match="permissions"):
        change("revoke",0)
    with state.transaction(reader,write=True) as tx:
        initial=tx.membership_revision()
        tx.set_membership(admin,["project:read","project:admin"],operation_id=str(uuid4()),
                          expected_revision=initial)
    with pytest.raises(CoreError,match="changed"):
        change("revoke",initial)
    with pytest.raises(RuntimeError):
        change("unknown",initial+1)
    for other in [tmp_path/"python"/"python.exe",base/"other"/"python.exe",base/"python"/"other.exe"]:
        other.parent.mkdir(parents=True,exist_ok=True)
        other.touch()
        with pytest.raises(RuntimeError):
            fixture.control_member(other,project,reader,"revoke",initial+1,str(uuid4()))
    removed=change("revoke",initial+1)
    assert removed["revision"]==initial+2 and removed["changed"] and removed["after"] is None
    with pytest.raises(CoreError,match="permissions"),state.transaction(reader) as tx:
        tx.require_all({"project:read"})
    restored=change("restore",initial+2)
    assert restored["revision"]==initial+3 and restored["changed"] and restored["after"]==sorted(OWNER_PERMISSIONS)
    with state.transaction(reader,write=True) as tx:
        assert tx.get_membership_receipt(removed["operation_id"])==removed
        assert tx.get_membership_receipt(restored["operation_id"])==restored
        tx.revoke_membership(admin,operation_id=str(uuid4()),expected_revision=initial+3)
    with pytest.raises(CoreError,match="permissions"):
        change("revoke",initial+4)


@pytest.fixture
def modules(monkeypatch):
    monkeypatch.syspath_prepend(str(HERE))
    def load(name):
        spec = importlib.util.spec_from_file_location("test_editor_workbench_" + name, HERE / (name + ".py"))
        value = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(value)
        return value
    return load("inputs"), load("run")


def phase(which="first"):
    fields = {
        "project-peer": ["second_project_opened", "second_project_retained", "foreign_project_refused", "second_project_rechecked"],
        "peer": ["rust_navigation", "peer_overlap", "stale_refused"],
        "first": ["selection_opened", "selection_cancelled", "metadata_pick_opened", "metadata_pick_cancelled", "snapshot_restore_undone", "draft_restore_undone", "cancelled_before_edit", "rust_navigation", "rust_reused", "opened_project", "metadata_search", "manual_draft_saved", "real_bsl", "problems_exact_revision",
                  "concurrent_cli", "stale_refused", "revoked_write_refused", "forged_handle_refused",
                  "crash_stage_committed", "snapshot_pinned_before_restart", "semantic_cold", "unlinked_opened", "text_index", "descriptor_identity", "module_input_bound", "retained_inputs_checked", "revision_states", "bsl_cancel_requested"],
        "restart": ["selection_reopened", "selection_delta", "bsl_update_preview", "bsl_update_conflict", "bsl_update_resolution", "git_verified", "bsl_update_read_only", "module_input_reopened", "retained_inputs_reopened", "revision_reopened", "text_index", "metadata_index", "source_batch_compare", "semantic_reopen", "semantic_delta", "unlinked_reopened", "unlinked_delta", "rust_delta", "edt_navigation", "edt_identity", "descriptor_reopened", "fresh_extension_host", "persisted_context_restored", "pinned_snapshot_restored",
                    "historical_draft_restored", "reconciled_unobserved_commit", "inspect_did_not_repeat_save",
                    "historical_bsl_bound", "bsl_unknown_reopened", "source_unchanged",
                    "fixture_read_revoked","fixture_read_reopened","fixture_dirty_preserved","git_return_dirty",
                    "fixture_source_redacted","fixture_draft_redacted","fixture_bsl_update_redacted","fixture_stale_views_blocked"],
    }
    return {"schema": 1, "accepted": True, "runtime": "actual_windows_electron_extension_host", "phase": which,
            "process_id": 123, "model_calls": 0, "live_1c_apply": False,
            "fault_model": "durable_intent_commit_unobserved", **dict.fromkeys(fields[which], True),
            **({"verified_set_id": "a"*64} if which in {"first","restart"} else {}),
            **({"open_us": [100, 95, 92, 89, 97]} if which == "first" else {}),
            **({"retained_inputs": dict(base="1"*64, upstream="2"*64, draft="3"*64, addon="4"*64, addon_upstream="5"*64),
                "git_proof": dict(plan_id="1"*64, comparison_id="2"*64, evidence_id="3"*64,
                                 selection_id="4"*64, selection_evidence_id="5"*64, resolution_id="6"*64,
                                 resolution_comparison_id="7"*64, merge_evidence_id="8"*64, merge_comparison_id="9"*64,
                                 merge_resolution_evidence_id="a"*64, merge_resolution_comparison_id="b"*64,
                                 file_plan_id="c"*64, file_evidence_id="d"*64,
                                 common_review_id="e"*64, form_review_id="f"*64,
                                 renamed_plan_id="00"*32, renamed_evidence_id="01"*32,
                                 move_review_id="02"*32, xml_review_id="03"*32, edt_review_id="04"*32, layer_review_id="05"*32)}
           if which == "restart" else {})}


@pytest.mark.parametrize("name",["first","restart"])
def test_editor_verification_requires_a_set_in_both_hosts(modules,name):
    _, runner = modules
    value = phase(name)
    assert runner.reduce_phase(value)["verified_set_id"] == "a"*64
    for key in [None, True, "a"*63, "A"*64, "a"*64+"\n"]:
        with pytest.raises(RuntimeError, match="verified source set"):
            runner.reduce_phase(value | {"verified_set_id":key})
    value.pop("verified_set_id")
    with pytest.raises(RuntimeError, match="verified source set"):
        runner.reduce_phase(value)


@pytest.mark.parametrize("flag",["fixture_read_revoked","fixture_read_reopened","fixture_dirty_preserved","git_return_dirty",
                                 "fixture_source_redacted","fixture_draft_redacted","fixture_bsl_update_redacted","fixture_stale_views_blocked"])
def test_editor_access_requires_restart_evidence(modules,flag):
    _,runner=modules
    positive=phase("restart")
    assert runner.reduce_phase(positive)[flag] is True
    for value in [False,1,None]:
        with pytest.raises(RuntimeError):
            runner.reduce_phase(positive|{flag:value})
    positive.pop(flag)
    with pytest.raises(RuntimeError):
        runner.reduce_phase(positive)


def test_editor_retained_inputs_bind_all_three_and_the_unchanged_addon(modules):
    _, runner = modules
    value = phase("restart")
    ids = value["retained_inputs"]
    assert runner.reduce_phase(value)["retained_inputs"] == ids
    for invalid in [None, {}, ids | {"source": "private"}, ids | {"base": "?" * 64},
                    ids | {"draft": ids["base"]}, ids | {"addon_upstream": ids["addon"]},
                    {key: digest for key, digest in ids.items() if key != "addon"}]:
        with pytest.raises(RuntimeError, match="Invalid retained inputs"):
            runner.reduce_phase(value | {"retained_inputs": invalid})


def test_git_proof_is_mandatory_exact_and_contains_no_source_or_paths(modules):
    _, runner = modules
    value = phase("restart")
    proof = value["git_proof"]
    assert runner.reduce_phase(value)["git_proof"] == proof
    for invalid in [None, {}, proof | {"path": "/private"}, proof | {"plan_id": "upper"},
                    proof | {"resolution_comparison_id": proof["comparison_id"]},
                    proof | {"merge_resolution_evidence_id": proof["merge_evidence_id"]},
                    proof | {"file_plan_id": proof["plan_id"]},
                    proof | {"common_review_id": proof["form_review_id"]},
                    proof | {"move_review_id": proof["form_review_id"]},
                    proof | {"renamed_plan_id": proof["file_plan_id"]},
                    proof | {"xml_review_id": proof["edt_review_id"]},
                    proof | {"layer_review_id": proof["move_review_id"]},
                    {k: v for k, v in proof.items() if k != "renamed_evidence_id"},
                    {k: v for k, v in proof.items() if not k.endswith("_review_id")},
                    {k: v for k, v in proof.items() if not k.startswith("file_")},
                    {k: v for k, v in proof.items() if not k.startswith("merge_")},
                    {k: v for k, v in proof.items() if not k.startswith("resolution")},
                    proof | {"selection_id": proof["comparison_id"]}, proof | {"evidence_id": []}]:
        with pytest.raises(RuntimeError, match="Git proof"):
            runner.reduce_phase(value | {"git_proof": invalid})


def failed_phase():
    return {"schema": 1, "accepted": False, "phase": "restart", "process_id": 456,
            "runtime": "actual_windows_electron_extension_host", "model_calls": 0, "live_1c_apply": False,
            "fault_model": "durable_intent_commit_unobserved", "checkpoint": "restart.snapshot",
            "fresh_extension_host": True, "error": {"category": "assertion", "code": "ERR_ASSERTION",
                "operator": "deepStrictEqual", "actual": {"type": "null"}, "expected": {"type": "object"}}}


def test_failed_phase_retains_only_finite_diagnostics_and_cannot_pass(modules):
    _, runner = modules
    value = failed_phase() | {"app_name": "/private/source.bsl", "bsl": {"private_source": "never publish"}}
    reduced = runner.reduce_phase_failure(value, "restart")
    assert reduced == failed_phase()
    assert "private" not in json.dumps(reduced)
    with pytest.raises(RuntimeError, match="No positive real editor receipt"):
        runner.reduce_phase(value)


@pytest.mark.parametrize("defect", ["message", "stack", "checkpoint", "phase", "operator", "category",
                                       "object-body", "boolean-value", "integer-bool", "string-digest", "flag"])
def test_failed_phase_refuses_raw_or_unknown_diagnostic_data(modules, defect):
    _, runner = modules
    value = failed_phase()
    if defect in {"message", "stack"}:
        value["error"][defect] = "/private/source.bsl: confidential"
    elif defect == "checkpoint":
        value["checkpoint"] = "/private/source.bsl"
    elif defect == "phase":
        value["checkpoint"] = "first.metadata"
    elif defect in {"operator", "category"}:
        value["error"][defect] = "private exception string"
    elif defect == "object-body":
        value["error"]["actual"] = {"type": "object", "body": "private"}
    elif defect == "boolean-value":
        value["error"]["actual"] = {"type": "boolean", "value": 1}
    elif defect == "integer-bool":
        value["error"]["actual"] = {"type": "integer", "value": True}
    elif defect == "string-digest":
        value["error"]["actual"] = {"type": "string", "size_bytes": 5, "sha256": "private"}
    else:
        value["fresh_extension_host"] = 1
    with pytest.raises(RuntimeError):
        runner.reduce_phase_failure(value, "restart")


def test_restart_failure_preserves_validated_first_phase_and_primary_exception(modules, tmp_path, monkeypatch):
    _, runner = modules
    profile, evidence = tmp_path / "profile", tmp_path / "evidence"
    profile.mkdir(); evidence.mkdir()
    (profile / "phase-first.json").write_text(json.dumps(phase()))
    (profile / "phase-restart.json").write_text(json.dumps(failed_phase()))
    (evidence / "supervisor-first.json").write_text(json.dumps({"accepted": True, "cleanup_complete": True}))
    original = RuntimeError("private wrapper failure text")
    def command(*args, **kwargs):
        if args[3] == "host-restart":
            raise original
    monkeypatch.setattr(runner, "command", command)
    receipt = {"accepted": False}
    acceptance = runner.AcceptanceReceipt(evidence / "acceptance.json")
    runner.phase_attempt([], output=tmp_path, evidence=evidence, profile=profile, phase="first", receipt=receipt,
                         acceptance=acceptance)
    saved = json.loads((evidence / "acceptance.json").read_text())
    assert saved["accepted"] is False and saved["phases"]["first"]["owned_process_cleanup"] is True
    with pytest.raises(RuntimeError) as caught:
        try:
            runner.phase_attempt([], output=tmp_path, evidence=evidence, profile=profile, phase="restart", receipt=receipt,
                                 acceptance=acceptance)
        finally:
            runner.finish_receipt(acceptance, receipt, sys.exc_info()[1])
    assert caught.value is original
    assert receipt["phases"] == saved["phases"]
    assert receipt["phase_failures"]["restart"] == failed_phase()
    assert receipt["accepted"] is False and "private" not in json.dumps(receipt)
    assert json.loads((evidence / "acceptance.json").read_text()) == receipt


def test_both_phases_and_final_acceptance_update_the_same_real_receipt(modules, tmp_path, monkeypatch):
    _, runner = modules
    for which in ("first", "restart"):
        (tmp_path / ("phase-" + which + ".json")).write_text(json.dumps(phase(which)))
        (tmp_path / ("supervisor-" + which + ".json")).write_text(json.dumps({"accepted": True, "cleanup_complete": True}))
    monkeypatch.setattr(runner, "command", lambda *args, **kwargs: None)
    receipt = {"accepted": False}
    acceptance = runner.AcceptanceReceipt(tmp_path / "acceptance.json")
    for which in ("first", "restart"):
        runner.phase_attempt([], output=tmp_path, evidence=tmp_path, profile=tmp_path, phase=which,
                             receipt=receipt, acceptance=acceptance)
        assert json.loads(acceptance.path.read_text()) == receipt and receipt["accepted"] is False
    receipt["accepted"] = True
    runner.finish_receipt(acceptance, receipt, None)
    assert json.loads(acceptance.path.read_text()) == receipt
    assert set(receipt["phases"]) == {"first", "restart"}


def test_normal_quit_exit_zero_cannot_accept_a_failed_phase_or_drop_its_diagnostics(modules, tmp_path, monkeypatch):
    _, runner = modules
    (tmp_path / "phase-restart.json").write_text(json.dumps(failed_phase()))
    (tmp_path / "supervisor-restart.json").write_text(json.dumps({"accepted": True, "cleanup_complete": True}))
    monkeypatch.setattr(runner, "command", lambda *args, **kwargs: None)
    receipt = {"accepted": False}
    acceptance = runner.AcceptanceReceipt(tmp_path / "acceptance.json")
    with pytest.raises(RuntimeError, match="No positive real editor receipt"):
        try:
            runner.phase_attempt([], output=tmp_path, evidence=tmp_path, profile=tmp_path,
                                 phase="restart", receipt=receipt, acceptance=acceptance)
        finally:
            runner.finish_receipt(acceptance, receipt, sys.exc_info()[1])
    assert json.loads(acceptance.path.read_text()) == receipt
    assert receipt["phase_failures"]["restart"] == failed_phase()
    assert receipt["phases"] == {} and receipt["accepted"] is False


@pytest.mark.parametrize("which", ["first", "restart"])
def test_editor_window_uses_persistent_workspace_mode_and_startup_harness(modules, tmp_path, which):
    inputs, _ = modules
    supervisor = inputs.load(HERE / "supervisor.py", "editor_workbench_supervisor_controls")
    launch = {"editor": str(tmp_path / "VSCodium.exe"), "harness": str(HERE), "vsix": str(tmp_path / "target.vsix")}
    command = supervisor.editor_command(launch, tmp_path, which)
    assert not any(arg.startswith("--extensionTestsPath") for arg in command)
    assert command[command.index("--user-data-dir") + 1] == str(tmp_path / "editor-user")
    assert command[-1] == str(tmp_path / "profile/workspace")
    assert "--extensionDevelopmentPath=" + str(HERE) in command
    package = json.loads((HERE / "package.json").read_text())
    assert package["main"] == "host.cjs" and package["activationEvents"] == ["onStartupFinished"]


def test_editor_install_still_uses_exact_vsix_and_unknown_launch_mode_refuses(modules, tmp_path):
    inputs, _ = modules
    supervisor = inputs.load(HERE / "supervisor.py", "editor_workbench_install_controls")
    launch = {"editor": str(tmp_path / "VSCodium.exe"), "harness": str(HERE), "vsix": str(tmp_path / "target.vsix")}
    command = supervisor.editor_command(launch, tmp_path, "install")
    assert command[1] == str(tmp_path / "resources/app/out/cli.js")
    assert command[-2:] == ["--install-extension", launch["vsix"]]
    peer = supervisor.editor_command(launch, tmp_path, "peer")
    assert peer[peer.index("--user-data-dir") + 1] == str(tmp_path / "peer-user")
    assert peer[-1] == str(tmp_path / "profile/workspace")
    assert not any(arg.startswith("--extensionDevelopmentPath") for arg in command)
    with pytest.raises(ValueError, match="Unknown editor mode"):
        supervisor.editor_command(launch, tmp_path, "unknown")


def test_two_projects_require_distinct_profiles_and_one_registry(modules, tmp_path):
    inputs, runner = modules
    supervisor = inputs.load(HERE / "supervisor.py", "editor_project_supervisor")
    launch = {"editor": str(tmp_path / "VSCodium.exe"), "harness": str(HERE)}
    with pytest.raises(ValueError, match="Second project"):
        supervisor.editor_command(launch, tmp_path, "project-peer")
    command = supervisor.editor_command(launch | {"project_peer": True}, tmp_path, "project-peer")
    assert command[command.index("--user-data-dir") + 1] == str(tmp_path / "project-user")
    assert command[command.index("--extensions-dir") + 1] == str(tmp_path / "extensions")
    assert command[-1] == str(tmp_path / "profile-b/workspace")

    primary, peer = tmp_path / "profile", tmp_path / "profile-b"
    registry, relative = str(primary / "registry.sqlite3"), "Forms/F/Module.bsl"
    wasm = hashlib.sha256(b"module").hexdigest()
    def write(path, value):
        path.write_text(json.dumps(value), encoding="utf-8")
    projects = []
    for root, code in [(primary, b"first"), (peer, b"second")]:
        target = root / "source/base" / relative
        target.parent.mkdir(parents=True)
        target.write_bytes(code)
        (root / "workbench.wasm").write_bytes(b"module")
        config = dict(schema=1, registry=registry, project_id=root.name, workbench_wasm_sha256=wasm,
                      python="installed", core_version="development")
        snapshot = dict(project_id=root.name, snapshot_id=hashlib.sha256(code + b"revision").hexdigest())
        raw = hashlib.sha256(code).hexdigest()
        ref = dict(snapshot=snapshot, layer_id="base", relative_path=relative, raw_sha256=raw)
        scenario = dict(module=relative, workspace=str(root / "workspace"), head=dict(snapshot=snapshot),
                        ref=ref, snapshot=snapshot, original_sha256=raw)
        scenario.update({"other": projects[0]["ref"]} if projects else {"project_peer": True})
        projects.append(scenario)
        write(root / "profile.json", config)
        write(root / "scenario.json", scenario)
    binding, public = runner.project_inputs(primary, wasm)
    assert public["primary_sha256"] != public["second_sha256"] and public["common_registry"] is True
    assert set(public) == {"schema", "common_registry", "relative_path_sha256", "primary_sha256", "second_sha256"}
    assert relative not in json.dumps(public) and "profile" not in json.dumps(public)
    for name, value in [("registry", "another"), ("project_id", primary.name), ("semantic", {})]:
        write(peer / "profile.json", {**config, name: value})
        with pytest.raises(RuntimeError):
            runner.project_inputs(primary, wasm)
    write(peer / "profile.json", config)
    for name, value in [("other", projects[1]["ref"]), ("module", "Another.bsl"),
                        ("original_sha256", projects[0]["original_sha256"])]:
        write(peer / "scenario.json", {**scenario, name: value})
        with pytest.raises(RuntimeError):
            runner.project_inputs(primary, wasm)
    write(peer / "scenario.json", scenario)
    assert runner.project_inputs(primary, wasm)[0] == binding
    target.write_bytes(b"first")
    with pytest.raises(RuntimeError, match="module differs"):
        runner.project_inputs(primary, wasm)


def test_overlapping_project_receipt_needs_both_reloads_and_cleanup(modules):
    _, runner = modules
    confirm = {"second_window_ready": True, "first_project_still_blocked": True, "both_projects_reopened": True}
    restart = runner.reduce_phase(phase("restart") | confirm)
    second = runner.reduce_phase(phase("project-peer") | {"process_id": 456, "private": "never publish"})
    assert "private" not in second
    phases = {"restart": dict(restart, owned_process_cleanup=True), "project-peer": dict(second, owned_process_cleanup=True)}
    runner.project_phases(phases)
    with pytest.raises(RuntimeError, match="Two hosts"):
        runner.project_phases({**phases, "project-peer": {**phases["project-peer"], "process_id": 123}})
    for name, flags in [("restart", set(confirm)), ("project-peer", runner.PHASE_FLAGS["project-peer"])]:
        with pytest.raises(RuntimeError):
            runner.project_phases({name: phases[name]})
        for flag in flags | {"owned_process_cleanup"}:
            invalid = dict(phases[name])
            invalid.pop(flag)
            for case in [invalid, {**invalid, flag: 1}, {**invalid, flag: False}]:
                with pytest.raises(RuntimeError, match="overlapping projects"):
                    runner.project_phases({**phases, name: case})
                if flag != "owned_process_cleanup":
                    with pytest.raises(RuntimeError):
                        runner.reduce_phase(case)
    failed = dict(failed_phase(), phase="project-peer", checkpoint="project-peer.references",
                  second_project_opened=True, second_project_retained=True)
    assert runner.reduce_phase_failure(failed, "project-peer") == failed
    with pytest.raises(RuntimeError, match="checkpoint"):
        runner.reduce_phase_failure({**failed, "checkpoint": "restart.project-ready"}, "project-peer")


def test_both_host_failures_preserve_primary_and_join_partner(modules, tmp_path):
    from threading import Event
    _, runner = modules
    entered, stopped = Event(), Event()
    root_error = RuntimeError("first failure")
    state = {"phases": {"first": {"accepted": True}}}
    def attempt(name, receipt, target):
        receipt["phase_failures"] = {name: {"accepted": False}}
        if name == "project-peer":
            assert entered.wait(timeout=10)
            stopped.set()
            raise RuntimeError("partner failure")
        entered.set()
        raise root_error
    with pytest.raises(RuntimeError) as caught:
        runner.paired_hosts(attempt, "restart", "project-peer", state, None, tmp_path)
    assert caught.value is root_error and stopped.is_set()
    assert set(state["phase_failures"]) == {"restart", "project-peer"}
    assert state["phases"] == {"first": {"accepted": True}}


def test_peer_failure_propagates_inside_an_unrelated_exception_handler(modules, tmp_path):
    _, runner = modules
    state = {}
    peer_error = RuntimeError("only the peer failed")
    def attempt(name, receipt, _):
        if name == "project-peer":
            receipt["phase_failures"] = {name: {"accepted": False}}
            raise peer_error
        receipt["phases"] = {name: {"process_id": 12}}
    try:
        raise ValueError("handled earlier error")
    except ValueError:
        with pytest.raises(RuntimeError) as caught:
            runner.paired_hosts(attempt, "restart", "project-peer", state, None, tmp_path)
    assert caught.value is peer_error
    assert state["phase_failures"] == {"project-peer": {"accepted": False}}
    assert state["phases"] == {"restart": {"process_id": 12}}


def test_job_sample_requires_one_exact_nonzero_extension_host_identity(modules, tmp_path):
    inputs, _ = modules
    supervisor = inputs.load(HERE / "supervisor.py", "editor_observer_marker")
    marker = tmp_path / "sample-host.json"
    with pytest.raises(ValueError):
        supervisor.observed_host(tmp_path)
    for value in (b"", b"0", b"-1", b"001", b"1\n", b"1.0", b"4294967296", b"9" * 11, b"true"):
        marker.write_bytes(value)
        with pytest.raises(ValueError):
            supervisor.observed_host(tmp_path)
    for value in (1, 321, 0xFFFFFFFF):
        marker.write_bytes(str(value).encode("ascii"))
        assert supervisor.observed_host(tmp_path) == value


def test_job_sampler_refuses_unpinned_or_unexpected_libraries_before_loading(modules, tmp_path, monkeypatch):
    import ctypes
    inputs, _ = modules
    supervisor = inputs.load(HERE / "supervisor.py", "editor_observer_controls")
    monkeypatch.setattr(ctypes, "WinDLL", lambda *a, **kw: pytest.fail("unexpected load"), raising=False)
    body = b"test only"
    pin = hashlib.sha256(body).hexdigest()
    observer = tmp_path / "rentgen_job_memory.dll"
    other = tmp_path / "different.dll"
    other.write_bytes(body)
    observer.write_bytes(body)
    for path, key in [(observer, "0" * 64), (other, pin), (Path(observer.name), pin)]:
        with pytest.raises(ValueError, match="Invalid job observer"):
            supervisor.job_sampler(path, key)
    observer.write_bytes(b"")
    with pytest.raises(ValueError, match="Invalid job observer"):
        supervisor.job_sampler(observer, hashlib.sha256(b"").hexdigest())


@pytest.mark.parametrize("phase", ["start", "resume"])
def test_shell_trial_preserves_the_workspace_argument(modules, tmp_path, phase):
    inputs, _ = modules
    supervisor = inputs.load(HERE / "supervisor.py", "editor_workbench_trial_controls")
    launch = {"shell": "theia", "editor": "Theia.exe"}
    root = tmp_path / "private profile"
    workspace = str(root / "profile/workspace")
    command = supervisor.editor_command(launch, root, phase)
    assert command[1] == workspace
    assert "--user-data-dir=" + str(root / "trial-user") in command
    launch.update(shell="codium", editor="VSCodium.exe", extensions="installed", harness="probe")
    command = supervisor.editor_command(launch, root, phase)
    assert command[-1] == workspace
    assert "--extensions-dir=installed" in command
    with pytest.raises(ValueError):
        supervisor.editor_command(dict(launch, shell="unknown"), root, phase)


@pytest.mark.parametrize("shell", ["theia", "codium"])
def test_two_hosts_share_workspace_and_pin_but_not_editor_user_data(modules, tmp_path, shell):
    inputs, _ = modules
    supervisor = inputs.load(HERE / "supervisor.py", "navigation_trial_controls")
    launch = dict(editor="standalone.exe", shell=shell, extensions="installed", harness="probe")
    workspace = str(tmp_path / "profile/workspace")
    for phase in ("nav-owner", "nav-peer", "nav-reopen"):
        with pytest.raises(ValueError, match="Durable"):
            supervisor.editor_command(launch, tmp_path, phase)
        command = supervisor.editor_command(dict(launch, durable=True), tmp_path, phase)
        user = "trial-peer" if phase == "nav-peer" else "trial-user"
        assert command.count(workspace) == 1
        assert "--user-data-dir=" + str(tmp_path / user) in command
        if shell == "codium":
            assert "--extensions-dir=installed" in command
        else:
            assert command[1] == workspace


@pytest.mark.parametrize("shell", ["codium", "theia"])
def test_paired_reloads_only_share_the_durable_workspace(modules, tmp_path, shell):
    inputs, _ = modules
    supervisor = inputs.load(HERE / "supervisor.py", "paired_reload_controls")
    launch = dict(editor="standalone.exe", shell=shell, extensions="pinned", harness="probe")
    for i in range(12):
        mode = f"reload-{i}"
        with pytest.raises(ValueError, match="Durable"):
            supervisor.editor_command(launch, tmp_path, mode)
        command = supervisor.editor_command(dict(launch, durable=True), tmp_path, mode)
        assert command.count(str(tmp_path / "profile/workspace")) == 1
        assert "--user-data-dir=" + str(tmp_path / mode / "trial-user") in command
    for mode in ("reload-12", "reload-01", "reload-../other"):
        with pytest.raises(ValueError):
            supervisor.editor_command(dict(launch, durable=True), tmp_path, mode)


def test_visible_start_uses_a_separate_durable_theia_profile(modules, tmp_path):
    inputs, _ = modules
    supervisor = inputs.load(HERE / "supervisor.py", "visible_theia_controls")
    launch = dict(editor="standalone.exe", shell="theia", durable=True)
    for mode in [f"visible-{i}" for i in range(12)] + ["visible-switch", "visible-late-edit"]:
        command = supervisor.editor_command(launch, tmp_path, mode)
        assert command[1] == str(tmp_path / "profile/workspace")
        assert "--user-data-dir=" + str(tmp_path / mode / "trial-user") in command
        with pytest.raises(ValueError, match="Durable"):
            supervisor.editor_command(dict(launch, durable=False), tmp_path, mode)
        with pytest.raises(ValueError, match="Theia"):
            supervisor.editor_command(dict(launch, shell="codium"), tmp_path, mode)
    for mode in ("visible-12", "visible-01", "visible-../other", "visible-switch-0", "visible-late-edit-0"):
        with pytest.raises(ValueError):
            supervisor.editor_command(launch, tmp_path, mode)


@pytest.mark.parametrize("primary_failure", [False, True])
def test_final_receipt_io_failure_refuses_success_and_preserves_primary_error(modules, tmp_path, monkeypatch, primary_failure):
    _, runner = modules
    acceptance = runner.AcceptanceReceipt(tmp_path / "acceptance.json")
    receipt = {"accepted": False}
    acceptance.save(receipt)
    io_error, primary = OSError("receipt IO failed"), RuntimeError("original process failure")
    monkeypatch.setattr(runner.os, "fsync", lambda fd: (_ for _ in ()).throw(io_error))
    with pytest.raises(RuntimeError if primary_failure else OSError) as caught:
        try:
            if primary_failure:
                raise primary
        finally:
            runner.finish_receipt(acceptance, receipt, sys.exc_info()[1])
    assert caught.value is (primary if primary_failure else io_error)


def test_acceptance_writer_never_overwrites_preexisting_or_replaced_file(modules, tmp_path):
    _, runner = modules
    path = tmp_path / "acceptance.json"
    path.write_bytes(b"preexisting")
    with pytest.raises(FileExistsError):
        runner.AcceptanceReceipt(path).save({"accepted": False})
    assert path.read_bytes() == b"preexisting"
    path.unlink()
    acceptance = runner.AcceptanceReceipt(path)
    acceptance.save({"accepted": False})
    replacement = tmp_path / "replacement"
    replacement.write_bytes(b"foreign replacement")
    os.replace(replacement, path)
    with pytest.raises(RuntimeError, match="identity changed"):
        acceptance.save({"accepted": True})
    assert path.read_bytes() == b"foreign replacement"


def test_acceptance_writer_refuses_hardlink_alias_and_oversized_update(modules, tmp_path):
    _, runner = modules
    acceptance = runner.AcceptanceReceipt(tmp_path / "acceptance.json")
    acceptance.save({"accepted": False})
    original = acceptance.path.read_bytes()
    with pytest.raises(RuntimeError, match="exceeds 2 MiB"):
        acceptance.save({"accepted": False, "data": "x" * (2 * 1024**2)})
    assert acceptance.path.read_bytes() == original
    os.link(acceptance.path, tmp_path / "alias")
    with pytest.raises(RuntimeError, match="Unsafe acceptance receipt"):
        acceptance.save({"accepted": True})
    assert acceptance.path.read_bytes() == original


@pytest.mark.parametrize("invalid", [False, True])
def test_missing_or_unbounded_failed_phase_still_preserves_process_failure(modules, tmp_path, monkeypatch, invalid):
    _, runner = modules
    if invalid:
        (tmp_path / "phase-restart.json").write_bytes(b"x" * (1024**2 + 1))
    original = RuntimeError("private process detail")
    monkeypatch.setattr(runner, "command", lambda *args, **kwargs: (_ for _ in ()).throw(original))
    receipt = {"accepted": False}
    with pytest.raises(RuntimeError) as caught:
        runner.phase_attempt([], output=tmp_path, evidence=tmp_path, profile=tmp_path, phase="restart", receipt=receipt,
                             acceptance=runner.AcceptanceReceipt(tmp_path / "acceptance.json"))
    assert caught.value is original and receipt["accepted"] is False
    assert receipt["phase_failures"]["restart"]["diagnostic"] == "failed-phase-receipt-unavailable-or-invalid"
    assert "private" not in json.dumps(receipt)


def test_phase_file_duplicate_json_fields_are_not_admitted(modules, tmp_path):
    _, runner = modules
    (tmp_path / "phase-restart.json").write_bytes(b'{"accepted":false,"accepted":true}')
    with pytest.raises(RuntimeError, match="Duplicate editor receipt field"):
        runner.read_phase_file(tmp_path, "restart")


@pytest.mark.parametrize("which", ["first", "restart"])
def test_complete_receipt_reduced_without_private_body(modules, which):
    _, runner = modules
    value = phase(which) | {"private_source": "never publish", "environment": {"TOKEN": "never publish"}}
    assert runner.reduce_phase(value) == phase(which)


@pytest.mark.parametrize("changed", [
    {"selection_opened": False}, {"selection_cancelled": 1},
    {"snapshot_restore_undone": False}, {"draft_restore_undone": False}, {"snapshot_restore_undone": 1},
    {"metadata_pick_opened": False}, {"metadata_pick_cancelled": False}, {"cancelled_before_edit": False}, {"bsl_cancel_requested": False}, {"open_us": [0] * 5}, {"open_us": [True] * 5},
    {"rust_navigation": False}, {"rust_reused": False}, {"semantic_cold": False}, {"unlinked_opened": False}, {"text_index": False}, {"revision_states": False}, {"module_input_bound": False}, {"retained_inputs_checked": False}, {"descriptor_identity": False},
    {"accepted": False}, {"runtime": "node_service_mock"}, {"phase": "other"},
    {"process_id": True}, {"process_id": 0}, {"model_calls": 1}, {"live_1c_apply": True},
    {"fault_model": "real_tcp_loss"}, {"stale_refused": False}, {"real_bsl": "true"},
])
def test_incomplete_or_mislabelled_runtime_not_accepted(modules, changed):
    _, runner = modules
    with pytest.raises(RuntimeError):
        runner.reduce_phase(phase() | changed)


@pytest.mark.parametrize("flag", ["selection_reopened", "selection_delta", "bsl_update_preview", "bsl_update_conflict", "bsl_update_resolution", "git_verified", "bsl_update_read_only", "module_input_reopened", "retained_inputs_reopened", "descriptor_reopened", "edt_identity", "bsl_unknown_reopened", "revision_reopened", "text_index", "metadata_index", "source_batch_compare", "semantic_reopen", "semantic_delta", "unlinked_reopened", "unlinked_delta"])
def test_restart_requires_warm_read_and_real_delta(modules, flag):
    _, runner = modules
    with pytest.raises(RuntimeError):
        runner.reduce_phase(phase("restart") | {flag: False})


def test_child_environment_is_allowlisted(modules, monkeypatch):
    _, runner = modules
    for key in ("GITHUB_TOKEN", "AZURE_TOKEN", "CUSTOM_SECRET", "NODE_OPTIONS", "PYTHONPATH", "SSH_AUTH_SOCK"):
        monkeypatch.setenv(key, "not-in-child")
    monkeypatch.setenv("SYSTEMROOT", "C:\\Windows")
    result = runner.clean_env()
    assert result["SYSTEMROOT"] == "C:\\Windows"
    assert not any(value == "not-in-child" for value in result.values())


@pytest.mark.parametrize("url", ["http://github.com/a", "https://127.0.0.1/a", "https://user:pass@github.com/a", "https://example.org/a"])
def test_download_redirect_cannot_expand_fixed_origins(modules, url):
    inputs, _ = modules
    with pytest.raises(RuntimeError):
        inputs._HTTPSRedirect().redirect_request(urllib.request.Request("https://github.com/start"), None, 302, "", {}, url)


def test_receipt_write_does_not_overwrite_or_exceed_bound(modules, tmp_path):
    inputs, _ = modules
    path = tmp_path / "receipt.json"
    inputs.save(path, {"accepted": False})
    with pytest.raises(FileExistsError):
        inputs.save(path, {"accepted": True})
    with pytest.raises(RuntimeError):
        inputs.save(tmp_path / "large.json", {"large": "x" * (2 * 1024**2)})
    assert json.loads(path.read_text()) == {"accepted": False}


def test_binding_rejects_changed_head_before_package_execution(modules, tmp_path):
    inputs, _ = modules
    subprocess.run(["git", "init", "-q", str(tmp_path)], check=True)
    subprocess.run(["git", "-C", str(tmp_path), "-c", "user.name=Guard", "-c", "user.email=guard@example.invalid",
                    "commit", "--allow-empty", "-qm", "Owned verifier guard fixture"], check=True)
    with pytest.raises(RuntimeError, match="Checkout source differs"):
        inputs.bind_checkout(tmp_path, "0" * 40, "1" * 40, tmp_path / "absent.vsix")


@pytest.mark.parametrize("tamper", [None, "source", "vsix", "manifest", "research", "archive", "edt"])
def test_exact_git_and_vsix_bytes_bound_before_runtime(modules, tmp_path, tamper):
    inputs, _ = modules
    root = tmp_path / "checkout"
    extension = root / "integrations/vscode-rentgen"
    extension.mkdir(parents=True)
    # Match the repository's exact-byte policy regardless of inherited Git EOL settings.
    (root / ".gitattributes").write_bytes(b"* -text\n")
    (extension / "build.py").write_bytes(b"def build_bytes():\n    return b'exact-vsix'\n")
    (extension / "package.json").write_bytes(json.dumps({"publisher": "rentgen", "name": "project-companion", "version": "0.1.20"}).encode("utf-8"))
    product = root / "rentgen_core"
    product.mkdir()
    (product / "__init__.py").write_bytes(b"VALUE = 'bound source'\n")
    dependencies = {
        "manifest": "rust/platform-research/Cargo.toml",
        "research": "rust/platform-research/src/diff.rs",
        "archive": "rust/input-core/src/pair.rs",
        "edt": "packaging/fixtures/edt-inventory-v1/base/CommonTemplates/Layout/Layout.mdo",
    }
    for relative in dependencies.values():
        (root / relative).parent.mkdir(parents=True, exist_ok=True)
        (root / relative).write_bytes(b"bound input\n")
    subprocess.run(["git", "init", "-q", str(root)], check=True)
    subprocess.run(["git", "-C", str(root), "add", "."], check=True)
    subprocess.run(["git", "-C", str(root), "-c", "user.name=Guard", "-c", "user.email=guard@example.invalid",
                    "commit", "-qm", "Owned verifier source fixture"], check=True)
    head = subprocess.check_output(["git", "-C", str(root), "rev-parse", "HEAD"], text=True).strip()
    vsix = tmp_path / "exact.vsix"
    vsix.write_bytes(b"exact-vsix")
    if tamper == "source":
        (product / "__init__.py").write_bytes(b"VALUE = 'changed after commit'\n")
    elif tamper == "vsix":
        vsix.write_bytes(b"other-vsix")
    elif tamper in dependencies:
        (root / dependencies[tamper]).write_bytes(b"changed after commit\n")
    if tamper:
        with pytest.raises(RuntimeError, match="Source bytes differ|VSIX does not reproduce"):
            inputs.bind_checkout(root, head, head, vsix)
    else:
        bound = inputs.bind_checkout(root, head, head, vsix)
        assert bound["source_commit"] == bound["trigger_head"] == head
        assert bound["companion_id"] == "rentgen.project-companion"
        assert len(bound["files"]) == 3 + len(dependencies)
        assert set(dependencies.values()) <= bound["files"].keys()


@pytest.fixture
def installed_companion(tmp_path):
    """Synthetic pinned-installer layout; does not launch or qualify an editor."""
    package = {"name": "project-companion", "main": "extension.cjs", "activationEvents": ["onCommand:rentgen.open"]}
    payload = {"package.json": json.dumps(package).encode("utf-8"), "extension.cjs": b"module.exports = {};\n"}
    manifest = b'<PackageManifest Version="2.0.0">bound manifest</PackageManifest>\r\n'
    vsix = tmp_path / "companion.vsix"
    with ZipFile(vsix, "w") as archive:
        archive.writestr("extension.vsixmanifest", manifest)
        archive.writestr("[Content_Types].xml", b"<Types/>")
        for name, raw in payload.items():
            archive.writestr("extension/" + name, raw)
    extension = tmp_path / "installed"
    extension.mkdir()
    for name, raw in payload.items():
        (extension / name).write_bytes(raw)
    (extension / ".vsixmanifest").write_bytes(manifest)
    package["__metadata"] = {"installedTimestamp": 1, "targetPlatform": "undefined"}
    (extension / "package.json").write_bytes(json.dumps(package, indent=2).encode("utf-8"))
    return extension, vsix, manifest


def test_installed_companion_binds_generated_manifest_and_limited_package_metadata(modules, installed_companion):
    _, runner = modules
    extension, vsix, manifest = installed_companion
    diagnostic = {}
    inventory = runner.companion_files(extension, vsix, diagnostic)
    assert set(inventory) == {"package.json", "extension.cjs", ".vsixmanifest"}
    assert inventory[".vsixmanifest"] == {"sha256": hashlib.sha256(manifest).hexdigest(), "size_bytes": len(manifest)}
    assert diagnostic["accepted"] is True
    assert diagnostic["missing"]["count"] == diagnostic["unexpected"]["count"] == 0
    assert [item["relative_path"] for item in diagnostic["content_changed"]["entries"]] == ["package.json"]
    assert diagnostic["content_changed"]["entries"][0]["allowed_package_json_rewrite"] is True
    assert "installedTimestamp" not in json.dumps(diagnostic)


@pytest.mark.parametrize("tamper,category,name,message", [
    ("payload", "content_changed", "extension.cjs", "Installed extension bytes differ"),
    ("manifest", "content_changed", ".vsixmanifest", "Installed extension bytes differ"),
    ("extra", "unexpected", "unexpected.json", "Installed Companion file inventory differs"),
    ("missing-payload", "missing", "extension.cjs", "Installed Companion file inventory differs"),
    ("missing-manifest", "missing", ".vsixmanifest", "Installed Companion file inventory differs"),
    ("package", "content_changed", "package.json", "Installed extension manifest differs"),
    ("package-extra-setting", "content_changed", "package.json", "Installed extension manifest differs"),
    ("package-invalid", "content_changed", "package.json", "Installed extension manifest differs"),
], ids=["payload-bytes", "generated-manifest-bytes", "unknown-extra", "missing-payload", "missing-generated-manifest", "package-configuration", "package-extra-setting", "package-invalid-json"])
def test_installed_companion_tamper_and_unknown_inventory_refuse_with_reduced_delta(
        modules, installed_companion, tamper, category, name, message):
    _, runner = modules
    extension, vsix, _ = installed_companion
    private_body = b"private fixture body must not appear in reduced evidence"
    if tamper.startswith("missing-"):
        (extension / name).unlink()
    elif tamper in {"package", "package-extra-setting"}:
        package = json.loads((extension / name).read_bytes())
        package["main" if tamper == "package" else "unexpectedSetting"] = "changed.cjs"
        (extension / name).write_bytes(json.dumps(package).encode("utf-8"))
    else:
        (extension / name).write_bytes(private_body)
    diagnostic = {}
    with pytest.raises(RuntimeError, match=message):
        runner.companion_files(extension, vsix, diagnostic)
    assert diagnostic["accepted"] is False
    entries = {item["relative_path"]: item for item in diagnostic[category]["entries"]}
    assert name in entries
    if category != "missing":
        assert entries[name]["actual"]["sha256"] == hashlib.sha256((extension / name).read_bytes()).hexdigest()
    if category != "unexpected":
        assert entries[name]["expected"]["sha256"]
    text = json.dumps(diagnostic)
    assert private_body.decode() not in text and str(extension) not in text


def test_vsix_payload_cannot_shadow_generated_manifest(modules, installed_companion):
    _, runner = modules
    extension, vsix, _ = installed_companion
    with ZipFile(vsix, "a") as archive:
        archive.writestr("extension/.vsixmanifest", b"shadow")
    with pytest.raises(RuntimeError, match="VSIX payload shadows installed manifest"):
        runner.companion_files(extension, vsix)


def test_companion_inventory_diagnostic_is_bounded_and_omits_unsafe_names(modules):
    _, runner = modules
    record = {"sha256": "0" * 64, "size_bytes": 1}
    actual = {f"file-{number:03}.cjs": record for number in range(100)}
    unsafe = "/private/path/" + "x" * 300
    actual[unsafe] = record
    diagnostic = runner.companion_delta(actual, {}, set(), set())
    assert diagnostic["accepted"] is False
    assert diagnostic["unexpected"]["count"] == 101
    assert diagnostic["unexpected"]["truncated"] is True
    assert len(diagnostic["unexpected"]["entries"]) == runner.MAX_COMPANION_DELTA_ENTRIES
    redacted = diagnostic["unexpected"]["entries"][0]
    assert redacted["relative_path_omitted"] is True
    assert redacted["relative_path_sha256"] == hashlib.sha256(unsafe.encode()).hexdigest()
    assert unsafe not in json.dumps(diagnostic)
    assert len(json.dumps(diagnostic).encode()) < 32 * 1024


def test_real_runtime_never_skips_on_non_windows(modules, monkeypatch):
    _, runner = modules
    monkeypatch.setattr(runner.sys, "platform", "linux")
    with pytest.raises(RuntimeError, match="Real Windows"):
        runner.verify(None)

def test_peer_requires_overlap_and_its_own_refusal(modules):
    _, runner = modules
    valid = phase("peer")
    assert runner.reduce_phase(valid) == valid
    for flag in ("rust_navigation", "peer_overlap", "stale_refused"):
        with pytest.raises(RuntimeError):
            runner.reduce_phase(valid | {flag: False})
