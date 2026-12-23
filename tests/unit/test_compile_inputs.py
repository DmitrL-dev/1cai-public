"""Real Core state/CLI, synthetic compiler records and isolated POSIX IO adapters."""

from contextlib import nullcontext
from dataclasses import asdict
import json
import os
from pathlib import Path
import subprocess
import sys
from types import SimpleNamespace
from uuid import uuid4

import pytest

import compile_inputs_fixture as fixtures
from project_access_test_support import grant_membership, revoke_membership
from test_posix_snapshot_session import make_generation, PROJECT
from test_semantic_core import BOUND_FORM, FORM_MODULE, native, owned_installation
from rentgen_core import _windows_source_tree as windows, capabilities, cli, metadata_apply_gate as gate, resolver
from rentgen_core.manifests import canonical_bytes, sha256
from rentgen_core.errors import CoreError
from rentgen_core.sources import SnapshotReadLimits


def test_materialized_1c_inventory_uses_snapshot_limits_only_for_compiler():
    limit = SnapshotReadLimits().max_source_entries
    rows = [dict(path=f"file-{i:05}.bin", size=0, sha256=sha256(b"")) for i in range(limit + 1)]
    with pytest.raises(CoreError, match="Invalid metadata"):
        gate._inventory(rows[:8193])
    assert gate._inventory(rows[:limit], limit) == sha256(canonical_bytes(rows[:limit]))
    with pytest.raises(CoreError, match="Invalid metadata"):
        gate._inventory(rows, limit)
    rows[0]["size"] = gate.MAX_FILE + 1
    with pytest.raises(CoreError, match="Invalid metadata"):
        gate._inventory(rows[:1], limit)


@pytest.fixture
def compile_case(tmp_path, monkeypatch, capsys, make_generation):
    g, runtime, (lib, digest, cache) = owned_installation(
        tmp_path, monkeypatch, make_generation, ("designer_xml", BOUND_FORM[1] | {
            "Configuration.xml": fixtures.CONFIG, "Данные/Файл.bin": b"\xff\x00binary"}))
    with g.state.transaction(g.owner, write=True) as tx:
        grant_membership(tx, g.principal, {"project:read", "source:edit", "analysis:run"})
    monkeypatch.setattr(resolver, "sys", SimpleNamespace(platform="linux"))
    monkeypatch.setattr(cli, "current_local_principal", lambda **_: g.principal)
    common = ["--registry", str(runtime.registry_path), "--project", PROJECT]
    capsys.readouterr()  # Discard scanner progress from constructing the generation.

    def invoke(*arguments, failed=False):
        status = cli.main([*arguments, *common])
        out = capsys.readouterr()
        if out.err and arguments[0] == "proposal-platform-check":
            assert json.loads(out.err) == {"recovery":{
                "project_id":PROJECT, "operation_id":arguments[arguments.index("--operation-id")+1]}}
        else:
            assert not out.err
        reply = json.loads(out.out)
        assert (status != 0) == failed, reply.get("error")
        if failed:
            assert "result" not in reply
            return reply["error"]["code"]
        return reply["result"]

    snapshot = ["--snapshot", g.snapshot.snapshot_id]
    ref = dict(snapshot=asdict(g.snapshot), layer_id="base", relative_path=FORM_MODULE,
               raw_sha256=sha256(g.contents[FORM_MODULE]))
    replacement = b"Procedure Open()\r\n    X = 42;\r\nEndProcedure\r\n"
    (tmp_path / "new.bsl").write_bytes(replacement)
    (tmp_path / "ref.json").write_text(json.dumps(ref), "utf-8")
    proposal = invoke("proposal-create", *snapshot, "--source-ref-json", str(tmp_path / "ref.json"),
                      "--replacement-file", str(tmp_path / "new.bsl"))["proposal"]
    (tmp_path / "save.json").write_text(json.dumps(proposal), "utf-8")
    draft = str(uuid4())
    receipt = invoke("draft-save", *snapshot, "--draft-id", draft, "--operation-id", str(uuid4()),
                     "--expected-revision", "0", "--proposal-json", str(tmp_path / "save.json"), "--title", "Форма")
    run = fixtures.record(g.root, g.principal, receipt, g.contents, replacement, diagnostics=True)
    # Exercise the Windows-only operation through controlled POSIX file reads.
    # The separate Windows job must check actual pinned directories and files.
    monkeypatch.setattr(capabilities, "_platform", "win32")
    for module in (windows, gate):
        monkeypatch.setattr(module, "pinned_directory", lambda *args: nullcontext())
        monkeypatch.setattr(module, "read_retained", lambda path, limit: path.read_bytes())
    monkeypatch.setattr(gate, "_compiler_tree", fixtures.inventory)
    monkeypatch.setattr(gate, "_pin_inputs", lambda *args: nullcontext())
    args = ["proposal-platform-result", "--operation-id", run.name]
    pins = ["--verify-draft-id", draft, "--revision", "1", "--platform-sha256", fixtures.EXE_HASH,
            "--semantic-module", str(lib), "--semantic-sha256", digest]
    return SimpleNamespace(invoke=invoke, g=g, run=run, receipt=receipt, args=args, pins=pins,
                           cache=cache, registry=runtime.registry_path, replacement=replacement)


