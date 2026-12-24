"""The native reader is an explicit local choice. It never changes the stored draft format."""
import base64
from dataclasses import replace
import json
import os
from pathlib import Path
import sqlite3
import subprocess
import sys
from types import SimpleNamespace
from uuid import uuid4

import pytest

from project_access_test_support import revoke_membership
from rentgen_core import _posix_snapshot_session as posix, _sqlite, cli, local, resolver, stdio_mcp as mcp
from rentgen_core.errors import CoreError
from rentgen_core.sources import SnapshotReadLimits
from test_posix_snapshot_session import make_generation, PROJECT, MODULE
from test_semantic_core import installed, native, private_launcher

READ = "rentgen_source_read"
LIST = "rentgen_source_list"
START = "rentgen_draft_start"
EDIT = "rentgen_draft_edit"


def linux_fixture(monkeypatch):
    monkeypatch.setattr(resolver, "sys", SimpleNamespace(platform="linux"))


def invoke(installed, tmp_path, launcher, command, options=(), *, denied=None):
    g, runtime, _ = installed
    call = [sys.executable, "-I", "-B", "-X", "utf8", launcher, *command,
            "--registry", runtime.registry_path, "--project", PROJECT, "--snapshot", g.snapshot.snapshot_id,
            *options]
    result = subprocess.run(call, cwd=tmp_path, capture_output=True, timeout=60)
    reply = json.loads(result.stdout)
    assert not result.stderr and result.returncode == (2 if denied else 0), reply.get("error")
    if denied:
        assert reply["error"]["code"] == denied and "result" not in reply
        assert base64.b64encode(g.contents[MODULE]) not in result.stdout
        return None
    return reply["result"]


@native
def test_pinned_cli_preserves_source_listing_bytes_and_access(installed, tmp_path):
    g, _, (lib, digest, _) = installed
    runner = private_launcher(tmp_path)
    pins = ["--semantic-module", lib, "--semantic-sha256", digest]
    calls = [["source-list", "--kind", "module"],
             ["source-read", "--layer", "base", "--path", MODULE, "--base64"]]
    for command in calls:
        old = invoke(installed, tmp_path, runner, command)
        assert invoke(installed, tmp_path, runner, command, pins) == old
    assert base64.b64decode(old["data"], validate=True) == g.contents[MODULE]
    for bad in [pins[:2], pins[2:], pins + pins[:2]]:
        invoke(installed, tmp_path, runner, calls[1], bad, denied="INVALID_ARGUMENT")
    wrong = pins[:-1] + ["0" * 64]
    invoke(installed, tmp_path, runner, calls[0], wrong, denied="SEMANTIC_MODULE_UNAVAILABLE")
    with g.state.transaction(g.owner, write=True) as tx:
        revoke_membership(tx, g.principal)
    invoke(installed, tmp_path, runner, calls[1], wrong, denied="PROJECT_FORBIDDEN")


@native
@pytest.mark.parametrize("installed", [{f"T/{i}.xml": bytes([65 + i]) * 8192 for i in range(16)}], indirect=True)
def test_retention_changes_only_the_lifetime_of_verified_source_bytes(installed, monkeypatch):
    linux_fixture(monkeypatch)
    g, runtime, config = installed
    pinned = replace(runtime, snapshot_core=config[:2], graph_reader_factory=g.options["graph_reader_factory"])
    enter = posix._PosixSnapshotSession.__enter__
    sessions = []

    def trace(self):
        active = enter(self)
        assert self._used == g.copied
        assert self._observe is not None and self._expected is None
        expected = 2 + len(g.contents) + len(self._document["derived_inputs"])
        assert self._stamps.file_count() == self._file_count == expected
        assert len(self._stamps) == expected + len(self._directories)
        assert "entries" not in self._document["source"]
        assert active.manifest_bytes() == g.manifest
        assert len(active.entries()) == len(g.contents)
        assert active.layer_roots() == {"base": "."}
        assert active.retained_layers() == (("base", "base", "unknown", "."),)
        sessions.append((self, {key.relative_path for key in self._buffers}, self._source_bytes))
        return active

    monkeypatch.setattr(posix._PosixSnapshotSession, "__enter__", trace)
    sources = pinned.resolve(g.principal, PROJECT, g.snapshot.snapshot_id).sources
    assert sessions[-1][1:] == (set(), 0)
    ref = sources.resolve("base", MODULE)
    assert sessions[-1][1:] == (set(), 0)
    assert sources.read_source(ref) == g.contents[MODULE]
    assert sessions[-1][1:] == ({MODULE}, len(g.contents[MODULE]))
    assert sources.read_path("base", MODULE) == (ref, g.contents[MODULE])
    assert sessions[-1][1:] == ({MODULE}, len(g.contents[MODULE]))
    with sources.read_session(limits=SnapshotReadLimits(), purpose="proposal-source", source_ref=ref) as session:
        assert session.read_source(ref) == g.contents[MODULE]
        assert sessions[-1][1:] == ({MODULE}, len(g.contents[MODULE]))
    with sources.read_session(limits=SnapshotReadLimits(), purpose="metadata-navigation") as session:
        assert {item.ref.relative_path: session.read_source(item.ref) for item in session.entries()} == g.contents
        assert sessions[-1][1:] == (set(g.contents), sum(map(len, g.contents.values())))
    assert all(not session._buffers and session._retain_source is None for session, _, _ in sessions)
    assert all(not s._stamps and s._inventory_dirs is None and s._expected is None for s, _, _ in sessions)
    with pytest.raises(CoreError) as error:
        sources.read_path("other", MODULE)
    assert error.value.code == "SOURCE_NOT_FOUND"
    assert sessions[-1][1:] == (set(), 0)
    # A peer outside the request must still be checked, even after the requested file.
    (g.path / "sources/base/T/9.xml").write_bytes(b"!" * 8192)
    with pytest.raises(CoreError) as error:
        sources.read_path("base", MODULE)
    assert error.value.code == "SNAPSHOT_CORRUPT"
    assert sources._busy is False


