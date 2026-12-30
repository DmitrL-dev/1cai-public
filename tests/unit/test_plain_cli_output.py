"""Linux source CLI with private retained files, synthetic graph and real memberships."""
import base64
from contextlib import redirect_stderr
from dataclasses import asdict, replace
from io import StringIO
import json
import sys

import pytest

from project_access_test_support import revoke_membership
from rentgen_core import _sqlite, cli
from rentgen_core.manifests import sha256
from rentgen_core.registry import ProjectRegistry
from rentgen_core.sources import SourceRef
from test_posix_snapshot_session import make_generation, MODULE, PROJECT

pytestmark = pytest.mark.skipif(sys.platform != "linux", reason="Linux plain source output")
PATH = ["source-read", "--layer", "base", "--path", MODULE]


@pytest.fixture
def plain(tmp_path, monkeypatch, capsys, make_generation, request):
    extra = {"Данные.xml": b"x" * (1600 * 1024)} if getattr(request, "param", None) == "large" else {}
    # Only the synthetic graph builder writes progress. Keep its own channel
    # separate from the CLI under test, including a publication during encoding.
    with redirect_stderr(StringIO()):
        generation = make_generation(extra=extra)
    registry = ProjectRegistry.create(tmp_path / "registry.sqlite3")
    with _sqlite.transaction(registry.path, write=True) as db:
        db.execute("INSERT INTO projects VALUES (?,?,?,?)", (
            PROJECT, str(tmp_path / "absent-live"), str(generation.root), "Retained fixture"))
    monkeypatch.setattr(cli, "current_local_principal", lambda: generation.principal)
    dumps = json.dumps

    def invoke(*command, status=2):
        code = cli.main([*command, "--registry", str(registry.path), "--project", PROJECT])
        out, err = capsys.readouterr()
        assert code == status and not err
        assert out.isascii() and out.endswith("\n") and out.count("\n") == 1
        reply = json.loads(out)
        assert out == dumps(reply, ensure_ascii=True, allow_nan=False) + "\n"
        return reply

    return generation, invoke


def revoke(generation):
    with generation.state.transaction(generation.owner, write=True) as tx:
        revoke_membership(tx, generation.principal)


def after_encoding(monkeypatch, action, *, error=None):
    dumps, ids = json.dumps, []

    def encode(value, *args, **kwargs):
        raw = dumps(value, *args, **kwargs)
        if not ids and type(value) is dict:
            if error and value.get("error", {}).get("code") == error:
                ids.append(value["error"]["request_id"])
            elif not error and set(value) == {"result", "request_id"}:
                ids.append(value["request_id"])
            if ids:
                action()
        return raw

    monkeypatch.setattr(cli.json, "dumps", encode)
    return ids


@pytest.mark.parametrize("operation", ["list", "path", "ref", "file", "foreign"])
def test_revocation_after_encoding_blocks_the_original_reply(plain, tmp_path, monkeypatch, operation):
    generation, invoke = plain
    destination = tmp_path / "private-output"
    reference = tmp_path / "ref.json"
    snapshot = generation.snapshot
    if operation == "foreign":
        # An unregistered project in a rejected reference cannot select the final ACL.
        snapshot = replace(snapshot, project_id="22222222-2222-4222-8222-222222222222")
    ref = SourceRef(snapshot, "base", MODULE, sha256(generation.contents[MODULE]))
    reference.write_text(json.dumps(asdict(ref)), encoding="utf-8")
    by_ref = ["source-read", "--source-ref-json", str(reference), "--base64"]
    command = {
        "list": ["source-list"],
        "path": [*PATH, "--base64"],
        "ref": by_ref,
        "file": [*PATH, "--output", str(destination)],
        "foreign": by_ref,
    }[operation]

    ids = after_encoding(monkeypatch, lambda: revoke(generation),
                         error="SOURCE_REF_MISMATCH" if operation == "foreign" else None)
    reply = invoke(*command)
    assert set(reply) == {"error"} and ids == [reply["error"]["request_id"]]
    assert reply["error"]["code"] == "PROJECT_FORBIDDEN" and not reply["error"]["details"]
    for private in ("SOURCE_REF_MISMATCH", MODULE, ref.raw_sha256, str(destination)):
        assert private not in json.dumps(reply)
    assert not destination.exists()