@native
def test_cli_compares_one_retained_run_with_saved_bytes_and_preserves_legacy_result(compile_case):
    c = compile_case
    original = c.invoke(*c.args)
    assert original["status"] == "completed"
    check = c.invoke(*c.args, *c.pins)["compile_inputs"]
    assert check["draft_id"] == c.receipt["draft_id"] and check["operation_id"] == c.receipt["operation_id"]
    assert check["run_id"] == c.run.name and check["report_sha256"] == original["report"]["report_sha256"]
    assert check["files"] == len(c.g.contents) and check["draft_binding"] == "proposal_content_only"
    assert check["baseline"] == "passed" and check["candidate"] == "diagnostics_present"
    assert check["status"] == "diagnostics" and check["live_verified"] is check["write_allowed"] is False
    assert check["build"] == check["database"] == "unobserved"
    for private in ["private fixture log", "1cv8.exe", "Procedure", FORM_MODULE, str(c.g.root)]:
        assert private not in json.dumps(check)
    assert c.invoke(*c.args) == original and not list(c.cache.iterdir())
    for i in range(0, len(c.pins), 2):
        assert c.invoke(*c.args, *c.pins[:i], *c.pins[i+2:], failed=True) == "INVALID_ARGUMENT"


def _ticket(receipt, run):
    fields = {k: receipt[k] for k in ("draft_id", "revision", "operation_id")}
    expected = dict(schema=1, kind="rentgen.saved-compile-request", project_id=PROJECT, run_id=run.name,
                    platform_executable_sha256=fixtures.EXE_HASH, source_ref=receipt["source_ref"],
                    proposal_content_id=receipt["proposal_content_id"], **fields)
    return dict(schema=1, binding_id=sha256(canonical_bytes(expected)), **fields)


