"""The native reader is an explicit local choice. It never changes the stored draft format."""
import base64
from copy import deepcopy
from dataclasses import replace
import io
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
from rentgen_core.manifests import sha256
from rentgen_core.registry import ProjectRegistry
from rentgen_core.sources import SnapshotReadLimits, SourceEntry, SourcePage, SourceRef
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
    saved = tmp_path / "ref.json"
    saved.write_text(json.dumps(old["ref"]), encoding="utf-8")
    by_ref = ["source-read", "--source-ref-json", saved, "--base64"]
    assert invoke(installed, tmp_path, runner, by_ref, pins) == old
    saved.write_text(json.dumps(dict(old["ref"], raw_sha256="0" * 64)), encoding="utf-8")
    invoke(installed, tmp_path, runner, by_ref, pins, denied="SOURCE_REF_MISMATCH")
    invoke(installed, tmp_path, runner, ["source-read", "--layer", "base", "--path", "absent.bsl",
                                        "--base64"], pins, denied="SOURCE_NOT_FOUND")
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
@pytest.mark.parametrize("tool", [READ, LIST])
def test_sdk_uses_one_read_connection_per_verified_session_and_closes_it(installed, monkeypatch, tool):
    g, runtime, config = installed
    linux_fixture(monkeypatch)
    dbs, sessions, closed = [], [], []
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
        expected = {MODULE} if tool == READ else set()
        assert {r.relative_path for r in self._buffers} == (
            expected if self._checkpoints is not None else set(g.contents))
        assert self._used == g.copied
        sessions.append(self._checkpoints)
        closed.append(self)
        return active

    monkeypatch.setattr(sqlite3, "connect", trace)
    monkeypatch.setattr(posix._PosixSnapshotSession, "__enter__", note)
    scope = mcp.McpScope(PROJECT, [tool], config[:2] + (None,), native_snapshot_reads=True)
    args = dict(project_id=PROJECT, snapshot_id=g.snapshot.snapshot_id)
    if tool == READ:
        args.update(layer_id="base", relative_path=MODULE)
    else:
        args.update(limit=1)
    reply = mcp._execute(runtime, g.principal, tool, args, scope=scope)
    assert not reply.isError, reply.structuredContent.get("error")
    raw = reply.structuredContent["result"]
    if tool == READ:
        assert base64.b64decode(raw["data"], validate=True) == g.contents[MODULE]
    else:
        assert len(raw["entries"]) == 1 and raw["next_cursor"]
    assert len(sessions) == 1 and all(sessions)
    assert not closed[0]._buffers and not closed[0]._stamps
    summary = closed[0].validation_summary
    assert summary["verified_source_files"] == len(g.contents)
    assert summary["inventory_checks"] == "entry_postcopy_exit"
    used = [events for _, events in dbs if events.count("BEGIN") > 1]
    assert len(used) == 1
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
    old = mcp._execute(runtime, g.principal, tool, args, scope=mcp.McpScope(PROJECT, [tool]))
    assert not old.isError and old.structuredContent["result"] == raw and sessions == [None]


@pytest.fixture
def plain_sources(tmp_path, make_generation, monkeypatch, request):
    if sys.platform != "linux":
        pytest.skip("Linux plain source requests")
    monkeypatch.delenv("RENTGEN_SEMANTIC_MODULE", raising=False)
    monkeypatch.setattr(local, "_semantic_module", lambda *_: pytest.fail("Unexpected native loader"))
    damage = getattr(request, "param", None)
    g = make_generation(graph_damage="schema" if damage == "schema" else None)
    registry = ProjectRegistry.create(tmp_path / "registry.sqlite3")
    with _sqlite.transaction(registry.path, write=True) as db:
        db.execute("INSERT INTO projects VALUES (?,?,?,?)",
                   (PROJECT, str(tmp_path / "absent-live"), str(g.root), "Retained fixture"))
    if damage in {"peer", "graph"}:
        leaf = g.path / ("sources/base/data.xml" if damage == "peer" else "graph.sqlite3")
        raw = leaf.read_bytes()
        leaf.write_bytes(bytes([raw[0] ^ 1]) + raw[1:])
    runtime = local.LocalRuntime(registry.path, graph_reader_factory=g.options["graph_reader_factory"])
    ref = SourceRef(g.snapshot, "base", MODULE, sha256(g.contents[MODULE]))
    return g, runtime, ref


