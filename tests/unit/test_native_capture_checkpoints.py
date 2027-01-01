"""Native Linux capture. Probe real SQLite visibility and the close-before-CAS boundary."""
from dataclasses import replace
import hashlib
import json
import os
from pathlib import Path
import sqlite3
import subprocess
import sys
from uuid import uuid4

import pytest

from project_access_test_support import revoke_membership
from rentgen_core import _linux_capture as capture, _sqlite, stdio_mcp
from rentgen_core.errors import CoreError
from test_linux_capture import ROOT, context, counts, native, project, scanner
from test_linux_mcp_capture import command, local_project


@pytest.fixture
def pinned(scanner):
    path = os.environ.get("RENTGEN_SEMANTIC_MODULE")
    if not path:
        pytest.skip("Use the Linux semantic-module job with its actual scanner and Rust reader")
    module = Path(path)
    digest = hashlib.sha256(module.read_bytes()).hexdigest()
    return replace(scanner, checkpoint_core=(module, digest))


@pytest.mark.parametrize("pin", [(), (None, None), (Path("relative"), "a"*64),
                                 (Path("/tmp/module"), "x"*64), (Path("/tmp/../module"), "a"*64)])
def test_capture_requires_a_bound_pair_without_loading_it(pin):
    with pytest.raises(CoreError) as error:
        capture.LinuxCaptureBackend(checkpoint_core=pin)
    assert error.value.code == "INVALID_QUERY_OPTIONS"


@native
def test_one_private_read_connection_with_new_transactions_is_closed_before_publication(
        project, pinned, monkeypatch):
    ctx = context(project)
    connections, events = [], []
    connect, close = _sqlite._connect, _sqlite.close_checkpoints

    def observe(path, write):
        db = connect(path, write)
        if path == project.state.path and not write:
            assert db.execute("PRAGMA query_only").fetchone() == (1,)
            log = []
            db.set_trace_callback(log.append)
            connections.append((db, log))
        return db

    def finish(reader):
        close(reader)
        events.append("closed")

    def boundary(name, **values):
        if name == "before_state_transaction":
            assert events == ["closed"]
            for db, _ in connections:
                with pytest.raises(sqlite3.ProgrammingError):
                    db.execute("SELECT 1")
            events.append("publish")

    monkeypatch.setattr(_sqlite, "_connect", observe)
    monkeypatch.setattr(_sqlite, "close_checkpoints", finish)
    monkeypatch.setattr(capture, "_boundary", boundary)
    op = str(uuid4())
    result = pinned.capture(ctx, expected_head=project.head, operation_id=op)
    assert events == ["closed", "publish"] and result.head.revision == project.head.revision + 1
    repeated = [log for _, log in connections if log.count("BEGIN") > 1]
    assert len(repeated) == 1
    log, = repeated
    assert log.count("BEGIN") == log.count("COMMIT") > 20
    assert sum("FROM project_head " in stmt for stmt in log) == log.count("BEGIN")
    assert sum("FROM source_layers " in stmt for stmt in log) == log.count("BEGIN")
    assert sum("FROM memberships " in stmt for stmt in log) >= 2 * log.count("BEGIN")
    assert all(not stmt.startswith("BEGIN IMMEDIATE") for stmt in log)
    wrong = replace(pinned, checkpoint_core=(pinned.checkpoint_core[0], "0" * 64))
    assert wrong.capture(ctx, expected_head=project.head, operation_id=op) == result
    with pytest.raises(CoreError) as failure:
        wrong.capture(ctx, expected_head=result.head, operation_id=str(uuid4()))
    assert failure.value.code == "SEMANTIC_MODULE_UNAVAILABLE"
    assert events == ["closed", "publish"] and counts(ctx)["publication_receipts"] == 1


