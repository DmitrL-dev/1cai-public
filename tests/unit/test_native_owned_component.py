"""Internal selector for the owned CI fixture. No analyzer process or live configuration."""
from hashlib import sha256
from io import BytesIO
import json
import os
from pathlib import Path
from uuid import uuid4
from zipfile import ZIP_DEFLATED, ZIP_STORED, ZipFile, ZipInfo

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
TEMPLATE_ID = "18000000-0000-4000-8000-000000000009"
TEMPLATE_XML = "CommonTemplates/Delivery.xml"
TEMPLATE_MDO = "CommonTemplates/Delivery/Delivery.mdo"
SCHEMA_XML = (f'<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses"><CommonTemplate uuid="{TEMPLATE_ID}">'
              '<Properties><Name>Delivery</Name></Properties></CommonTemplate></MetaDataObject>').encode()
SCHEMA_MDO = (f'<md:CommonTemplate xmlns:md="http://g5.1c.ru/v8/dt/metadata/mdclass" uuid="{TEMPLATE_ID}">'
              '<name>Delivery</name></md:CommonTemplate>').encode()


def digest(raw):
    return sha256(raw).hexdigest()


@pytest.fixture
def bundle(tmp_path, monkeypatch, make_generation):
    return installed_bundle(tmp_path, monkeypatch, make_generation, "unknown", {})


def installed_bundle(tmp_path, monkeypatch, make_generation, fmt, descriptors):
    raw = Path(os.environ["RENTGEN_OWNED_DELIVERY"]).read_bytes()
    g, runtime, config = owned_installation(tmp_path, monkeypatch, make_generation, (fmt, {
        CALLER: BSL,
        MANIFEST: XML, LIBRARY: raw, "Templates/Other/delivery.so": raw,
        "Templates/Delivery/delivery32.so": b"unselected", "Templates/Delivery/delivery.dll": b"unselected",
        **descriptors,
    }))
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


@pytest.mark.parametrize("fmt,path,raw", [
    ("designer_xml", TEMPLATE_XML, SCHEMA_XML), ("edt", TEMPLATE_MDO, SCHEMA_MDO),
])
def test_owned_template_binds_one_declaration_only(tmp_path, monkeypatch, make_generation, fmt, path, raw):
    g, inspect = installed_bundle(tmp_path, monkeypatch, make_generation, fmt, {path: raw})
    caller = ("base/" + CALLER, digest(BSL), 9, 14)
    before = inspect(callsite=caller)
    selected = []
    read = posix._PosixSnapshotSession.read_source

    def trace(self, ref):
        assert {item.relative_path for item in self._buffers} == {CALLER, path, MANIFEST, LIBRARY}
        assert self._used == g.copied
        selected.append((self, ref.relative_path))
        return read(self, ref)

    monkeypatch.setattr(posix._PosixSnapshotSession, "read_source", trace)
    pin = digest(raw), TEMPLATE_ID
    after = inspect(callsite=caller, template_pin=pin)
    assert after.pop("template_declaration") == {
        "source": "base/" + path, "raw_sha256": pin[0], "uuid": TEMPLATE_ID, "name": "Delivery",
        "source_format": fmt, "payload_verified": False,
    }
    assert after == before and after["callsite"]["confirmed"] is None
    assert [name for _, name in selected] == [CALLER, path, MANIFEST, LIBRARY]
    assert all(session is selected[0][0] and not session._buffers for session, _ in selected)
    for wrong in [("0" * 64, TEMPLATE_ID), (pin[0], TEMPLATE_ID.replace("1800", "1900"))]:
        with pytest.raises(CoreError) as error:
            inspect(callsite=caller, template_pin=wrong)
        assert error.value.code == "SOURCE_REF_MISMATCH"
    with pytest.raises(CoreError) as error:
        inspect(template_pin=pin)
    assert error.value.code == "INVALID_QUERY_OPTIONS"