@pytest.mark.parametrize("change", ["name", "source_root", "state_root", "timestamp", "locator"])
def test_selection_change_after_encoding_refuses_stdout_and_file(plain, tmp_path, monkeypatch, change):
    generation, invoke = plain
    destination = tmp_path / "private-output"
    reference = tmp_path / "ref.json"
    ref = SourceRef(generation.snapshot, "base", MODULE, sha256(generation.contents[MODULE]))
    reference.write_text(json.dumps(asdict(ref)), encoding="utf-8")
    command = {
        "name": ["source-list", "--query", "no-such-entry"],
        "source_root": [*PATH, "--snapshot", generation.snapshot.snapshot_id, "--base64"],
        "state_root": [*PATH, "--output", str(destination)],
        "timestamp": ["source-read", "--source-ref-json", str(reference), "--output", str(destination)],
        "locator": ["source-list", "--snapshot", generation.snapshot.snapshot_id],
    }[change]

    def mutate():
        if change in {"timestamp", "locator"}:
            with _sqlite.transaction(generation.state.path, write=True) as db:
                if change == "timestamp":
                    db.execute("UPDATE snapshots SET published_at='2001-01-01T00:00:00+00:00'")
                else:
                    db.execute("UPDATE snapshots SET generation_relpath=?", ("generations/" + "e" * 64,))
        else:
            with _sqlite.transaction(tmp_path / "registry.sqlite3", write=True) as db:
                if change == "name":
                    db.execute("UPDATE projects SET display_name='other'")
                elif change == "source_root":
                    db.execute("UPDATE projects SET source_root=?", (str(tmp_path / "moved"),))
                else:
                    moved = generation.root.rename(tmp_path / "moved-state")
                    db.execute("UPDATE projects SET state_root=?", (str(moved),))

    ids = after_encoding(monkeypatch, mutate)
    reply = invoke(*command)
    assert set(reply) == {"error"} and ids == [reply["error"]["request_id"]]
    assert reply["error"]["code"] == "SOURCE_REF_MISMATCH"
    assert MODULE not in json.dumps(reply) and ref.raw_sha256 not in json.dumps(reply)
    assert not destination.exists()


def test_later_head_keeps_original_head_and_explicit_reference_valid(plain, tmp_path, monkeypatch):
    from rentgen_core.resolver import ContextResolver
    from test_snapshot_diff_pair import _publish

    generation, invoke = plain
    original = generation.contents[MODULE]
    later = original + b"// later\n"
    select, selections = ContextResolver._select, []

    def observe(self, principal, selection, snapshot_id):
        selections.append(snapshot_id)
        return select(self, principal, selection, snapshot_id)

    def advance():
        with redirect_stderr(StringIO()):
            _publish(dict(state=generation.state, principal=generation.owner, project_id=PROJECT),
                     generation.contents | {MODULE: later})

    monkeypatch.setattr(ContextResolver, "_select", observe)
    ids = after_encoding(monkeypatch, advance)
    reply = invoke(*PATH, "--base64", status=0)
    assert ids == [reply["request_id"]]
    assert base64.b64decode(reply["result"]["data"], validate=True) == original
    reference = tmp_path / "ref.json"
    reference.write_text(json.dumps(reply["result"]["ref"]), encoding="utf-8")
    newer = invoke(*PATH, "--base64", status=0)["result"]
    assert base64.b64decode(newer["data"], validate=True) == later
    by_ref = ["source-read", "--source-ref-json", str(reference), "--base64"]
    assert invoke(*by_ref, status=0)["result"] == reply["result"]
    mismatch = invoke(*by_ref, "--snapshot", newer["ref"]["snapshot"]["snapshot_id"])
    assert mismatch["error"]["code"] == "SOURCE_REF_MISMATCH"
    assert selections == [None, None, generation.snapshot.snapshot_id]


def test_revocation_after_file_close_withholds_the_receipt(plain, tmp_path, monkeypatch):
    generation, invoke = plain
    destination = tmp_path / "private-output"
    write = cli._write_source_file

    def write_then_revoke(path, raw):
        write(path, raw)
        revoke(generation)

    monkeypatch.setattr(cli, "_write_source_file", write_then_revoke)
    reply = invoke(*PATH, "--output", str(destination))
    assert destination.read_bytes() == generation.contents[MODULE]
    assert reply["error"]["code"] == "PROJECT_FORBIDDEN"
    assert "result" not in reply and str(destination) not in json.dumps(reply)


@pytest.mark.parametrize("plain", ["large"], indirect=True)
def test_source_bytes_keep_ascii_envelope_and_exclusive_creation(plain, tmp_path):
    generation, invoke = plain
    name = "Данные.xml"
    read = ["source-read", "--layer", "base", "--path", name]
    value = invoke(*read, "--base64", status=0)["result"]
    assert value["ref"]["relative_path"] == name and value["encoding"] == "base64"
    assert len(value["data"]) > 2 * 1024**2
    assert base64.b64decode(value["data"], validate=True) == generation.contents[name]
    destination = tmp_path / "result.xml"
    receipt = invoke(*read, "--output", str(destination), status=0)["result"]
    assert receipt["output"] == str(destination) and destination.read_bytes() == generation.contents[name]
    failure = invoke(*PATH, "--output", str(destination))
    assert failure["error"]["code"] == "LOCAL_IO_ERROR"
    assert destination.read_bytes() == generation.contents[name]