def _plain_query(route, ref):
    return {"list": dict(page=dict(query="Caller", kind="module", layer="base", limit=1)),
            "path": dict(layer="base", path=MODULE), "ref": dict(ref=ref)}[route]


@pytest.mark.parametrize("route", ["list", "path", "ref"])
@pytest.mark.parametrize("pinned", [False, True], ids=["head", "pinned"])
def test_plain_source_request_copies_each_artifact_once(plain_sources, monkeypatch, route, pinned):
    g, runtime, ref = plain_sources
    copy = posix._PosixSnapshotSession._copy
    passes = {}

    def observed(session, relative, *args, **options):
        assert session._checkpoints is None
        passes.setdefault(session, []).append(relative)
        return copy(session, relative, *args, **options)

    monkeypatch.setattr(posix._PosixSnapshotSession, "_copy", observed)
    snapshot = g.snapshot.snapshot_id if pinned else None
    result = runtime._source_request(g.principal, PROJECT, snapshot, **_plain_query(route, ref))
    if route == "list":
        assert result == SourcePage((SourceEntry(ref, len(g.contents[MODULE]), "utf-8"),), None)
    else:
        assert result == (ref, g.contents[MODULE])
    (session, paths), = passes.items()
    expected = ["manifest.json", "inputs/callgraph.ndjson", "inputs/scanner-coverage.json", "graph.sqlite3"]
    assert sorted(paths) == sorted(expected + ["sources/base/" + p for p in g.contents])
    assert session._phase == "closed" and not session._buffers
    assert session.validation_summary["verified_total_bytes"] == g.copied


@pytest.mark.parametrize("plain_sources", ["peer", "graph", "schema"], indirect=True)
def test_plain_source_request_verifies_excluded_peer_and_graph(plain_sources):
    # The schema variant has a valid graph hash and a missing required table.
    g, runtime, ref = plain_sources
    for route in ("list", "path", "ref"):
        with pytest.raises(CoreError) as caught:
            runtime._source_request(g.principal, PROJECT, None, **_plain_query(route, ref))
        assert caught.value.code == "SNAPSHOT_CORRUPT"


def _change_catalog_row(g):
    # Only the publication timestamp changes in this disposable catalog.
    with _sqlite.transaction(g.state.path, write=True) as db:
        db.execute("UPDATE snapshots SET published_at=? WHERE project_id=? AND snapshot_id=?",
                   ("2001-01-01T00:00:00+00:00", PROJECT, g.snapshot.snapshot_id))


@pytest.mark.parametrize("phase", ["before_entry", "active"])
def test_plain_source_request_binds_the_initial_catalog_row(plain_sources, monkeypatch, phase):
    g, runtime, ref = plain_sources
    enter = posix._PosixSnapshotSession.__enter__
    sessions = []

    def changed(session):
        sessions.append(session)
        if phase == "before_entry":
            _change_catalog_row(g)
        active = enter(session)
        if phase == "active":
            _change_catalog_row(g)
        return active

    monkeypatch.setattr(posix._PosixSnapshotSession, "__enter__", changed)
    with pytest.raises(CoreError) as caught:
        runtime._source_request(g.principal, PROJECT, None, ref=ref)
    assert caught.value.code == "SNAPSHOT_CORRUPT"
    session, = sessions
    assert session._phase == "closed" and not session._buffers
    assert session._used == (0 if phase == "before_entry" else g.copied)