@native
def test_save_bound_launch_only_replays_its_exact_receipt(compile_case, tmp_path, monkeypatch):
    """No executable or infobase. Only an already published comparison can be replayed."""
    from rentgen_core import platform_check as controller

    c = compile_case
    def refuse(*args, **kwargs):
        pytest.fail("a replay must stop before accessing the executor or reserving a new run")
    monkeypatch.setattr(controller,"reserve_run",refuse)
    monkeypatch.setattr(windows,"pinned_retained",refuse)
    monkeypatch.setattr(controller.NativePlatform,"check",refuse)
    request_file, report_file = c.run / "request.json", c.run / "report.json"
    request = json.loads(request_file.read_bytes())
    report = json.loads(report_file.read_bytes())
    initial = c.receipt
    draft, op = initial["draft_id"], initial["operation_id"]
    snapshot = initial["source_ref"]["snapshot"]["snapshot_id"]
    executable = request["input"]["platform_executable"]
    assert not Path(executable).exists()
    ticket = _ticket(initial, c.run)
    strict = ["--save-operation-id",op]
    launch = ["proposal-platform-check", "--operation-id",c.run.name, "--snapshot",snapshot,
              "--platform",executable,"--platform-sha256",fixtures.EXE_HASH,
              "--proposal-json",str(tmp_path/"save.json")]
    selection = ["--bind-draft-id",draft,"--revision","1",*strict,*c.pins[6:]]
    assert c.invoke(*c.args,*strict,failed=True) == "INVALID_ARGUMENT"
    assert c.invoke(*c.args,*c.pins,*strict,failed=True) == "SOURCE_REF_MISMATCH"
    assert c.invoke(*launch,*selection,failed=True) == "PLATFORM_RUN_CONFLICT"
    for i in range(0,len(selection),2):
        assert c.invoke(*launch,*selection[:i],*selection[i+2:],failed=True) == "INVALID_ARGUMENT"
    request["input"].update(profile="native-compile-v2",saved_draft=ticket)
    request_file.write_bytes(canonical_bytes(request))
    assert c.invoke(*c.args,failed=True)=="PLATFORM_RUN_CORRUPT"
    report["saved_draft"] = ticket
    fixtures.seal(report_file,report)
    assert c.invoke(*launch,*selection) == report
    assert c.invoke(*launch,failed=True)=="PLATFORM_RUN_CONFLICT"
    proof = c.invoke(*c.args,*c.pins,*strict)["compile_inputs"]
    assert proof["binding_id"]==ticket["binding_id"] and proof["draft_binding"]=="saved_operation"
    assert c.invoke(*c.args,*c.pins)["compile_inputs"]==proof
    assert proof["build"]==proof["database"]=="unobserved"
    assert proof["live_verified"] is proof["write_allowed"] is False
    second = c.invoke("draft-save","--snapshot",snapshot,"--draft-id",draft,"--operation-id",str(uuid4()),
        "--expected-revision","1","--proposal-json",str(tmp_path/"save.json"),"--title","Форма")
    assert second["proposal_content_id"]==initial["proposal_content_id"] and second["revision"]==2
    other = second["operation_id"]
    assert c.invoke(*launch,*selection[:5],other,*selection[6:],failed=True)=="SOURCE_REF_MISMATCH"
    assert c.invoke(*launch,*selection[:3],"2","--save-operation-id",other,*selection[6:],
                    failed=True)=="PLATFORM_RUN_CONFLICT"
    assert c.invoke(*c.args,*c.pins[:3],"2",*c.pins[4:],failed=True)=="SOURCE_REF_MISMATCH"
    assert c.invoke(*c.args,*c.pins,"--save-operation-id",other,failed=True)=="SOURCE_REF_MISMATCH"
    assert c.invoke(*c.args,*c.pins,*strict)["compile_inputs"]==proof
    assert not Path(executable).exists()
    report["saved_draft"] = dict(ticket,revision=2,operation_id=other)
    fixtures.seal(report_file,report)
    assert c.invoke(*c.args,failed=True)=="PLATFORM_RUN_CORRUPT"


@native
def test_cli_withholds_changed_compiler_evidence_and_wrong_subject(compile_case):
    c = compile_case
    def rejected(*pins):
        return c.invoke(*c.args, *(pins or c.pins), failed=True)

    assert rejected(*c.pins[:-1], "0"*64) == "SEMANTIC_MODULE_UNAVAILABLE"
    assert rejected(*c.pins[:5], "0"*64, *c.pins[6:]) == "METADATA_GATE_CONFLICT"
    assert rejected(*c.pins[:3], "2", *c.pins[4:]) == "DRAFT_NOT_FOUND"
    for name in ("baseline/Configuration.xml", "candidate/Данные/Файл.bin",
                 "candidate-check.log", "baseline-load.stderr", "candidate-roundtrip/"+FORM_MODULE):
        path = c.run / name
        raw = path.read_bytes()
        path.write_bytes(raw + b"!")
        assert rejected() == "METADATA_GATE_CONFLICT"
        path.write_bytes(raw)
    path = c.run / "report.json"
    report = json.loads(path.read_bytes())
    report["candidate_input_sha256"] = report["baseline_input_sha256"]
    fixtures.seal(path, report)
    assert rejected() == "SOURCE_REF_MISMATCH"