@native
@pytest.mark.parametrize("edit", ["same_size", "empty_directory", "missing_file", "unexpected_file"])
def test_final_inventory_rejects_changed_peer_and_releases_native_table(installed, monkeypatch, edit):
    linux_fixture(monkeypatch)
    g, runtime, config = installed
    pinned = replace(runtime, snapshot_core=config[:2], graph_reader_factory=g.options["graph_reader_factory"])
    sources = pinned.resolve(g.principal, PROJECT, g.snapshot.snapshot_id).sources
    with pytest.raises(CoreError) as error:
        with sources.read_session(limits=SnapshotReadLimits(), purpose="metadata-navigation") as session:
            assert len(session._stamps) and session._observe is not None
            if edit == "same_size":
                peer = g.path / "sources/base/data.xml"
                peer.write_bytes(b"!" * len(g.contents["data.xml"]))
                # Make the stamp change independent of filesystem time resolution.
                old = peer.stat()
                os.utime(peer, ns=(old.st_atime_ns, old.st_mtime_ns + 2_000_000_000))
            elif edit == "missing_file":
                (g.path / "sources/base/data.xml").unlink()
            elif edit == "unexpected_file":
                (g.path / "sources/base/not-listed.xml").write_bytes(b"<text/>")
            else:
                optional = g.path / "build-work"
                if optional.exists():
                    optional.rmdir()
                else:
                    optional.mkdir(mode=0o700)
    assert error.value.code == "SNAPSHOT_CORRUPT"
    assert not session._stamps and session._observe is None and session._inventory_dirs is None
    assert not session._buffers and not sources._busy


@native
def test_sdk_uses_one_read_connection_per_verified_session_and_closes_it(installed, monkeypatch):
    g, runtime, config = installed
    linux_fixture(monkeypatch)
    dbs, sessions = [], []
    connect = sqlite3.connect
    enter = posix._PosixSnapshotSession.__enter__

    def trace(path, *args, **kwargs):
        db = connect(path, *args, **kwargs)
        if str(path).startswith(g.state.path.as_uri() + "?"):
            statements = []
            db.set_trace_callback(statements.append)
            dbs.append((db, statements))
        return db

    def note(self):
        active = enter(self)
        expected = (1 if sessions else 0) if self._checkpoints is not None else len(g.contents)
        assert len(self._buffers) == expected
        sessions.append(self._checkpoints)
        return active

    monkeypatch.setattr(sqlite3, "connect", trace)
    monkeypatch.setattr(posix._PosixSnapshotSession, "__enter__", note)
    scope = mcp.McpScope(PROJECT, [READ], config[:2] + (None,), native_snapshot_reads=True)
    args = dict(project_id=PROJECT, snapshot_id=g.snapshot.snapshot_id, layer_id="base", relative_path=MODULE)
    reply = mcp._execute(runtime, g.principal, READ, args, scope=scope)
    assert not reply.isError, reply.structuredContent.get("error")
    raw = reply.structuredContent["result"]
    assert base64.b64decode(raw["data"], validate=True) == g.contents[MODULE]
    assert len(sessions) == 2 and sessions[0] is not sessions[1] and all(sessions)
    used = [events for _, events in dbs if events.count("BEGIN") > 1]
    assert len(used) == 2
    for events in used:
        count = events.count("BEGIN")
        assert count > len(g.contents) and count == events.count("COMMIT")
        assert sum(" FROM snapshots WHERE " in sql for sql in events) == count
        assert sum(" FROM membership_permissions " in sql for sql in events) >= count
        assert events.count("PRAGMA query_only=ON") == 1
    for db, _ in dbs:
        with pytest.raises(sqlite3.ProgrammingError):
            db.execute("SELECT 1")
    sessions.clear()
    old = mcp._execute(runtime, g.principal, READ, args, scope=mcp.McpScope(PROJECT, [READ]))
    assert not old.isError and old.structuredContent["result"] == raw and sessions == [None, None]


