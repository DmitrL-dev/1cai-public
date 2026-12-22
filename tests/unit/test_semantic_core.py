"""Real Rust, SDK, SQLite and owned retained fixtures. No installed platform claim."""

import asyncio
import base64
from dataclasses import asdict
import hashlib
import io
import json
import os
from pathlib import Path
import subprocess
import sys

from mcp import types
import pytest

from project_access_test_support import revoke_membership
from test_posix_snapshot_session import make_generation, generation, MODULE, PROJECT
from rentgen_core import _posix_snapshot_session as posix, _sqlite, capabilities, cli, stdio_mcp as mcp
from rentgen_core.context import Principal
from rentgen_core.errors import CoreError
from rentgen_core.local import LocalRuntime
from rentgen_core.registry import ProjectRegistry

TOOL = "rentgen_semantic_query"
BATCH = "rentgen_source_batch"
ARGS = dict(project_id=PROJECT, snapshot_id="a" * 64, query="summary")


@pytest.mark.parametrize("platform,enabled", [("linux", True), ("win32", True), ("darwin", False)])
def test_explicit_semantic_scope_only(tmp_path, monkeypatch, platform, enabled):
    monkeypatch.setattr(capabilities, "_platform", platform)
    assert capabilities.operation_supported(TOOL) is enabled
    assert capabilities.operation_supported(BATCH) is enabled
    assert BATCH not in mcp.McpScope().allowed_tools
    assert TOOL not in mcp.McpScope().allowed_tools
    with pytest.raises(CoreError):
        mcp.validate_arguments(TOOL, ARGS)
    config = (tmp_path / "module", "f" * 64, tmp_path)
    for scope in [dict(project_id=PROJECT), dict(allowed_tools=[TOOL]),
                  dict(project_id=PROJECT, allowed_tools=[TOOL], semantic=None)]:
        with pytest.raises(ValueError):
            mcp.McpScope(**({"semantic": config} | scope))
    scope = mcp.McpScope(PROJECT, [TOOL], config)
    with pytest.raises(CoreError, match="startup scope"):
        mcp.validate_arguments(BATCH, {})
    with pytest.raises(CoreError):
        mcp.validate_arguments(BATCH, {}, scope=scope)
    with pytest.raises(ValueError):
        mcp.McpScope(PROJECT, [BATCH, TOOL], (*config[:2], None))
    with pytest.raises(CoreError):
        mcp.validate_arguments(TOOL, ARGS, scope=mcp.McpScope(PROJECT, [BATCH], (*config[:2], None)))
    server = mcp.create_server(object(), Principal("fixture", "local_os"), scope=scope)
    listing = asyncio.run(server.request_handlers[types.ListToolsRequest](types.ListToolsRequest(method="tools/list")))
    assert [t.name for t in listing.root.tools] == ([TOOL] if enabled else [])
    if enabled:
        assert listing.root.tools[0].annotations.readOnlyHint is True
    mcp.validate_arguments(TOOL, ARGS, scope=scope)
    for change in [
        {"project_id": "22222222-2222-4222-8222-222222222222"}, {"snapshot_id": "head"},
        {"cache": str(tmp_path)}, {"semantic_module": "x"}, {"principal": "owner"},
        {"query": "rename"}, {"offset": True}, {"offset": -1}, {"offset": 3000001},
    ]:
        with pytest.raises(CoreError):
            mcp.validate_arguments(TOOL, ARGS | change, scope=scope)


@pytest.fixture
def installed(tmp_path, monkeypatch, make_generation, request):
    # The same internal POSIX storage contract runs on Darwin. Public
    # operations there remain closed and are tested separately above.
    monkeypatch.setattr(capabilities, "_platform", "linux")
    generation = make_generation(extra=getattr(request, "param", None))
    lib = Path(os.environ["RENTGEN_SEMANTIC_MODULE"])
    config = (lib, hashlib.sha256(lib.read_bytes()).hexdigest(), tmp_path / "private")
    config[2].mkdir(mode=0o700)
    registry = ProjectRegistry.create(tmp_path / "registry.sqlite3")
    with _sqlite.transaction(registry.path, write=True) as database:
        database.execute("INSERT INTO projects VALUES (?,?,?,?)", (
            PROJECT, str(tmp_path / "absent-live"), str(generation.root), "Retained fixture"))
    runtime = LocalRuntime(registry.path)
    return generation, runtime, config