@pytest.mark.parametrize("route", ["list", "path", "ref"])
@pytest.mark.parametrize("change,code", [
    ("cancel", "OPERATION_INTERRUPTED"), ("registration", "SOURCE_REF_MISMATCH"),
    ("catalog", "SOURCE_REF_MISMATCH"), ("revoke", "PROJECT_FORBIDDEN"),
])
def test_plain_source_request_checks_after_successful_close(plain_sources, monkeypatch, route, change, code):
    g, runtime, ref = plain_sources
    finish = posix._PosixSnapshotSession.__exit__
    closed = []

    def after(session, kind, value, traceback):
        result = finish(session, kind, value, traceback)
        assert kind is None and session._phase == "closed" and not session._buffers
        assert session.validation_summary["verified_total_bytes"] == g.copied
        closed.append(session)
        if change == "registration":
            with _sqlite.transaction(runtime.registry_path, write=True) as db:
                db.execute("UPDATE projects SET display_name='other' WHERE project_id=?", (PROJECT,))
        elif change == "catalog":
            _change_catalog_row(g)
        elif change == "revoke":
            with g.state.transaction(g.owner, write=True) as tx:
                revoke_membership(tx, g.principal)
        return result

    def cancelled():
        return change == "cancel" and bool(closed)

    monkeypatch.setattr(posix._PosixSnapshotSession, "__exit__", after)
    if route == "ref":
        with pytest.raises(CoreError) as caught:
            runtime._source_request(g.principal, PROJECT, None, ref=ref, cancelled=cancelled)
        assert caught.value.code == code
    else:
        tool = LIST if route == "list" else READ
        args = dict(project_id=PROJECT, snapshot_id=g.snapshot.snapshot_id)
        if tool == LIST:
            args.update(_plain_query(route, ref)["page"])
        else:
            args.update(layer_id="base", relative_path=MODULE)
        reply = mcp._execute(runtime, g.principal, tool, args, scope=mcp.McpScope(PROJECT, [tool]),
                             cancelled=cancelled)
        assert reply.isError and reply.structuredContent["error"]["code"] == code
        assert "result" not in reply.structuredContent
        text = reply.content[0].text
        assert json.loads(text) == reply.structuredContent
        assert MODULE not in text and base64.b64encode(g.contents[MODULE]).decode() not in text
    assert len(closed) == 1


@native
@pytest.mark.parametrize("route,mode", [
    (route, mode) for route in ("context", "cli", "sdk") for mode in ("revoke", "replace", "close", "peer")
] + [("sdk", "cancel"), ("sdk", "late_revoke"), ("cli", "registry")])
def test_disclosure_waits_for_recheck_and_reader_close(installed, monkeypatch, tmp_path, route, mode):
    linux_fixture(monkeypatch)
    g, runtime, config = installed
    pinned = replace(runtime, snapshot_core=config[:2], graph_reader_factory=g.options["graph_reader_factory"])
    if route == "context":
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
        elif mode == "peer":
            (g.path / "sources/base/data.xml").unlink()
        return answer

    def finish(reader):
        close(reader)
        if mode == "close":
            raise CoreError("STATE_UNAVAILABLE", "Simulated close error")
        if mode == "late_revoke":
            with g.state.transaction(g.owner, write=True) as tx:
                revoke_membership(tx, g.principal)
        if mode == "registry":
            with _sqlite.transaction(runtime.registry_path, write=True) as tx:
                tx.execute("UPDATE projects SET display_name='other' WHERE project_id=?", (PROJECT,))

    monkeypatch.setattr(_sqlite, "close_checkpoints", finish)
    monkeypatch.setattr(posix._PosixSnapshotSession, "_entry", changed)
    expected = {"revoke": "PROJECT_FORBIDDEN", "replace": "SNAPSHOT_CORRUPT", "close": "STATE_UNAVAILABLE",
                "cancel": "OPERATION_INTERRUPTED", "peer": "SNAPSHOT_CORRUPT", "late_revoke": "PROJECT_FORBIDDEN",
                "registry": "SOURCE_REF_MISMATCH"}[mode]
    if route == "sdk":
        scope = mcp.McpScope(PROJECT, [READ], config[:2] + (None,), native_snapshot_reads=True)
        args = dict(project_id=PROJECT, snapshot_id=g.snapshot.snapshot_id, layer_id="base", relative_path=MODULE)
        reply = mcp._execute(runtime, g.principal, READ, args, scope=scope,
                             cancelled=lambda: mode == "cancel" and bool(readers))
        assert reply.isError and reply.structuredContent["error"]["code"] == expected
        assert "result" not in reply.structuredContent
        assert base64.b64encode(g.contents[MODULE]).decode() not in reply.content[0].text
    elif route == "cli":
        output = tmp_path / "must-not-exist.bsl"
        args = SimpleNamespace(command="source-read", snapshot=g.snapshot.snapshot_id, project=PROJECT,
                               source_ref_json=None, layer="base", path=MODULE, base64=False, output=output)
        with pytest.raises(CoreError) as err:
            cli._snapshot_command(args, pinned, g.principal)
        assert err.value.code == expected and not output.exists()
    else:
        with pytest.raises(CoreError) as err:
            ctx.sources.read_path("base", MODULE)
        assert err.value.code == expected and ctx.sources._busy is False
    assert len(readers) == 1
    with pytest.raises(CoreError):
        readers[0].checkout(g.state.path, lambda *_: pytest.fail("closed reader reopened"))