def test_template_format_must_agree_with_the_retained_source_document(tmp_path, monkeypatch, make_generation):
    _, inspect = installed_bundle(tmp_path, monkeypatch, make_generation, "designer_xml", {TEMPLATE_XML: SCHEMA_XML})
    read = posix._PosixSnapshotSession.read_source

    def no_descriptor(self, ref):
        assert ref.relative_path == CALLER
        return read(self, ref)

    monkeypatch.setattr(posix._PosixSnapshotSession, "read_source", no_descriptor)
    for rows in [(), (("other", "base", "designer_xml", "."),),
                 (("base", "base", "edt", "."),), (("base", "extension", "designer_xml", "."),)]:
        monkeypatch.setattr(posix._PosixSnapshotSession, "retained_layers", lambda self: rows)
        with pytest.raises(CoreError) as error:
            inspect(callsite=("base/" + CALLER, digest(BSL), 9, 14), template_pin=(digest(SCHEMA_XML), TEMPLATE_ID))
        assert error.value.code == "SOURCE_REF_MISMATCH"


@pytest.mark.parametrize("fmt,files,code", [
    ("unknown", {TEMPLATE_XML: SCHEMA_XML}, "SOURCE_REF_MISMATCH"),
    ("designer_xml", {TEMPLATE_MDO: SCHEMA_MDO}, "SOURCE_REF_MISMATCH"),
    ("edt", {TEMPLATE_XML: SCHEMA_XML, TEMPLATE_MDO: SCHEMA_MDO}, "SOURCE_REF_MISMATCH"),
    ("designer_xml", {"CommonTemplates/Other.xml": SCHEMA_XML}, "SOURCE_NOT_FOUND"),
    ("designer_xml", {TEMPLATE_XML: SCHEMA_XML.replace(b"Delivery", b"Other")}, "SEMANTIC_INVALID_SOURCE"),
    ("designer_xml", {TEMPLATE_XML: SCHEMA_XML.replace(b"CommonTemplate", b"Catalog")}, "SEMANTIC_INVALID_SOURCE"),
    ("edt", {TEMPLATE_MDO: b"x" * 65537}, "SEMANTIC_LIMIT_EXCEEDED"),
])
def test_owned_template_rejects_foreign_or_ambiguous_input(tmp_path, monkeypatch, make_generation, fmt, files, code):
    _, inspect = installed_bundle(tmp_path, monkeypatch, make_generation, fmt, files)
    raw = files.get(TEMPLATE_MDO if fmt == "edt" else TEMPLATE_XML, SCHEMA_XML)
    with pytest.raises(CoreError) as error:
        inspect(callsite=("base/" + CALLER, digest(BSL), 9, 14), template_pin=(digest(raw), TEMPLATE_ID))
    assert error.value.code == code


@pytest.mark.parametrize("stop", ["cancel", "revoke"])
@pytest.mark.parametrize("with_template", [False, True])
def test_no_selection_after_access_changes_at_session_exit(tmp_path, monkeypatch, make_generation, stop, with_template):
    descriptors = {TEMPLATE_XML: SCHEMA_XML} if with_template else {}
    fmt = "designer_xml" if with_template else "unknown"
    g, inspect = installed_bundle(tmp_path, monkeypatch, make_generation, fmt, descriptors)
    pin = (digest(SCHEMA_XML), TEMPLATE_ID) if with_template else None
    check_exit_refusal(g, monkeypatch, stop, inspect, callsite=("base/" + CALLER, digest(BSL), 9, 14), template_pin=pin)


def check_exit_refusal(g, monkeypatch, stop, inspect, **options):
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
        inspect(**options, cancelled=lambda: exited and stop == "cancel")
    assert exited and error.value.code == ("PROJECT_FORBIDDEN" if stop == "revoke" else "OPERATION_INTERRUPTED")


ARCHIVE = "CommonTemplates/Delivery/Ext/Template.bin"
SINGLE = (Path(__file__).resolve().parents[2] / "rust/platform-research/fixtures/MANIFEST.XML").read_bytes()


def owned_zip(binary, *, xml=SINGLE, compressed=False, extra=None, member="delivery.so"):
    output = BytesIO()
    with ZipFile(output, "w") as archive:
        for name, raw in [(member, binary), ("MANIFEST.XML", xml), *(extra or [])]:
            entry = ZipInfo(name, date_time=(2020, 1, 1, 0, 0, 0))
            entry.create_system = 3
            entry.external_attr = 0o100600 << 16
            archive.writestr(entry, raw, ZIP_DEFLATED if compressed else ZIP_STORED)
    return output.getvalue()