@native
@pytest.mark.parametrize("fault,code", [
    ("revoke", "PROJECT_FORBIDDEN"), ("revision", "HEAD_CONFLICT"),
    ("layer", "SOURCE_CONFIGURATION_CONFLICT"), ("cancel", "GRAPH_SCANNER_CANCELLED"),
    ("close", "STATE_UNAVAILABLE"), ("budget", "SOURCE_CAPTURE_LIMIT_EXCEEDED"),
])
def test_pinned_capture_cannot_publish_after_a_change_or_close_failure(
        project, pinned, monkeypatch, fault, code):
    close = _sqlite.close_checkpoints
    checks, closed = [], []

    def finish(reader):
        close(reader)
        closed.append(True)
        if fault == "close":
            raise CoreError("STATE_UNAVAILABLE", "Injected close failure")

    def authorize():
        checks.append(True)
        if len(checks) != 12 or fault not in ("revoke", "revision", "layer"):
            return
        with project.state.transaction(project.owner, write=True) as tx:
            if fault == "revoke":
                revoke_membership(tx, project.worker)
            elif fault == "layer":
                tx._connection.execute("UPDATE source_layers SET root_relative_path='other'")
            else:
                tx._connection.execute("UPDATE project_head SET revision=revision+1")

    if fault == "budget":
        pinned = replace(pinned, limits=replace(pinned.limits, max_retained_descriptors=3))
    monkeypatch.setattr(_sqlite, "close_checkpoints", finish)
    with pytest.raises(CoreError) as failure:
        pinned.capture(context(project), expected_head=project.head, operation_id=str(uuid4()),
                       authorize_capture=authorize, cancelled=lambda: fault == "cancel" and len(checks) == 12)
    assert failure.value.code == code and closed == [True]
    assert fault == "budget" or len(checks) >= 12
    assert counts(replace(context(project), principal=project.owner)) == dict(
        snapshots=0, publication_receipts=0, snapshot_events=0, snapshot_outbox=0)


@native
def test_cli_capture_requires_both_pins_and_replays_without_either(local_project, pinned, tmp_path):
    project = local_project
    module, digest = pinned.checkpoint_core
    common = [*project["common"], "--project", project["project_id"]]
    scanner_args = ["--scanner", pinned.scanner_executable, "--scanner-sha256", pinned.scanner_sha256]

    def run(*args):
        return subprocess.run([sys.executable, "-m", "rentgen_core", "capture", *map(str, [*common, *args])],
                              cwd=ROOT, capture_output=True, timeout=60)

    before = command("project-head", *common)
    for extra, code in [(["--semantic-module", module], "INVALID_ARGUMENT"),
                        (["--semantic-sha256", digest], "INVALID_ARGUMENT"),
                        (["--semantic-module", module, "--semantic-sha256", "0"*64], "SEMANTIC_MODULE_UNAVAILABLE")]:
        rejected = run(*scanner_args, *extra)
        assert rejected.returncode and json.loads(rejected.stdout)["error"]["code"] == code
        assert command("project-head", *common) == before
    first = run(*scanner_args, "--semantic-module", module, "--semantic-sha256", digest)
    assert first.returncode == 0
    recovery = json.loads(first.stderr)["recovery"]
    assert recovery["expected_head"] == before
    head = tmp_path / "head.json"
    head.write_text(json.dumps(before), encoding="utf-8")
    replay = run("--operation-id", recovery["operation_id"], "--expected-head-json", head)
    assert replay.returncode == 0
    assert json.loads(replay.stdout)["result"] == json.loads(first.stdout)["result"]
    assert command("project-head", *common)["revision"] == before["revision"] + 1


@native
@pytest.mark.parametrize("missing", ["--project", "--scanner", "--scanner-sha256",
                                     "--semantic-module", "--semantic-sha256", "--allow-tool", None])
def test_mcp_capture_startup_rejects_missing_pins_or_mixed_tools(missing, tmp_path):
    args = {"--registry": str(tmp_path / "registry"), "--project": str(uuid4()),
            "--scanner": str(tmp_path / "scanner"), "--scanner-sha256": "1"*64,
            "--semantic-module": str(tmp_path / "_rentgen_semantic.so"), "--semantic-sha256": "2"*64,
            "--allow-tool": "rentgen_capture"}
    flags = [part for key, value in args.items() if key != missing for part in (key, value)]
    variants = [[]] if missing else [
        ["--native-snapshot-reads"], ["--semantic-cache", str(tmp_path)],
        ["--allow-tool", "rentgen_source_read"], ["--allow-tool", "rentgen_capture"]]
    for variant in variants:
        with pytest.raises(SystemExit) as error:
            stdio_mcp.main([*flags, "--native-capture-checkpoints", *variant])
        assert error.value.code == 2