native = pytest.mark.skipif(sys.platform not in {"darwin", "linux"} or
    not os.environ.get("RENTGEN_SEMANTIC_MODULE"), reason="POSIX Rust extension contract")


def sdk(installation, *, tool=TOOL, **extra):
    g, runtime, config = installation
    args = {"project_id": PROJECT, "snapshot_id": g.snapshot.snapshot_id} | extra
    if tool == TOOL:
        args.setdefault("query", "summary")
    else:
        config = (*config[:2], None)
    reply = mcp._execute(runtime, g.principal, tool, args, scope=mcp.McpScope(PROJECT, [tool], config))
    return types.JSONRPCResponse(jsonrpc="2.0", id=41, result=reply.model_dump(
        by_alias=True, mode="json", exclude_none=True)).model_dump(by_alias=True, mode="json", exclude_none=True)


def write(installation, frame):
    g, runtime, _ = installation
    output = io.BytesIO()
    mcp._GuardedOutput(output, runtime, g.principal)._write(json.dumps(frame) + "\n")
    value = json.loads(output.getvalue())["result"]
    assert "rentgenOutputScope" not in value.get("_meta", {})
    return value["structuredContent"]


def batch_refs(g):
    return [{"snapshot": asdict(g.snapshot), "layer_id": "base", "relative_path": path,
             "raw_sha256": hashlib.sha256(raw).hexdigest()} for path, raw in reversed(list(g.contents.items()))]


@pytest.mark.skipif(sys.platform != "darwin" or not os.environ.get("RENTGEN_TEST_PAIRED_SOURCES"),
                    reason="Opt-in Darwin internal POSIX contract timing only")
@native
@pytest.mark.parametrize("installed", [None, {f"data{i}.bin": bytes([i])*196608 for i in range(4)}],
                         indirect=True, ids=["two_modules", "four_binary"])
def test_internal_posix_fresh_process_pairs(installed, tmp_path):
    """Exercise the same private POSIX fixture in fresh processes; no macOS adapter or installation."""
    g, runtime, (lib, digest, _) = installed
    root = Path(__file__).resolve().parents[2]
    launcher = tmp_path / "fixture_cli.py"
    launcher.write_text(f"""import sys
from types import SimpleNamespace
sys.path.insert(0, {str(root)!r})
from rentgen_core import capabilities, cli, resolver
from rentgen_core.context import Principal
capabilities._platform = "linux"
resolver.sys = SimpleNamespace(platform="linux")
cli.current_local_principal = lambda: Principal("reader","local_os")
raise SystemExit(cli.main(sys.argv[1:]))
""", encoding="utf-8")
    suffix = ".bin" if len(g.contents) > 3 else ".bsl"
    refs = [r for r in batch_refs(g) if r["relative_path"].endswith(suffix)]
    result = subprocess.run([os.environ["RENTGEN_TEST_PAIRED_SOURCES"], sys.executable, launcher,
        runtime.registry_path, "fixture", lib, digest, json.dumps(refs)], check=True, capture_output=True,
        timeout=180, cwd=tmp_path)
    data = json.loads(result.stdout)
    assert data["installed"] is False and data["identical_rows"] is True and not result.stderr
    assert data["files"] == len(refs) and len(data["samples"]) == 12
    assert data["total_bytes"] == sum(len(g.contents[r["relative_path"]]) for r in refs)
    (tmp_path / "measurements.json").write_bytes(result.stdout)
    print(data["files"], data["total_bytes"], data["medians"])