def archived(tmp_path, monkeypatch, make_generation, payload, binary, *, variant="designer_xml", xml=SINGLE):
    descriptors = {TEMPLATE_MDO: SCHEMA_MDO} if variant == "edt" else {TEMPLATE_XML: SCHEMA_XML}
    # Same-named loose files must neither authorize nor replace an archive member.
    folder = ARCHIVE.rsplit("/", 1)[0]
    data = {ARCHIVE: payload, CALLER: BSL, folder + "/delivery.so": binary,
            folder + "/MANIFEST.XML": SINGLE, **descriptors}
    g, runtime, config = owned_installation(tmp_path, monkeypatch, make_generation, (variant, data))
    ctx = runtime.state_context(g.principal, PROJECT)
    descriptor = next(iter(descriptors.values()))

    def inspect(path="base/" + ARCHIVE, archive=digest(payload), manifest=digest(xml), target=digest(binary),
                caller=("base/" + CALLER, digest(BSL), 9, 14), pin=(digest(descriptor), TEMPLATE_ID),
                cancelled=lambda: False):
        return runtime.owned_archive(ctx, g.snapshot.snapshot_id, config, path, archive, manifest, target,
                                     callsite=caller, template_pin=pin, cancelled=cancelled)
    return g, inspect


@pytest.mark.parametrize("compressed", [False, True])
def test_owned_archive_uses_only_the_three_pinned_inputs(tmp_path, monkeypatch, make_generation, compressed):
    binary = Path(os.environ["RENTGEN_OWNED_DELIVERY"]).read_bytes()
    payload = owned_zip(binary, compressed=compressed)
    g, inspect = archived(tmp_path, monkeypatch, make_generation, payload, binary)
    sessions = []
    read = posix._PosixSnapshotSession.read_source

    def trace(self, ref):
        assert {item.relative_path for item in self._buffers} == {CALLER, TEMPLATE_XML, ARCHIVE}
        assert self._used == g.copied
        sessions.append((self, ref.relative_path))
        return read(self, ref)

    monkeypatch.setattr(posix._PosixSnapshotSession, "read_source", trace)
    result = inspect()
    assert result["profile"] == "owned-delivery-archive-linux-x86_64"
    assert result["snapshot_id"] == g.snapshot.snapshot_id and result["project_id"] == PROJECT
    assert result["archive"] == {
        "source": "base/" + ARCHIVE, "raw_sha256": digest(payload), "bytes": len(payload),
        "manifest_member": "MANIFEST.XML", "component_member": "delivery.so",
    }
    assert result["selected"] == {
        "manifest_sha256": digest(SINGLE), "sha256": digest(binary), "bytes": len(binary),
    }
    assert result["template_declaration"] == {
        "source": "base/" + TEMPLATE_XML, "raw_sha256": digest(SCHEMA_XML), "uuid": TEMPLATE_ID,
        "name": "Delivery", "source_format": "designer_xml", "payload_verified": True,
    }
    assert result["callsite"]["confirmed"] is None and len(result["callsite"]["candidates"]) == 2
    assert not result["runtime_observed"] and not result["analyzer_started"]
    assert set(result) == {"schema", "profile", "project_id", "snapshot_id", "archive", "selected",
                           "template_declaration", "callsite", "runtime_observed", "analyzer_started"}
    assert [name for _, name in sessions] == [CALLER, TEMPLATE_XML, ARCHIVE]
    assert all(session is sessions[0][0] and not session._buffers for session, _ in sessions)
    for bad in [
        {"archive": "0" * 64}, {"manifest": "0" * 64}, {"target": "0" * 64},
        {"caller": ("other/" + CALLER, digest(BSL), 9, 14)},
        {"path": "base/CommonTemplates/Other/Ext/Template.bin"},
        {"pin": (digest(SCHEMA_XML), TEMPLATE_ID.replace("1800", "1900"))},
    ]:
        with pytest.raises(CoreError) as error:
            inspect(**bad)
        assert error.value.code == "SOURCE_REF_MISMATCH"
    for missing in ["archive", "pin", "caller"]:
        with pytest.raises(CoreError) as error:
            inspect(**{missing: None})
        assert error.value.code == "INVALID_QUERY_OPTIONS"