@native
@pytest.mark.parametrize("mode", ["revoke", "replace", "close"])
def test_disclosure_waits_for_recheck_and_reader_close(installed, monkeypatch, mode):
    linux_fixture(monkeypatch)
    g, runtime, config = installed
    pinned = replace(runtime, snapshot_core=config[:2], graph_reader_factory=g.options["graph_reader_factory"])
    ctx = pinned.resolve(g.principal, PROJECT, g.snapshot.snapshot_id)
    original = posix._PosixSnapshotSession._entry
    close = _sqlite.close_checkpoints
    readers = []

    def changed(self, ref):
        answer = original(self, ref)
        assert not readers and self._checkpoints is not None
        readers.append(self._checkpoints)
        if mode == "revoke":
            with g.state.transaction(g.owner, write=True) as tx:
                revoke_membership(tx, g.principal)
        elif mode == "replace":
            with _sqlite.transaction(g.state.path, write=True) as tx:
                tx.execute("UPDATE snapshots SET graph_hash=?", ("e" * 64,))
        return answer

    def finish(reader):
        close(reader)
        if mode == "close":
            raise CoreError("STATE_UNAVAILABLE", "Simulated close error")

    monkeypatch.setattr(_sqlite, "close_checkpoints", finish)
    monkeypatch.setattr(posix._PosixSnapshotSession, "_entry", changed)
    with pytest.raises(CoreError) as err:
        ctx.sources.read_path("base", MODULE)
    assert err.value.code == {"revoke":"PROJECT_FORBIDDEN", "replace":"SNAPSHOT_CORRUPT",
                              "close":"STATE_UNAVAILABLE"}[mode]
    assert len(readers) == 1 and ctx.sources._busy is False
    with pytest.raises(CoreError):
        readers[0].checkout(g.state.path, lambda *_: pytest.fail("closed reader reopened"))


@native
def test_legacy_module_and_other_platform_keep_their_reader(installed, monkeypatch):
    g, runtime, config = installed
    pinned = replace(runtime, snapshot_core=config[:2], graph_reader_factory=g.options["graph_reader_factory"])
    monkeypatch.setattr(local, "_semantic_module", lambda *_: SimpleNamespace(ABI=1))
    linux_fixture(monkeypatch)
    ctx = pinned.resolve(g.principal, PROJECT, g.snapshot.snapshot_id)
    assert ctx.sources._checkpoint_reader is None
    assert ctx.sources.read_path("base", MODULE)[1] == g.contents[MODULE]
    monkeypatch.setattr(resolver, "sys", SimpleNamespace(platform="win32"))
    monkeypatch.setattr(local, "_semantic_module", lambda *_: pytest.fail("platform not admitted"))
    with pytest.raises(CoreError) as caught:
        pinned.resolve(g.principal, PROJECT, g.snapshot.snapshot_id)
    assert caught.value.code == "CAPABILITY_UNAVAILABLE"


def test_native_snapshot_scope_is_local_explicit_and_project_bound(tmp_path):
    module = (tmp_path / "_rentgen_semantic.so", "0" * 64, None)
    for project, tools, pin, enabled in [
        (None, [READ], module, True), (PROJECT, None, module, True),
        (PROJECT, [LIST], None, True), (PROJECT, [READ], module, 1),
        (PROJECT, ["rentgen_draft_history"], module, True), (PROJECT, [LIST], module, False),
        (PROJECT, [LIST], (Path("relative"), "0" * 64, None), True),
    ]:
        with pytest.raises(ValueError):
            mcp.McpScope(project, tools, pin, native_snapshot_reads=enabled)
    scope = mcp.McpScope(PROJECT, [LIST], module, native_snapshot_reads=True)
    assert scope.allowed_tools == {LIST}
    args = dict(project_id=PROJECT, snapshot_id="c" * 64)
    for field in ["semantic_module", "semantic_sha256", "native_snapshot_reads", "snapshot_core"]:
        with pytest.raises(CoreError):
            mcp.validate_arguments(LIST, args | {field: "not-a-local-setting"}, scope=scope)
    with pytest.raises(CoreError):
        scope.require_tool(READ)