@native
@pytest.mark.parametrize("installed", [{"Тест.bin": b"\x00\xfe\xff\x0a"}], indirect=True)
def test_batch_bytes_cli_and_sdk_share_the_contract_without_a_cache(installed, monkeypatch, capsys):
    g, runtime, (lib, digest, cache) = installed
    refs = batch_refs(g)
    cache.rmdir()
    sessions = []
    enter = posix._PosixSnapshotSession.__enter__

    def record(session):
        sessions.append(session)
        return enter(session)

    monkeypatch.setattr(posix._PosixSnapshotSession, "__enter__", record)
    monkeypatch.setattr(cli, "current_local_principal", lambda: g.principal)
    args = ["source-batch", "--registry", str(runtime.registry_path), "--project", PROJECT,
            "--snapshot", g.snapshot.snapshot_id, "--semantic-module", str(lib),
            "--semantic-sha256", digest, "--refs", json.dumps(refs, ensure_ascii=False)]
    status = cli.main(args)
    out, err = capsys.readouterr()
    assert status == 0, (out[:240], err)
    page = json.loads(out)["result"]["source_batch"]
    assert len(sessions) == 1 and sessions[0]._phase == "closed"
    assert page == write(installed, sdk(installed, tool=BATCH, refs=refs))["result"]["source_batch"]
    assert page["snapshot"] == g.snapshot.snapshot_id
    assert page["total_bytes"] == sum(map(len, g.contents.values()))
    for row, ref in zip(page["sources"], refs, strict=True):
        raw = g.contents[ref["relative_path"]]
        assert row == dict(ref=ref, raw_sha256=ref["raw_sha256"], size_bytes=len(raw),
                           encoding="base64", data=base64.b64encode(raw).decode())
    assert len(sessions) == 2 and not cache.exists()
    assert all(s._phase == "closed" and not s._buffers for s in sessions)
    for change in [{"raw_sha256": "0"*64}, {"relative_path": "unknown"}, {"relative_path": "../a"}]:
        bad = [*refs[:-1], refs[-1] | change]
        assert cli.main([*args[:-1], json.dumps(bad)]) != 0
        assert "error" in json.loads(capsys.readouterr().out)
        assert "error" in write(installed, sdk(installed, tool=BATCH, refs=bad))


@native
@pytest.mark.parametrize("action", ["revoke", "extra_frame", "wrong_id"])
def test_batch_cli_guards_the_exact_final_frame(installed, monkeypatch, capsys, action):
    g, runtime, (lib, digest, _) = installed
    original = LocalRuntime.source_batch

    def after_read(*args, **kwargs):
        frame = original(*args, **kwargs)
        assert json.loads(frame)["request_id"] == kwargs["cli_id"]
        if action == "extra_frame":
            return frame + frame
        if action == "wrong_id":
            return frame.replace(kwargs["cli_id"].encode(), b"0"*36)
        with g.state.transaction(g.owner, write=True) as tx:
            revoke_membership(tx, g.principal)
        return frame

    monkeypatch.setattr(LocalRuntime, "source_batch", after_read)
    monkeypatch.setattr(cli, "current_local_principal", lambda: g.principal)
    status = cli.main(["source-batch", "--registry", str(runtime.registry_path), "--project", PROJECT,
        "--snapshot", g.snapshot.snapshot_id, "--semantic-module", str(lib),
        "--semantic-sha256", digest, "--refs", json.dumps(batch_refs(g))])
    out = capsys.readouterr().out
    assert status == 2 and "error" in json.loads(out) and "Caller" not in out


@native
@pytest.mark.parametrize("installed", [{"big.bin": b"q" * (640 * 1024)}], indirect=True)
def test_batch_mcp_total_limit_counts_raw_bytes(installed):
    g, _, _ = installed
    refs = batch_refs(g)
    big = next(v for v in refs if v["relative_path"] == "big.bin")
    assert write(installed, sdk(installed, tool=BATCH, refs=[big]))["result"]["source_batch"]["total_bytes"] == 640 * 1024
    assert write(installed, sdk(installed, tool=BATCH, refs=refs))["error"]["code"] == "SEMANTIC_LIMIT_EXCEEDED"


@native
def test_cli_then_mcp_open_one_verified_session_each(installed, monkeypatch, capsys):
    g, runtime, (lib, digest, cache) = installed
    sessions, reads = [], []
    original = posix._PosixSnapshotSession.read_source
    enter = posix._PosixSnapshotSession.__enter__

    def record(session):
        sessions.append(session)
        return enter(session)

    def read(session, ref):
        reads.append(ref)
        return original(session, ref)

    monkeypatch.setattr(posix._PosixSnapshotSession, "__enter__", record)
    monkeypatch.setattr(posix._PosixSnapshotSession, "read_source", read)
    monkeypatch.setattr(cli, "current_local_principal", lambda: g.principal)
    args = ["semantic-query", "--registry", str(runtime.registry_path), "--project", PROJECT,
            "--snapshot", g.snapshot.snapshot_id, "--semantic-module", str(lib),
            "--semantic-sha256", digest, "--semantic-cache", str(cache),
            "--query", "references", "--name", "Target", "--path", "base/CommonModules/Callee/Ext/Module.bsl"]
    status = cli.main(args)
    out, err = capsys.readouterr()
    assert status == 0, err
    first = json.loads(out)["result"]["semantic"]
    assert first["scanned"] == 2 and first["reused"] == 0
    assert first["rows"][0]["path"] == "base/" + MODULE
    assert len(sessions) == 1 and len(reads) == 2
    frame = sdk(installed, query="references", path=args[-1], name="Target")
    second = write(installed, frame)["result"]["semantic"]
    assert second == first | {"scanned": 0, "reused": 2}
    assert len(sessions) == 2 and len(reads) == 2
    assert all(s._phase == "closed" and not s._buffers for s in sessions)
    assert len(list(cache.glob("*.rgs"))) == 1