@pytest.mark.parametrize("case,code", [
    ("extra", "SEMANTIC_INVALID_SOURCE"),
    ("alias", "SEMANTIC_INVALID_SOURCE"),
    ("member", "SEMANTIC_INVALID_SOURCE"),
    ("directory", "SEMANTIC_INVALID_SOURCE"),
    ("crc", "SEMANTIC_INVALID_SOURCE"),
    ("truncated", "SEMANTIC_INVALID_SOURCE"),
    ("multi_target", "SEMANTIC_INVALID_SOURCE"),
    ("bad_elf", "SEMANTIC_INVALID_SOURCE"),
    ("changed_member", "SOURCE_REF_MISMATCH"),
    ("edt", "SOURCE_REF_MISMATCH"),
    ("large_manifest", "SEMANTIC_LIMIT_EXCEEDED"),
    ("large_binary", "SEMANTIC_LIMIT_EXCEEDED"),
    ("large_archive", "SEMANTIC_LIMIT_EXCEEDED"),
])
def test_owned_archive_refuses_unbound_payload(tmp_path, monkeypatch, make_generation, case, code):
    binary = Path(os.environ["RENTGEN_OWNED_DELIVERY"]).read_bytes()
    if case == "bad_elf":
        binary = b"?" + binary[1:]
    xml = {"large_manifest": b"x" * 8193, "multi_target": XML}.get(case, SINGLE)
    member = "Delivery.so" if case == "member" else "delivery.so"
    extra = {"alias": "DELIVERY.SO", "extra": "loose.so", "directory": "sub/"}.get(case)
    raw = binary + b"x" if case == "changed_member" else binary
    if case == "large_binary":
        raw = b"x" * (1024 * 1024 + 1)
    data = owned_zip(raw, xml=xml, compressed=case == "large_binary", member=member,
                     extra=[(extra, b"")] if extra else None)
    if case == "crc":
        # Change a stored member without changing its size or either recorded CRC.
        at = data.index(binary)
        data = data[:at] + bytes([data[at] ^ 1]) + data[at + 1:]
    if case == "truncated":
        data = data[:-1]
    if case == "large_archive":
        data = b"x" * (2 * 1024 * 1024 + 1)
    variant = "edt" if case == "edt" else "designer_xml"
    _, inspect = archived(tmp_path, monkeypatch, make_generation, data, binary, variant=variant, xml=xml)
    with pytest.raises(CoreError) as error:
        inspect()
    assert error.value.code == code


@pytest.mark.parametrize("stop", ["cancel", "revoke"])
def test_owned_archive_refuses_disclosure_after_close(tmp_path, monkeypatch, make_generation, stop):
    binary = Path(os.environ["RENTGEN_OWNED_DELIVERY"]).read_bytes()
    g, inspect = archived(tmp_path, monkeypatch, make_generation, owned_zip(binary), binary)
    check_exit_refusal(g, monkeypatch, stop, inspect)


def review_installation(folder, monkeypatch, make_generation, binaries, *, archives=None):
    if archives is None:
        archives = [owned_zip(binary, compressed=True) for binary in binaries]

    def capture(archive):
        return {ARCHIVE: archive, CALLER: BSL, TEMPLATE_XML: SCHEMA_XML}

    first, runtime, config = owned_installation(folder, monkeypatch, make_generation,
                                                ("designer_xml", capture(archives[0])))
    # This builder creates a private generation with a fresh graph. Publish
    # it alongside the first one under the same reader and project state.
    next_capture = make_generation(source_format="designer_xml", extra=capture(archives[1]))
    destination = first.root / next_capture.catalog.generation_relpath
    assert not destination.exists()
    next_capture.path.rename(destination)
    with first.state.transaction(first.owner, write=True) as tx:
        tx.commit_publication(expected_head=tx.get_project_head(), catalog=next_capture.catalog,
                              layers=tx.get_snapshot_layers(first.snapshot.snapshot_id), operation_id=str(uuid4()))
    assert runtime.head(first.principal, PROJECT).snapshot == next_capture.snapshot
    pins = [(snap.snapshot_id, digest(payload), digest(lib))
            for snap, payload, lib in zip([first.snapshot, next_capture.snapshot], archives, binaries, strict=True)]
    return first, runtime, config, pins