@native
@pytest.mark.parametrize("tool", [READ, LIST])
def test_serialized_native_sources_recheck_access_and_both_sdk_representations(installed, monkeypatch, tool):
    from mcp.types import JSONRPCResponse

    linux_fixture(monkeypatch)
    g, runtime, config = installed
    scope = mcp.McpScope(PROJECT, [tool], config[:2] + (None,), native_snapshot_reads=True)
    args = dict(project_id=PROJECT, snapshot_id=g.snapshot.snapshot_id)
    if tool == READ:
        args.update(layer_id="base", relative_path=MODULE)
    reply = mcp._execute(runtime, g.principal, tool, args, scope=scope, protocol_request_id=41)
    assert not reply.isError
    frame = JSONRPCResponse(jsonrpc="2.0", id=41, result=reply.model_dump(
        mode="json", by_alias=True, exclude_none=True)).model_dump(mode="json", by_alias=True, exclude_none=True)
    assert frame["result"]["_meta"]["rentgenOutputScope"]["family"] == "source"

    def deliver(wire, denied=None):
        output = io.BytesIO()
        writer = mcp._GuardedOutput(output, runtime, g.principal, scope=scope)
        writer._write(json.dumps(wire) + "\n")
        raw = output.getvalue()
        assert b"rentgenOutputScope" not in raw
        result = json.loads(raw)["result"]
        assert result["structuredContent"] == json.loads(result["content"][0]["text"])
        if denied:
            assert result["isError"] and result["structuredContent"]["error"]["code"] == denied
            assert "result" not in result["structuredContent"]
            assert base64.b64encode(g.contents[MODULE]) not in raw and MODULE.encode() not in raw
        else:
            assert result["structuredContent"] == reply.structuredContent

    deliver(frame)
    for fault in ("unmarked", "other_id", "text", "both", "binding"):
        broken = deepcopy(frame)
        body = broken["result"]
        if fault == "unmarked":
            del body["_meta"]
        elif fault == "other_id":
            broken["id"] += 1
        elif fault == "binding":
            body["_meta"]["rentgenOutputScope"]["binding"] = "0" * 64
        else:
            value = json.loads(body["content"][0]["text"])
            value["result"]["extra"] = 42
            body["content"][0]["text"] = json.dumps(value)
            if fault == "both":
                body["structuredContent"] = value
        deliver(broken, "PROJECT_ACCESS_UNAVAILABLE")
    with g.state.transaction(g.owner, write=True) as tx:
        revoke_membership(tx, g.principal)
    deliver(frame, "PROJECT_FORBIDDEN")


@native
@pytest.mark.parametrize("installed", [{"T/exact.bin": b"a" * 1024**2, "T/over.bin": b"b" * (1024**2 + 1)}],
                         indirect=True)