@native
def test_revoke_after_inspection_does_not_emit_an_answer(compile_case, monkeypatch):
    c = compile_case
    original = gate._completed
    calls = []
    def revoke(*args):
        result = original(*args)
        with c.g.state.transaction(c.g.owner, write=True) as tx:
            revoke_membership(tx, c.g.principal)
        calls.append(True)
        return result
    monkeypatch.setattr(gate, "_completed", revoke)
    code = c.invoke(*c.args, *c.pins, failed=True)
    assert calls == [True] and code == "PROJECT_FORBIDDEN"


def _launcher(path, root):
    path.write_text(f"""import sys
from types import SimpleNamespace
from contextlib import nullcontext
sys.path[:0] = [{str(root)!r}, {str(Path(__file__).resolve().parent)!r}]
import compile_inputs_fixture as fixture
from rentgen_core import _windows_source_tree as windows, capabilities, cli, metadata_apply_gate as gate, resolver
from rentgen_core.context import Principal
capabilities._platform = 'win32'
resolver.sys = SimpleNamespace(platform='linux')
cli.current_local_principal = lambda **kwargs: Principal('reader','local_os')
for module in (windows, gate):
    module.pinned_directory = lambda *args: nullcontext()
    module.read_retained = lambda path, limit: path.read_bytes()
gate._compiler_tree = fixture.inventory
gate._pin_inputs = lambda *args: nullcontext()
if sys.argv[1] != 'proposal-platform-result':
    raise RuntimeError('read-only fixture')
raise SystemExit(cli.main(sys.argv[1:]))
""", encoding="utf-8")
    return path


@native
@pytest.mark.skipif(sys.platform != "darwin" or not all(os.environ.get(key) for key in (
    "RENTGEN_TEST_PAIRED_SOURCES", "RENTGEN_TEST_PRIOR_CORE", "RENTGEN_TEST_PRIOR_MODULE")),
    reason="Private two-version Darwin timing with synthetic retained records")
@pytest.mark.parametrize("saved", [False, True], ids=["ordinary", "saved"])
def test_retained_report_cost(compile_case, tmp_path, capsys, saved):
    c = compile_case
    root = Path(os.environ["RENTGEN_TEST_PRIOR_CORE"])
    prior = Path(os.environ["RENTGEN_TEST_PRIOR_MODULE"])
    assert root.is_absolute() and (root / "rentgen_core" / "local.py").is_file()
    assert prior.is_absolute() and prior.name == "_rentgen_semantic.so"
    launcher = _launcher(tmp_path / "old.py", root)
    current = _launcher(tmp_path / "new.py", Path(__file__).resolve().parents[2])
    extra = []
    if saved:
        run = fixtures.record(c.g.root, c.g.principal, c.receipt, c.g.contents, c.replacement, diagnostics=True)
        ticket = _ticket(c.receipt, run)
        request = json.loads((run / "request.json").read_bytes())
        request["input"].update(profile="native-compile-v2", saved_draft=ticket)
        (run / "request.json").write_bytes(canonical_bytes(request))
        report = json.loads((run / "report.json").read_bytes())
        fixtures.seal(run / "report.json", dict(report, saved_draft=ticket))
        extra = ["--saved-run", run.name, ticket["operation_id"], ticket["binding_id"]]
    result = subprocess.run([os.environ["RENTGEN_TEST_PAIRED_SOURCES"], "--sessions", launcher, prior,
        sha256(prior.read_bytes()), "--compile-checks", sys.executable, current, c.registry,
        c.pins[7], c.pins[9], PROJECT, c.run.name, c.receipt["draft_id"], fixtures.EXE_HASH, *extra],
        check=True, capture_output=True, timeout=360, cwd=tmp_path)
    data = json.loads(result.stdout)
    assert not result.stderr and data["method"] == ("synthetic-saved-compile-v1" if saved else "synthetic-compile-inputs-v1")
    if saved:
        assert data["prior_sha256"] == sha256(prior.read_bytes())
        assert set(data["medians"]) == {"before", "legacy", "bound"}
    assert data["native_executed"] is data["installed"] is False
    assert data["module_sha256"] == c.pins[9] and data["files"] == len(c.g.contents)
    assert len(data["samples"]) == 18 and len({tuple(s["path"] for s in data["samples"][i:i+3])
                                              for i in range(0, 18, 3)}) == 6
    with capsys.disabled():
        print(json.dumps(data, sort_keys=True))