def review_options():
    return dict(archive="base/" + ARCHIVE, manifest_sha256=digest(SINGLE),
                callsite=("base/" + CALLER, digest(BSL), 9, 14), template_pin=(digest(SCHEMA_XML), TEMPLATE_ID))


@pytest.mark.skipif(not os.getenv("RENTGEN_OWNED_PAIR"), reason="Two frozen CI builds required")
def test_archive_pair_for_isolated_comparison(tmp_path, monkeypatch, make_generation):
    root = Path(os.environ["RENTGEN_OWNED_PAIR"])
    folder = root.parent / "review-runtime"
    folder.mkdir(mode=0o700)
    assert root not in folder.resolve().parents and root not in tmp_path.resolve().parents
    binaries = [(root / side / "delivery.so").read_bytes() for side in ("old", "new")]
    archives = [owned_zip(binary, compressed=True) for binary in binaries]
    first, runtime, config, pins = review_installation(folder, monkeypatch, make_generation, binaries, archives=archives)
    ctx = runtime.state_context(first.principal, PROJECT)
    receipts = {}
    for side, binary, payload, (snapshot, archive_sha, binary_sha) in zip(
            ("old", "new"), binaries, archives, pins, strict=True):
        frozen = (root / side / "delivery.so.sha256").read_text("ascii").strip()
        assert digest(binary) == frozen == binary_sha
        result = runtime.owned_archive(ctx, snapshot, config, archive_sha256=archive_sha, binary_sha256=binary_sha,
                                       **review_options())
        assert result["snapshot_id"] == snapshot
        assert result["archive"]["raw_sha256"] == digest(payload)
        assert result["template_declaration"]["payload_verified"] is True
        assert result["template_declaration"]["raw_sha256"] == digest(SCHEMA_XML)
        assert result["template_declaration"]["uuid"] == TEMPLATE_ID
        assert result["selected"] == {"manifest_sha256": digest(SINGLE), "sha256": frozen, "bytes": len(binary)}
        site = result["callsite"]
        assert site["raw_sha256"] == digest(BSL) and (site["line"], site["column"]) == (9, 14)
        assert site["method"] == "РассчитатьСрок" and site["confirmed"] is None
        assert [r["name"] for r in site["candidates"]] == ["AddIn.Route.Fast", "AddIn.Route.Standard"]
        assert site["attachment"] == {"template": "Delivery", "alias": "Route", "line": 2, "column": 5}
        assert result["runtime_observed"] is False and result["analyzer_started"] is False
        receipts[side] = {"snapshot": result["snapshot_id"], "archive_sha256": digest(payload),
                          "selected": result["selected"]}
    for field in ["snapshot", "archive_sha256", "selected"]:
        assert receipts["old"][field] != receipts["new"][field]
    # Outside the analyzer mount. Only the optional Windows editor job needs
    # these exact two synthetic archive bytes, never the analyzer or its pages.
    if os.environ.get("RENTGEN_RETAIN_OWNED_FIXTURE") == "1":
        retained = root.parent / "owned-fixture"
        retained.mkdir(mode=0o700)
        for name, data in (("Module.bsl", BSL), ("Delivery.xml", SCHEMA_XML),
                           ("old.bin", archives[0]), ("new.bin", archives[1])):
            if name.endswith(".bin"):
                assert digest(data) == receipts[name[:-4]]["archive_sha256"]
            with (retained / name).open("xb") as stream:
                stream.write(data)
    # Only the three fields of Selected are visible in the comparison container.
    for side in ["old", "new"]:
        with (root / side / "delivery.so.selected").open("x", encoding="ascii") as stream:
            json.dump(receipts[side]["selected"], stream, separators=(",", ":"))
    with (root.parent / "archive-proof.json").open("x", encoding="ascii") as stream:
        json.dump(dict(schema=1, sides=receipts, caller_sha256=digest(BSL), template_sha256=digest(SCHEMA_XML),
                       candidates=2, confirmed=None, runtime_observed=False, analyzer_started_by_core=False,
                       semantic_sha256=digest(Path(os.environ["RENTGEN_SEMANTIC_MODULE"]).read_bytes())), stream)