@native
def test_cli_and_sdk_use_the_same_retained_revision_without_live_writes(installed, tmp_path):
    import asyncio

    from mcp import ClientSession, StdioServerParameters
    from mcp.client.stdio import stdio_client
    from project_access_test_support import grant_membership

    g, runtime, (lib, digest, _) = installed
    with g.state.transaction(g.owner, write=True) as tx:
        grant_membership(tx, g.principal, {"project:read", "source:edit"})
    original_head = runtime.head(g.principal, PROJECT)
    pin = dict(project_id=PROJECT, snapshot_id=g.snapshot.snapshot_id)
    pins = ["--semantic-module", str(lib), "--semantic-sha256", digest]
    runner = private_launcher(tmp_path)
    server = private_launcher(tmp_path, server=True)
    tools = [READ, LIST, START, EDIT, "rentgen_proposal_create", "rentgen_draft_save"]
    options = [a for name in tools for a in ("--allow-tool", name)]
    cmd = StdioServerParameters(command=sys.executable, args=[
        "-I", "-B", "-X", "utf8", str(server), "--registry", str(runtime.registry_path),
        "--project", PROJECT, *options, *pins, "--native-snapshot-reads",
    ], cwd=str(tmp_path))

    async def exercise():
        async with asyncio.timeout(90), stdio_client(cmd) as (source, sink), ClientSession(source, sink) as session:
            await session.initialize()
            assert {t.name for t in (await session.list_tools()).tools} == set(tools)

            async def call(name, **extra):
                answer = await session.call_tool(name, pin | extra)
                assert not answer.isError, answer.structuredContent.get("error")
                return answer.structuredContent["result"]

            listing = await call(LIST, kind="module")
            read = await call(READ, layer_id="base", relative_path=MODULE)
            assert read["ref"] in [row["ref"] for row in listing["entries"]]
            assert read == invoke(installed, tmp_path, runner,
                                  ["source-read", "--layer", "base", "--path", MODULE, "--base64"], pins)
            draft = str(uuid4())
            started = await call(START, draft_id=draft, operation_id=str(uuid4()),
                                 title="Shared draft", source_ref=read["ref"])
            assert started["draft"]["revision"] == 1
            edits = [dict(old_text="Callee.Target();", new_text="Callee.First();")]
            op = str(uuid4())
            edited = await call(EDIT, draft_id=draft, operation_id=op, expected_revision=1, edits=edits)
            assert edited["draft"]["revision"] == 2
            assert await call(EDIT, draft_id=draft, operation_id=op, expected_revision=1, edits=edits) == edited
            replacement = g.contents[MODULE].replace(b"Target()", b"Second()")
            proposal = await call("rentgen_proposal_create", source_ref=read["ref"],
                                  replacement_base64=base64.b64encode(replacement).decode("ascii"))
            saved = await call("rentgen_draft_save", draft_id=str(uuid4()), operation_id=str(uuid4()),
                               title="Separate save", expected_revision=0, proposal=proposal["proposal"])
            assert saved["draft"]["revision"] == 1
            return draft, read["ref"], proposal["proposal"]

    draft, ref, proposal = asyncio.run(exercise())
    edits = tmp_path / "edits.json"
    edits.write_text(json.dumps([dict(old_text="First()", new_text="Third()")]), encoding="utf-8")
    cmd_edit = ["draft-edit", "--draft-id", draft, "--operation-id", str(uuid4()),
                "--expected-revision", "2", "--edits-json", edits]
    invoke(installed, tmp_path, runner, cmd_edit, pins[:-1] + ["0" * 64], denied="SEMANTIC_MODULE_UNAVAILABLE")
    assert invoke(installed, tmp_path, runner, cmd_edit, pins)["revision"] == 3
    src = tmp_path / "source-ref.json"
    src.write_text(json.dumps(ref), encoding="utf-8")
    raw = tmp_path / "proposal.json"
    raw.write_text(json.dumps(proposal), encoding="utf-8")
    for command, flags in [("draft-start", ["--source-ref-json", src]),
                           ("draft-save", ["--expected-revision", "0", "--proposal-json", raw])]:
        result = invoke(installed, tmp_path, runner, [command, "--draft-id", str(uuid4()),
                        "--operation-id", str(uuid4()), "--title", "Saved from CLI", *flags], pins)
        assert result["revision"] == 1
    assert runtime.head(g.principal, PROJECT) == original_head
    assert not runtime.state_context(g.principal, PROJECT).source_root.exists()
    fresh = invoke(installed, tmp_path, runner, ["source-read", "--layer", "base", "--path", MODULE, "--base64"])
    assert fresh["ref"] == ref and base64.b64decode(fresh["data"], validate=True) == g.contents[MODULE]
