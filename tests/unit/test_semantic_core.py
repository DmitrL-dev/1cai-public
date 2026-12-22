"""Real Rust, SDK, SQLite and owned retained fixtures. No installed platform claim."""

import asyncio
import hashlib
import io
import json
import os
from pathlib import Path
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
ARGS = dict(project_id=PROJECT, snapshot_id="a" * 64, query="summary")


@pytest.mark.parametrize("platform,enabled", [("linux", True), ("win32", True), ("darwin", False)])
def test_explicit_semantic_scope_only(tmp_path, monkeypatch, platform, enabled):
    monkeypatch.setattr(capabilities, "_platform", platform)
    assert capabilities.operation_supported(TOOL) is enabled
    assert TOOL not in mcp.McpScope().allowed_tools
    with pytest.raises(CoreError):
        mcp.validate_arguments(TOOL, ARGS)
    config = (tmp_path / "module", "f" * 64, tmp_path)
    for scope in [dict(project_id=PROJECT), dict(allowed_tools=[TOOL]),
                  dict(project_id=PROJECT, allowed_tools=[TOOL], semantic=None)]:
        with pytest.raises(ValueError):
            mcp.McpScope(**({"semantic": config} | scope))
    scope = mcp.McpScope(PROJECT, [TOOL], config)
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
def installed(tmp_path, monkeypatch, generation):
    # The same internal POSIX storage contract runs on Darwin. Public
    # operations there remain closed and are tested separately above.
    monkeypatch.setattr(capabilities, "_platform", "linux")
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


def sdk(installation, **extra):
    g, runtime, config = installation
    args = ARGS | {"snapshot_id": g.snapshot.snapshot_id} | extra
    reply = mcp._execute(runtime, g.principal, TOOL, args, scope=mcp.McpScope(PROJECT, [TOOL], config))
    return types.JSONRPCResponse(jsonrpc="2.0", id=41, result=reply.model_dump(
        by_alias=True, mode="json", exclude_none=True)).model_dump(by_alias=True, mode="json", exclude_none=True)


def write(installation, frame):
    g, runtime, _ = installation
    output = io.BytesIO()
    mcp._GuardedOutput(output, runtime, g.principal)._write(json.dumps(frame) + "\n")
    value = json.loads(output.getvalue())["result"]
    assert "rentgenOutputScope" not in value.get("_meta", {})
    return value["structuredContent"]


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
def test_mcp_guards_both_sdk_representations(installed, damage):
    g, _, _ = installed
    reply = sdk(installed, query="definitions", name="Target")
    result = reply["result"]
    assert result["structuredContent"]["result"]["semantic"]["rows"]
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
