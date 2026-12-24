"""Internal selector for the owned CI fixture. No analyzer process or live configuration."""
from hashlib import sha256
import os
from pathlib import Path

import pytest

from project_access_test_support import revoke_membership
from rentgen_core import _posix_snapshot_session as posix
from rentgen_core.errors import CoreError
from test_posix_snapshot_session import make_generation, PROJECT
from test_semantic_core import native, owned_installation

pytestmark = [native, pytest.mark.skipif(
    not os.getenv("RENTGEN_OWNED_DELIVERY"), reason="GitHub-built owned Linux x64 fixture required")]
MANIFEST = "Templates/Delivery/MANIFEST.XML"
LIBRARY = "Templates/Delivery/delivery.so"
XML = (Path(__file__).resolve().parents[2] / "rust/platform-research/fixtures/bundle.xml").read_bytes()
CALLER = "CommonModules/Shipping/Ext/Module.bsl"
BSL = (Path(__file__).resolve().parents[2] / "rust/platform-research/fixtures/attached.bsl").read_bytes()


def digest(raw):
    return sha256(raw).hexdigest()


@pytest.fixture
def bundle(tmp_path, monkeypatch, make_generation):
    raw = Path(os.environ["RENTGEN_OWNED_DELIVERY"]).read_bytes()
    g, runtime, config = owned_installation(tmp_path, monkeypatch, make_generation, {
        CALLER: BSL,
        MANIFEST: XML, LIBRARY: raw, "Templates/Other/delivery.so": raw,
        "Templates/Delivery/delivery32.so": b"unselected", "Templates/Delivery/delivery.dll": b"unselected",
    })
    ctx = runtime.state_context(g.principal, PROJECT)

    def inspect(path="base/" + MANIFEST, xml=digest(XML), binary=digest(raw), **kwargs):
        return runtime.owned_component(ctx, g.snapshot.snapshot_id, config, path, xml, binary, **kwargs)
    return g, inspect


def test_owned_component_uses_only_verified_siblings_and_closes_before_return(bundle, monkeypatch):
    g, inspect = bundle
    calls = []
    read = posix._PosixSnapshotSession.read_source

    def trace(self, ref):
        assert {item.relative_path for item in self._buffers} == {MANIFEST, LIBRARY}
        assert self._used == g.copied
        calls.append((self, ref.relative_path))
        return read(self, ref)

    monkeypatch.setattr(posix._PosixSnapshotSession, "read_source", trace)
    raw = g.contents[LIBRARY]
    assert inspect() == {
        "schema": 1, "profile": "owned-delivery-linux-x86_64",
        "project_id": PROJECT, "snapshot_id": g.snapshot.snapshot_id,
        "manifest": "base/" + MANIFEST, "component": "base/" + LIBRARY,
        "selected": {"manifest_sha256": digest(XML), "sha256": digest(raw), "bytes": len(raw)},
        "analyzer_started": False, "runtime_observed": False,
    }
    assert [path for _, path in calls] == [MANIFEST, LIBRARY]
    assert calls[0][0] is calls[1][0] and not calls[0][0]._buffers
    # Bad pin cases can intentionally discard all library bytes before resolution.
    def record(self, ref):
        calls.append((self, ref.relative_path))
        return read(self, ref)

    monkeypatch.setattr(posix._PosixSnapshotSession, "read_source", record)
    for args, code in [
        ({"xml": "0"*64}, "SOURCE_REF_MISMATCH"),
        ({"binary": "0"*64}, "SOURCE_REF_MISMATCH"),
        ({"path": "other/" + MANIFEST}, "SOURCE_NOT_FOUND"),
        ({"path": "base/Templates/Other/MANIFEST.XML"}, "SOURCE_NOT_FOUND"),
        ({"path": "base/" + MANIFEST.lower()}, "INVALID_QUERY_OPTIONS"),
        ({"cancelled": lambda: True}, "OPERATION_INTERRUPTED"),
    ]:
        with pytest.raises(CoreError) as error:
            inspect(**args)
        assert error.value.code == code
    assert [path for _, path in calls] == [MANIFEST, LIBRARY, MANIFEST]
    damaged = g.path / "sources/base" / LIBRARY
    damaged.write_bytes(raw[:-1] + bytes([raw[-1] ^ 1]))
    with pytest.raises(CoreError) as error:
        inspect()
    assert error.value.code == "SNAPSHOT_CORRUPT"


def test_callsite_and_manifest_must_belong_to_the_same_snapshot_and_layer(bundle):
    _, inspect = bundle
    path = "base/" + CALLER
    selected = inspect(callsite=(path, digest(BSL), 9, 14))
    site = selected["callsite"]
    assert site["source"] == path and site["raw_sha256"] == digest(BSL)
    assert site["method"] == "РассчитатьСрок" and site["confirmed"] is None
    assert site["attachment"] == {"template":"Delivery", "alias":"Route", "line":2, "column":5}
    assert [(c["name"], c["line"]) for c in site["candidates"]] == [
        ("AddIn.Route.Fast", 4), ("AddIn.Route.Standard", 6)]
    for candidate in [("other/" + CALLER, digest(BSL), 9, 14), (path, "0"*64, 9, 14),
                      (path, digest(BSL), 9, 5), (path, digest(BSL), 8, 14)]:
        with pytest.raises(CoreError) as error:
            inspect(callsite=candidate)
        assert error.value.code == "SOURCE_REF_MISMATCH"


@pytest.mark.parametrize("stop", ["cancel", "revoke"])
def test_no_selection_after_access_changes_at_session_exit(bundle, monkeypatch, stop):
    g, inspect = bundle
    close = posix._PosixSnapshotSession.__exit__
    exited = False

    def changed(self, *args):
        nonlocal exited
        result = close(self, *args)
        assert not self._buffers
        exited = True
        if stop == "revoke":
            with g.state.transaction(g.owner, write=True) as tx:
                revoke_membership(tx, g.principal)
        return result

    monkeypatch.setattr(posix._PosixSnapshotSession, "__exit__", changed)
    with pytest.raises(CoreError) as error:
        inspect(callsite=("base/" + CALLER, digest(BSL), 9, 14), cancelled=lambda: exited and stop == "cancel")
    assert exited and error.value.code == ("PROJECT_FORBIDDEN" if stop == "revoke" else "OPERATION_INTERRUPTED")