@native
@pytest.mark.parametrize("warm", [False, True])
def test_membership_revoked_on_exit_blocks_disclosure(installed, monkeypatch, warm):
    g, _, (_, _, cache) = installed
    if warm:
        assert write(installed, sdk(installed))["result"]["semantic"]["scanned"] == 2
    old = {p: p.read_bytes() for p in cache.glob("*.rgs")}
    original = posix._PosixSnapshotSession.__exit__

    def revoked(session, *exc):
        with g.state.transaction(g.owner, write=True) as tx:
            revoke_membership(tx, g.principal)
        return original(session, *exc)

    monkeypatch.setattr(posix._PosixSnapshotSession, "__exit__", revoked)
    frame = sdk(installed)
    assert "error" in write(installed, frame)
    assert "Caller" not in json.dumps(frame)
    assert {p: p.read_bytes() for p in cache.glob("*.rgs")} == old


@native
def test_pin_and_content_are_checked_on_warm_cache(installed):
    g, runtime, (lib, digest, cache) = installed
    assert write(installed, sdk(installed))["result"]["semantic"]["scanned"] == 2
    path, = cache.glob("*.rgs")
    old = path.read_bytes()
    bad = g, runtime, (lib, "0" * 64, cache)
    assert write(bad, sdk(bad))["error"]["code"] == "SEMANTIC_MODULE_UNAVAILABLE"
    invalid = g, runtime, (lib, digest, g.root)
    assert write(invalid, sdk(invalid))["error"]["code"] == "SEMANTIC_CACHE_UNAVAILABLE"
    (g.path / "sources" / "base" / MODULE).write_bytes(b"x" * len(g.contents[MODULE]))
    assert "error" in write(installed, sdk(installed))
    assert path.read_bytes() == old


@native
@pytest.mark.parametrize("damage", ["scope", "project", "content", "error_flag", "revocation"])
@pytest.mark.parametrize("tool", [TOOL, BATCH])
def test_mcp_guards_both_sdk_representations(installed, damage, tool):
    g, _, _ = installed
    reply = (sdk(installed, query="definitions", name="Target") if tool == TOOL else
             sdk(installed, tool=BATCH, refs=batch_refs(g)))
    result = reply["result"]
    assert result["structuredContent"]["result"]["semantic" if tool == TOOL else "source_batch"]
    if damage == "scope":
        del result["_meta"]
    elif damage == "project":
        result["_meta"]["rentgenOutputScope"]["project_id"] = "22222222-2222-4222-8222-222222222222"
    elif damage == "content":
        result["content"][0]["text"] = "{}"
    elif damage == "error_flag":
        result["isError"] = True
    else:
        with g.state.transaction(g.owner, write=True) as tx:
            revoke_membership(tx, g.principal)
    value = write(installed, reply)
    assert "error" in value and "Callee" not in json.dumps(value)


@native
def test_bad_selection_and_cancellation_leave_no_image(installed):
    g, runtime, (_, _, cache) = installed
    for args in [dict(name="extraneous"), dict(query="references", name="Target"),
                 dict(query="module", path="../Module.bsl"), dict(offset=1)]:
        assert write(installed, sdk(installed, **args))["error"]["code"] == "INVALID_QUERY_OPTIONS"
    with pytest.raises(CoreError, match="cancelled"):
        runtime.semantic_query(runtime.state_context(g.principal, PROJECT),
            g.snapshot.snapshot_id, installed[2], ARGS, cancelled=lambda: True)
    assert not list(cache.glob("*.rgs"))