def test_single_session_keeps_the_mcp_source_byte_limit(installed, monkeypatch):
    linux_fixture(monkeypatch)
    g, runtime, config = installed
    scope = mcp.McpScope(PROJECT, [READ], config[:2] + (None,), native_snapshot_reads=True)
    for path in ("T/exact.bin", "T/over.bin"):
        args = dict(project_id=PROJECT, snapshot_id=g.snapshot.snapshot_id, layer_id="base", relative_path=path)
        reply = mcp._execute(runtime, g.principal, READ, args, scope=scope, protocol_request_id=73)
        if path.endswith("over.bin"):
            assert reply.isError and reply.structuredContent["error"]["code"] == "SOURCE_OUTPUT_LIMIT_EXCEEDED"
            assert "result" not in reply.structuredContent
            continue
        assert not reply.isError
        output = io.BytesIO()
        writer = mcp._GuardedOutput(output, runtime, g.principal, scope=scope)
        frame = dict(jsonrpc="2.0", id=73, result=reply.model_dump(mode="json", by_alias=True, exclude_none=True))
        writer._write(json.dumps(frame) + "\n")
        body = json.loads(output.getvalue())["result"]["structuredContent"]["result"]
        assert base64.b64decode(body["data"], validate=True) == g.contents[path]


@native
@pytest.mark.parametrize("tool", [READ, LIST])
def test_single_query_rejects_substitution_after_session_close(installed, monkeypatch, tool):
    from rentgen_core._posix_snapshot_facade import PosixSnapshotSources

    linux_fixture(monkeypatch)
    g, runtime, config = installed
    run = PosixSnapshotSources._run
    completed = []

    def substitute(self, *args, **kwargs):
        result = run(self, *args, **kwargs)
        assert not self._busy and result is not None
        completed.append(True)
        if tool == READ:
            return result[0], result[1] + b"extra"
        first = result.entries[0]
        other = replace(first.ref.snapshot, snapshot_id="1" * 64, manifest_hash="1" * 64)
        return replace(result, entries=(replace(first, ref=replace(first.ref, snapshot=other)),))

    monkeypatch.setattr(PosixSnapshotSources, "_run", substitute)
    scope = mcp.McpScope(PROJECT, [tool], config[:2] + (None,), native_snapshot_reads=True)
    args = dict(project_id=PROJECT, snapshot_id=g.snapshot.snapshot_id)
    if tool == READ:
        args.update(layer_id="base", relative_path=MODULE)
    reply = mcp._execute(runtime, g.principal, tool, args, scope=scope)
    assert completed == [True] and reply.isError and "result" not in reply.structuredContent
    assert reply.structuredContent["error"]["code"] == "SOURCE_REF_MISMATCH"


@native
def test_legacy_module_and_other_platform_keep_their_reader(installed, monkeypatch):
    g, runtime, config = installed
    pinned = replace(runtime, snapshot_core=config[:2], graph_reader_factory=g.options["graph_reader_factory"])
    monkeypatch.setattr(local, "_semantic_module", lambda *_: SimpleNamespace(ABI=1))
    linux_fixture(monkeypatch)
    ctx = pinned.resolve(g.principal, PROJECT, g.snapshot.snapshot_id)
    assert ctx.sources._checkpoint_reader is None
    assert ctx.sources.read_path("base", MODULE)[1] == g.contents[MODULE]
    assert pinned._source_request(g.principal, PROJECT, None, layer="base", path=MODULE)[1] == g.contents[MODULE]
    monkeypatch.setattr(resolver, "sys", SimpleNamespace(platform="win32"))
    monkeypatch.setattr(local, "_semantic_module", lambda *_: pytest.fail("platform not admitted"))
    with pytest.raises(CoreError) as caught:
        pinned.resolve(g.principal, PROJECT, g.snapshot.snapshot_id)
    assert caught.value.code == "CAPABILITY_UNAVAILABLE"
    with pytest.raises(CoreError) as caught:
        pinned._source_request(g.principal, PROJECT, None, layer="base", path=MODULE)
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
