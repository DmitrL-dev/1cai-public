"""Pure checks of the private Windows handoff. The installed run owns the Core exercise."""
import base64
from hashlib import sha256
import json
from pathlib import Path
import sys

import pytest

from scripts.verification.editor_workbench import owned_local as local


STAGE = "[stage] reading source identity and declarations ...\n"
BIND = "[bind] retaining calls and resolving bounded static targets ...\n"


def test_graph_progress_accepts_only_one_complete_capture(capsys):
    original = sys.stderr
    for _ in ("old", "new"):
        with local.graph_progress():
            print(STAGE, file=sys.stderr, end="", flush=True)
            print(BIND, file=sys.stderr, end="", flush=True)
        assert sys.stderr is original
    for raw in ("", STAGE, BIND + STAGE, STAGE + BIND + BIND, "private-path\n" + STAGE + BIND):
        with pytest.raises(ValueError, match="^OWNED_LOCAL_PROGRESS$"):
            with local.graph_progress():
                sys.stderr.write(raw)
        assert sys.stderr is original
    with pytest.raises(OSError, match="^private-path$") as failure:
        with local.graph_progress():
            sys.stderr.write("private-diagnostic")
            raise OSError("private-path")
    assert sys.stderr is original
    assert local.failure_code(failure.value) == "OWNED_LOCAL_STEP_0"
    assert local.failure_code(ValueError("OWNED_LOCAL_SECRET")) == "OWNED_LOCAL_STEP_0"
    assert local.failure_code(local.Rejected("OWNED_LOCAL_FILE")) == "OWNED_LOCAL_FILE"
    assert capsys.readouterr() == ("", "")


def test_same_manifest_two_distinct_selections_and_pinned_review_bytes(tmp_path):
    def side(pin, archive, binary):
        return dict(snapshot=pin * 64, archive_sha256=archive * 64,
                    selected=dict(manifest_sha256="f" * 64, sha256=binary * 64, bytes=1234))

    def check(old, new, digest=None):
        raw = json.dumps(dict(schema=1, sides=dict(old=old, new=new))).encode()
        (tmp_path / "owned-review.json").write_bytes(raw)
        return local.selections(dict(inputs=str(tmp_path), review_sha256=digest or sha256(raw).hexdigest()))

    old, new = side("0", "1", "2"), side("3", "4", "5")
    assert check(old, new) == dict(old=old, new=new)
    with pytest.raises(ValueError, match="^OWNED_LOCAL_RECEIPT$"):
        check(old, new, "0" * 64)
    for change in (dict(snapshot=old["snapshot"]), dict(archive_sha256=old["archive_sha256"]),
                   dict(selected=old["selected"]), dict(selected=dict(new["selected"], bytes=True)),
                   dict(selected=dict(new["selected"], manifest_sha256="a" * 64))):
        with pytest.raises(ValueError, match="^OWNED_LOCAL_PAIR$"):
            check(old, dict(new, **change))


def test_source_frame_requires_the_current_ref_and_exact_retained_bsl():
    raw = (Path(__file__).resolve().parents[2] / "rust/platform-research/fixtures/attached.bsl").read_bytes()
    digest = sha256(raw).hexdigest()
    snapshot = dict(project_id="a0000000-0000-4000-8000-000000000001", snapshot_id="1" * 64, manifest_hash="1" * 64)
    ref = dict(snapshot=snapshot, layer_id="base", relative_path=local.CALLER, raw_sha256=digest)
    row = dict(ref=ref, raw_sha256=digest, size_bytes=len(raw), encoding="base64", data=base64.b64encode(raw).decode())
    page = dict(sources=[row], snapshot=snapshot["snapshot_id"], total_bytes=len(raw))
    assert local.checked_row(page, ref) == row
    stale = dict(snapshot, snapshot_id="2" * 64, manifest_hash="2" * 64)
    for change in (dict(snapshot=stale["snapshot_id"]), dict(total_bytes=0),
                   dict(sources=[dict(row, extra="private")]),
                   dict(sources=[dict(row, ref=dict(ref, snapshot=stale))]),
                   dict(sources=[dict(row, ref=dict(ref, layer_id="other"))]),
                   dict(sources=[dict(row, data=base64.b64encode(raw[::-1]).decode())])):
        with pytest.raises(ValueError, match="^OWNED_LOCAL_SOURCE$"):
            local.checked_row(dict(page, **change), ref)
