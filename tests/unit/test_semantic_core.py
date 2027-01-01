"""Real Rust, SDK, SQLite and owned retained fixtures. No installed platform claim."""

import asyncio
import base64
from dataclasses import asdict
import hashlib
import io
import json
import os
from pathlib import Path
import sqlite3
import subprocess
import sys
from types import SimpleNamespace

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
MODULE_SOURCE = "rentgen_module_source"
ARGS = dict(project_id=PROJECT, snapshot_id="a" * 64, query="summary")


@pytest.mark.parametrize("platform,enabled", [("linux", True), ("win32", True), ("darwin", False)])
def test_explicit_semantic_scope_only(tmp_path, monkeypatch, platform, enabled):
    monkeypatch.setattr(capabilities, "_platform", platform)
    assert capabilities.operation_supported(TOOL) is enabled
    assert capabilities.operation_supported(BATCH) is enabled
    assert capabilities.operation_supported(MODULE_SOURCE) is enabled
    assert MODULE_SOURCE not in mcp.McpScope().allowed_tools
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
    module_args = dict(project_id=PROJECT, snapshot_id="a" * 64, path="base/Module.bsl")
    with pytest.raises(CoreError):
        mcp.validate_arguments(MODULE_SOURCE, module_args, scope=scope)
    with pytest.raises(ValueError):
        mcp.McpScope(PROJECT, [MODULE_SOURCE], (*config[:2], None))
    only_module = mcp.McpScope(PROJECT, [MODULE_SOURCE], config)
    mcp.validate_arguments(MODULE_SOURCE, module_args, scope=only_module)
    for flag in (False, True):
        mcp.validate_arguments(MODULE_SOURCE, module_args | {"verify_inputs": flag}, scope=only_module)
    for flag in (1, "true", None):
        with pytest.raises(CoreError):
            mcp.validate_arguments(MODULE_SOURCE, module_args | {"verify_inputs": flag}, scope=only_module)
    with pytest.raises(CoreError):
        mcp.validate_arguments(TOOL, ARGS, scope=only_module)
    for bad in [module_args | {"path": ""}, module_args | {"query": "identity"},
                module_args | {"snapshot_id": "head"}, module_args | {"project_id": "22222222-2222-4222-8222-222222222222"},
                {"project_id": PROJECT, "snapshot_id": "a"*64}]:
        with pytest.raises(CoreError):
            mcp.validate_arguments(MODULE_SOURCE, bad, scope=only_module)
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
    return owned_installation(tmp_path, monkeypatch, make_generation, getattr(request, "param", None))


def owned_installation(tmp_path, monkeypatch, make_generation, extra):
    # The same internal POSIX storage contract runs on Darwin. Public
    # operations there remain closed and are tested separately above.
    monkeypatch.setattr(capabilities, "_platform", "linux")
    if isinstance(extra, tuple):
        fmt, extra = extra
    else:
        fmt = "unknown"
    generation = make_generation(extra=extra, source_format=fmt)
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
    elif tool == BATCH:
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


DOC = b"""<MetaDataObject><Document uuid="441eef26-f717-4189-a7f8-9aadfa29515a">
<Properties><Name>Order</Name></Properties><ChildObjects>
<Attribute><Properties><Name>DueDate</Name><Synonym><item><lang>ru</lang>
<content>Delivery Date</content></item></Synonym></Properties></Attribute>
</ChildObjects></Document></MetaDataObject>"""
EDT = b"""<md:Catalog xmlns:md="http://g5.1c.ru/v8/dt/metadata/mdclass" uuid="7623fd04-b2a2-47d6-bd32-3f6ceff6a284">
<name>Products</name><synonym><key>ru</key><value>Inventory</value></synonym>
<attributes><name>PartNo</name></attributes></md:Catalog>"""

FORM_MODULE = "Documents/Order/Forms/Item/Ext/Form/Module.bsl"
OWNER_ID = "441eef26-f717-4189-a7f8-9aadfa29515a"
FORM_ID = "7623fd04-b2a2-47d6-bd32-3f6ceff6a284"
OWNER_XML = f"""<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses">
<Document uuid="{OWNER_ID}"><Properties><Name>Order</Name></Properties>
<ChildObjects><Form>Item</Form></ChildObjects></Document></MetaDataObject>""".encode()
FORM_XML = f"""<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses">
<Form uuid="{FORM_ID.upper()}"><Properties><Name>Item</Name></Properties>
</Form></MetaDataObject>""".encode()
FORM_MDO = f"""<md:Document xmlns:md="http://g5.1c.ru/v8/dt/metadata/mdclass"
uuid="{OWNER_ID}"><name>Order</name><forms uuid="{FORM_ID.upper()}"><name>Item</name>
</forms></md:Document>""".encode()
FORM_BSL = b"Procedure Open()\r\nEndProcedure\r\n"
BOUND_FORM = ("designer_xml", {"Documents/Order.xml": OWNER_XML, "Documents/Order/Forms/Item.xml": FORM_XML,
                               FORM_MODULE: FORM_BSL})


@native
@pytest.mark.parametrize("installed", [("designer_xml", BOUND_FORM[1] | {
    "Documents/Order/Forms/Item/Ext/Form.xml": (
        b"<Form>\r\n<Event>Open</Event>\r\n<Event>Closed</Event>\n<Event>Late</Event></Form>"),
    FORM_MODULE: FORM_BSL + b"// Procedure Closed()\r\n",
})], indirect=True)
def test_unlinked_cli_mcp_and_verified_source_batch_share_the_same_snapshot(installed, monkeypatch, capsys):
    from rentgen_core import resolver
    g, runtime, (lib, digest, cache) = installed
    if sys.platform == "darwin":
        monkeypatch.setattr(resolver, "sys", SimpleNamespace(platform="linux"))
    monkeypatch.setattr(cli, "current_local_principal", lambda: g.principal)
    args = ["semantic-query", "--registry", str(runtime.registry_path), "--project", PROJECT,
            "--snapshot", g.snapshot.snapshot_id, "--semantic-module", str(lib),
            "--semantic-sha256", digest, "--semantic-cache", str(cache), "--query", "unlinked"]
    status = cli.main(args)
    out, err = capsys.readouterr()
    assert status == 0, (out[:240], err)
    page = json.loads(out)["result"]["semantic"]
    assert page["snapshot"] == g.snapshot.snapshot_id
    assert (page["counts"]["handlers"], page["counts"]["linked"]) == (3, 1)
    first, second = page["rows"]
    assert (first["name"], first["line"], first["evidence"], first["form_line"], first["hint_line"]) == (
        "Closed", None, "COMMENTED_DECLARATION", 3, 3)
    assert (second["name"], second["evidence"], second["form_line"], second["hint_line"]) == (
        "Late", "NAME_ABSENT", 4, None)
    scope = mcp.McpScope(PROJECT, [TOOL], (lib, digest, cache))
    mcp.validate_arguments(TOOL, ARGS | {"query": "unlinked"}, scope=scope)
    reply = write(installed, sdk(installed, query="unlinked"))["result"]["semantic"]
    assert reply == page | {"scanned": 0, "reused": page["scanned"] + page["reused"]}
    assert write(installed, sdk(installed, query="unlinked", offset=1))["result"]["semantic"]["rows"] == [second]
    assert "error" in write(installed, sdk(installed, query="unlinked", name="Closed"))
    by_path = {"base/" + ref["relative_path"]: ref for ref in batch_refs(g)}
    refs = [by_path[first[k]] for k in ("path", "module")]
    assert [r["raw_sha256"] for r in refs] == [first["sha256"], first["module_sha256"]]
    sources = write(installed, sdk(installed, tool=BATCH, refs=refs))["result"]["source_batch"]["sources"]
    for row, line in zip(sources, [first["form_line"], first["hint_line"]], strict=True):
        assert b"Closed" in base64.b64decode(row["data"], validate=True).splitlines()[line - 1]
    monkeypatch.setattr("rentgen_core.local._semantic_module", lambda *_: SimpleNamespace(ABI=1))
    assert write(installed, sdk(installed, query="unlinked"))["error"]["code"] == "SEMANTIC_MODULE_UNAVAILABLE"


@native
@pytest.mark.parametrize("installed", [
    BOUND_FORM,
    ("edt", {"Documents/Order/Order.mdo": FORM_MDO, FORM_MODULE.replace("Ext/Form/", ""): FORM_BSL}),
    ("edt", {"Documents/Order.xml": OWNER_XML, "Documents/Order/Forms/Item.xml": FORM_XML,
             FORM_MODULE: FORM_BSL}),
], indirect=True)
def test_module_identity_binds_independent_descriptor_bytes_to_cli_and_mcp(installed, monkeypatch, capsys, request):
    from rentgen_core import resolver
    g, runtime, (lib, digest, cache) = installed
    fmt, files = request.node.callspec.params["installed"]
    module = next(path for path in files if path.endswith(".bsl"))
    if sys.platform == "darwin":
        monkeypatch.setattr(resolver, "sys", SimpleNamespace(platform="linux"))
    monkeypatch.setattr(cli, "current_local_principal", lambda: g.principal)
    path = "base/" + module
    args = ["semantic-query", "--registry", str(runtime.registry_path), "--project", PROJECT,
            "--snapshot", g.snapshot.snapshot_id, "--semantic-module", str(lib),
            "--semantic-sha256", digest, "--semantic-cache", str(cache), "--query", "identity", "--path", path]
    assert cli.main(args) == 0
    page = json.loads(capsys.readouterr().out)["result"]["semantic"]
    assert page["profile"] == "module-identity-v1"
    assert page["coverage"] == "partial" and page["materialization_allowed"] is False
    identity = page["identity"]
    expected_input = hashlib.sha256(json.dumps(
        {"kind": "rentgen.snapshot-module", "schema": 1, "identity": identity},
        ensure_ascii=False, sort_keys=True, separators=(",", ":")).encode()).hexdigest()
    assert page["module_input_id"] == expected_input
    # Independent consumer of the inventory format. Build this from the
    # original test bytes, never from Rust's descriptor cache or response.
    peers = hashlib.sha256(b"rentgen.retained-sources-v1\0" + (1).to_bytes(4, "little"))
    def put(value):
        raw = value.encode("utf-8")
        peers.update(len(raw).to_bytes(4, "little") + raw)
    put("base")
    put(fmt)
    other_bytes = 0
    for name, raw in sorted(g.contents.items()):
        if name != module:
            put("base/" + name)
            peers.update(len(raw).to_bytes(8, "little") + hashlib.sha256(raw).digest())
            other_bytes += len(raw)
    source_set = dict(schema=1, scope="retained-sources-v1", layers=1, files=len(g.contents),
                      other_bytes=other_bytes, other_sha256=peers.hexdigest(), snapshot_input_id=expected_input)
    source_set["source_set_id"] = hashlib.sha256(json.dumps(
        source_set, sort_keys=True, separators=(",", ":")).encode()).hexdigest()
    assert page["source_set"] == source_set
    assert identity["source_format"] == fmt
    assert identity["snapshot"] == g.snapshot.snapshot_id and identity["project_id"] == PROJECT
    assert (identity["path"], identity["sha256"]) == (path, hashlib.sha256(FORM_BSL).hexdigest())
    for key, value, kind in (("owner", OWNER_ID, "Document"), ("object", FORM_ID, "Form")):
        obj = identity[key]
        assert (obj["uuid"], obj["kind"]) == (value, kind)
        assert obj["sha256"] == hashlib.sha256(files[obj["path"].removeprefix("base/")]).hexdigest()
    mcp.validate_arguments(TOOL, ARGS | {"query": "identity", "path": path},
                           scope=mcp.McpScope(PROJECT, [TOOL], (lib, digest, cache)))
    reply = write(installed, sdk(installed, query="identity", path=path))
    assert reply["result"]["semantic"]["identity"] == identity
    assert reply["result"]["semantic"]["module_input_id"] == expected_input
    assert reply["result"]["semantic"]["source_set"] == source_set
    assert "source" not in reply["result"]["semantic"] and "source" not in page
    assert cli.main(["module-source", *args[1:-4], "--path", path]) == 0
    combined = json.loads(capsys.readouterr().out)["result"]["module_source"]
    assert combined == write(installed, sdk(installed, tool=MODULE_SOURCE, path=path))["result"]["module_source"]
    source = combined.pop("source")
    assert combined == page
    assert base64.b64decode(source["data"], validate=True) == FORM_BSL
    assert source["ref"] == dict(snapshot=asdict(g.snapshot), layer_id="base", relative_path=module,
                                 raw_sha256=identity["sha256"])
    assert source["raw_sha256"] == identity["sha256"] and source["size_bytes"] == len(FORM_BSL)
    assert "verification" not in page
    mcp.validate_arguments(TOOL, ARGS | {"query": "inputs", "path": path},
                           scope=mcp.McpScope(PROJECT, [TOOL], (lib, digest, cache)))
    assert cli.main([*args[:-3], "inputs", "--path", path]) == 0
    verified = json.loads(capsys.readouterr().out)["result"]["semantic"]
    assert verified == write(installed, sdk(installed, query="inputs", path=path))["result"]["semantic"]
    assert verified == page | {"verification": dict(schema=1, scope="verified-retained-sources-v1",
        files=len(g.contents), bytes=other_bytes + len(FORM_BSL), module_bytes=len(FORM_BSL),
        source_set_id=source_set["source_set_id"], write_allowed=False, live_verified=False)}
    assert cli.main(["module-source", *args[1:-4], "--path", path, "--verify-inputs"]) == 0
    joint = json.loads(capsys.readouterr().out)["result"]["module_source"]
    assert joint == verified | {"source": source}
    assert joint == write(installed, sdk(installed, tool=MODULE_SOURCE, path=path, verify_inputs=True))["result"]["module_source"]
    for bad in ({"name": "Item"}, {"offset": 1}, {"metadata_type":"Form"}, {"layer":"base"}):
        assert "error" in write(installed, sdk(installed, query="identity", path=path, **bad))
        assert "error" in write(installed, sdk(installed, query="inputs", path=path, **bad))
    held = sdk(installed, query="inputs", path=path)
    withheld = sdk(installed, query="identity", path=path)
    with g.state.transaction(g.owner, write=True) as tx:
        revoke_membership(tx, g.principal)
    assert "error" in write(installed, held)
    assert "error" in write(installed, sdk(installed, query="inputs", path=path))
    assert "error" in write(installed, withheld)
    assert "error" in write(installed, sdk(installed, query="identity", path=path))


@native
@pytest.mark.parametrize("installed", [BOUND_FORM], indirect=True)
def test_verify_inputs_refuses_old_abi_one_without_changing_identity(installed, monkeypatch):
    from rentgen_core import local
    _, _, (lib, digest, _) = installed
    module = local._semantic_module(lib, digest)
    legacy = SimpleNamespace(ABI=1, identity=module.identity)
    monkeypatch.setattr(local, "_semantic_module", lambda *_: legacy)
    path = "base/" + FORM_MODULE
    assert "verification" not in write(installed, sdk(installed, query="identity", path=path))["result"]["semantic"]
    refused = write(installed, sdk(installed, query="inputs", path=path))
    assert refused["error"]["code"] == "SEMANTIC_MODULE_UNAVAILABLE" and "result" not in refused
    refused = write(installed, sdk(installed, tool=MODULE_SOURCE, path=path, verify_inputs=True))
    assert refused["error"]["code"] == "SEMANTIC_MODULE_UNAVAILABLE" and "result" not in refused


@native
@pytest.mark.parametrize("installed", [BOUND_FORM], indirect=True)
def test_verify_inputs_reopens_all_sources_and_refuses_a_damaged_peer(installed, monkeypatch):
    g, _, (_, _, cache) = installed
    path = "base/" + FORM_MODULE
    page = write(installed, sdk(installed, query="identity", path=path))["result"]["semantic"]
    image, = cache.glob("*.rgs")
    saved = image.read_bytes()
    reads = []
    corrupt_transport = False
    original = posix._PosixSnapshotSession.read_source

    def read(session, ref):
        reads.append((session, ref.relative_path))
        data = original(session, ref)
        if corrupt_transport and ref.relative_path == MODULE:
            return bytes([data[0] ^ 1]) + data[1:]
        return data

    monkeypatch.setattr(posix._PosixSnapshotSession, "read_source", read)
    checked = write(installed, sdk(installed, query="inputs", path=path))["result"]["semantic"]
    assert checked["source_set"] == page["source_set"] and checked["reused"] == 0
    assert sorted(p for _, p in reads) == sorted(g.contents)
    session = reads[0][0]
    assert all(s is session for s, _ in reads) and session._phase == "closed" and not session._buffers
    assert MODULE != FORM_MODULE and len(g.contents[MODULE]) > 0
    # Exercise Rust after the POSIX session has checked its private copy.
    corrupt_transport = True
    reads.clear()
    refusal = write(installed, sdk(installed, query="inputs", path=path))
    assert "error" in refusal and "result" not in refusal
    assert any(name == MODULE for _, name in reads)
    assert reads[0][0]._phase == "closed" and not reads[0][0]._buffers
    refusal = write(installed, sdk(installed, tool=MODULE_SOURCE, path=path, verify_inputs=True))
    assert "error" in refusal and "result" not in refusal
    # Damage on disk must abort the session before its first read_source.
    corrupt_transport = False
    reads.clear()
    (g.path / "sources" / "base" / MODULE).write_bytes(b"x" * len(g.contents[MODULE]))
    refusal = write(installed, sdk(installed, query="inputs", path=path))
    assert "error" in refusal and "result" not in refusal and not reads
    assert image.read_bytes() == saved


@native
@pytest.mark.parametrize("installed", [
    ("unknown", {"Documents/Order.xml": OWNER_XML, "Documents/Order/Forms/Item.xml": FORM_XML,
                 FORM_MODULE: FORM_BSL}),
    ("designer_xml", {"Documents/Order.xml": OWNER_XML, "Documents/Order/Forms/Item.xml":
                      FORM_XML.replace(FORM_ID.upper().encode(), OWNER_ID.encode()), FORM_MODULE: FORM_BSL}),
    ("designer_xml", {"Documents/Order.xml": OWNER_XML.replace(b"Item", b"Other"),
                      "Documents/Order/Forms/Item.xml": FORM_XML, FORM_MODULE: FORM_BSL}),
], indirect=True)
def test_module_identity_no_partial_result_for_ambiguous_or_unconfirmed_inputs(installed):
    assert "error" in write(installed, sdk(installed, tool=MODULE_SOURCE, path="base/" + FORM_MODULE))
    result = write(installed, sdk(installed, query="identity", path="base/" + FORM_MODULE))
    assert "error" in result and "result" not in result


@native
@pytest.mark.parametrize("installed", [
    (fmt, {"CommonModules/Caller/Ext/Module.bsl": FORM_BSL}) for fmt in ("unknown", "designer_xml")
], indirect=True)
def test_module_identity_cli_refuses_path_without_descriptor(installed, monkeypatch, capsys):
    from rentgen_core import resolver
    g, runtime, (lib, digest, cache) = installed
    if sys.platform == "darwin":
        monkeypatch.setattr(resolver, "sys", SimpleNamespace(platform="linux"))
    monkeypatch.setattr(cli, "current_local_principal", lambda: g.principal)
    args = ["semantic-query", "--registry", str(runtime.registry_path), "--project", PROJECT,
            "--snapshot", g.snapshot.snapshot_id, "--semantic-module", str(lib),
            "--semantic-sha256", digest, "--semantic-cache", str(cache), "--query", "identity",
            "--path", "base/CommonModules/Caller/Ext/Module.bsl"]
    assert cli.main(args) == 2
    reply = json.loads(capsys.readouterr().out)
    assert reply["error"]["code"] == "SEMANTIC_INVALID_SOURCE" and "result" not in reply


@native
@pytest.mark.parametrize("installed,term,kind", [
    (("designer_xml", {"Documents/Order.xml": DOC}), "delivery date", "Document"),
    (("edt", {"Catalogs/Products/Products.mdo": EDT}), "partno", "Catalog"),
], indirect=["installed"])
def test_metadata_search_matches_existing_contract_and_mcp_reopens(installed, term, kind, monkeypatch, capsys):
    from rentgen_core import resolver
    g, runtime, (lib, digest, cache) = installed
    if sys.platform == "darwin":
        monkeypatch.setattr(resolver, "sys", SimpleNamespace(platform="linux"))
    monkeypatch.setattr(cli, "current_local_principal", lambda: g.principal)
    common = ["--registry", str(runtime.registry_path), "--project", PROJECT,
              "--snapshot", g.snapshot.snapshot_id, "--layer", "base", "--type", kind]
    assert cli.main(["metadata-search", *common, "--query", term]) == 0
    old = json.loads(capsys.readouterr().out)["result"]
    assert old["total_matches"] == 1
    args = ["semantic-query", *common, "--semantic-module", str(lib), "--semantic-sha256", digest,
            "--semantic-cache", str(cache), "--query", "metadata", "--name", term]
    from rentgen_core._posix_snapshot_session import _PosixSnapshotSession
    monkeypatch.syspath_prepend(str(Path(__file__).resolve().parents[2] / "scripts/verification/editor_workbench"))
    from semantic_probe import count_session_calls
    before = sys.getprofile()
    counted = count_session_calls(cli.main, args, _PosixSnapshotSession)
    assert sys.getprofile() is before
    assert counted["counts"] == {"__enter__": 1, "__exit__": 1, "read_source": 1}
    page = counted["result"]["semantic"]
    assert page["profile"] == "metadata-descriptors-v1" and page["scanned"] == 1 and page["reused"] == 0
    assert page["total_matches"] == 1 and page["fields"] == 1
    row, expected = page["rows"][0], old["objects"][0]
    assert row["path"] == "base/" + expected["source_ref"]["relative_path"]
    assert row["sha256"] == expected["source_ref"]["raw_sha256"]
    for key in ["type", "name", "synonym", "observed_uuid", "uuid_status", "matched_field"]:
        assert row.get(key) == expected.get(key)
    frame = sdk(installed, query="metadata", name=term, layer="base", metadata_type=kind)
    assert write(installed, frame)["result"]["semantic"] == page | {"scanned": 0, "reused": 1}
    for bad in [dict(query="metadata", path="base/a.xml"), dict(query="metadata", layer="other"),
                dict(query="summary", layer="base"), dict(query="handlers", metadata_type="Document")]:
        assert "error" in write(installed, sdk(installed, **bad))
    with g.state.transaction(g.owner, write=True) as tx:
        revoke_membership(tx, g.principal)
    assert "error" in write(installed, frame)


@native
@pytest.mark.parametrize("installed", [{"Catalogs/Products/Products.mdo": EDT}], indirect=True)
def test_metadata_requires_an_explicit_edt_declaration(installed):
    page = write(installed, sdk(installed, query="metadata"))["result"]["semantic"]
    assert page["total_matches"] == 0 and page["completeness"] == "partial"
    assert page["layers"][0]["reason"] == "edt_not_declared"


@native
@pytest.mark.parametrize("installed", [{"Documents/Order.xml": DOC}], indirect=True)
def test_removed_descriptor_cannot_survive_a_snapshot_switch(monkeypatch, installed, make_generation):
    first, runtime, config = installed
    second = make_generation()
    original = posix._PosixSnapshotSession.read_source
    reads = []

    def count(self, ref):
        reads.append(ref.relative_path)
        return original(self, ref)

    monkeypatch.setattr(posix._PosixSnapshotSession, "read_source", count)
    # Both fixtures use the same project identifier and cache scope. Only the
    # selected registered catalog is eligible to supply retained descriptors.
    for g, matches, scans in [(first, 1, 1), (first, 1, 0), (second, 0, 0), (first, 1, 1)]:
        with _sqlite.transaction(runtime.registry_path, write=True) as db:
            db.execute("UPDATE projects SET state_root = ? WHERE project_id = ?", (str(g.root), PROJECT))
        item = g, runtime, config
        page = write(item, sdk(item, query="metadata", name="DueDate"))["result"]["semantic"]
        assert page["snapshot"] == g.snapshot.snapshot_id
        assert page["total_matches"] == matches and page["scanned"] == scans
        assert page["reused"] == matches - scans
        assert page["completeness"] == ("supported_layer_inventory" if matches else "partial")
    assert reads == ["Documents/Order.xml"] * 2


def batch_refs(g):
    return [{"snapshot": asdict(g.snapshot), "layer_id": "base", "relative_path": path,
             "raw_sha256": hashlib.sha256(raw).hexdigest()} for path, raw in reversed(list(g.contents.items()))]


def private_launcher(tmp_path, *, server=False, root=None):
    if root is None:
        root = Path(__file__).resolve().parents[2]
    launcher = tmp_path / ("fixture_mcp.py" if server else "fixture_cli.py")
    launcher.write_text(f"""import sys
from types import SimpleNamespace
sys.path.insert(0, {str(root)!r})
from rentgen_core import capabilities, resolver, {"stdio_mcp" if server else "cli"} as entry
from rentgen_core.context import Principal
capabilities._platform = "linux"
resolver.sys = SimpleNamespace(platform="linux")
entry.current_local_principal = lambda **kwargs: Principal("reader","local_os")
raise SystemExit(entry.main(sys.argv[1:]))
""", encoding="utf-8")
    return launcher


@native
@pytest.mark.parametrize("installed", [BOUND_FORM], indirect=True)
def test_retained_selection_rechecks_reader_after_listing_and_regrant(installed, tmp_path):
    """Real membership changes between standalone CLI reads, with a warm index."""
    from project_access_test_support import grant_membership

    g, runtime, (lib, digest, cache) = installed
    launcher = private_launcher(tmp_path)
    assert g.owner != g.principal
    path = "base/" + FORM_MODULE
    commands = [
        ["source-list", "--kind", "module", "--limit", "100"],
        ["source-read", "--layer", "base", "--path", FORM_MODULE, "--base64"],
        ["module-source", "--path", path, "--semantic-module", str(lib),
         "--semantic-sha256", digest, "--semantic-cache", str(cache)],
    ]

    def invoke(command, *, denied=False):
        proc = subprocess.run([sys.executable, "-I", "-B", "-X", "utf8", launcher, *command,
                               "--registry", str(runtime.registry_path), "--project", PROJECT,
                               "--snapshot", g.snapshot.snapshot_id],
                              cwd=tmp_path, capture_output=True, timeout=30)
        reply = json.loads(proc.stdout)
        assert not proc.stderr and proc.returncode == (2 if denied else 0), reply.get("error", {}).get("code")
        if denied:
            assert reply["error"]["code"] == "PROJECT_FORBIDDEN"
            assert "result" not in reply and base64.b64encode(FORM_BSL) not in proc.stdout
            return None
        return reply["result"]

    listing, row, page = map(invoke, commands)
    assert row["ref"] in [entry["ref"] for entry in listing["entries"]]
    assert row == page["module_source"]["source"]
    pin = page["module_source"]["module_input_id"]
    assert pin and base64.b64decode(row["data"], validate=True) == FORM_BSL
    assert invoke(commands[0]) == listing
    pending = sdk(installed, tool=MODULE_SOURCE, path=path)
    with g.state.transaction(g.owner, write=True) as tx:
        revoke_membership(tx, g.principal)
    for command in reversed(commands):
        invoke(command, denied=True)
    for frame in [pending, sdk(installed, tool=MODULE_SOURCE, path=path)]:
        refused = write(installed, frame)
        assert "error" in refused and "result" not in refused
    with g.state.transaction(g.owner, write=True) as tx:
        grant_membership(tx, g.principal, {"project:read"})
    assert invoke(commands[0]) == listing
    assert invoke(commands[1]) == row
    reopened = invoke(commands[2])["module_source"]
    assert reopened["source"] == row and reopened["module_input_id"] == pin
    assert write(installed, sdk(installed, tool=MODULE_SOURCE, path=path))["result"]["module_source"] == reopened


@native
@pytest.mark.parametrize("installed", [{"private.bsp": "\ufeff// 🎯TargetTarget\r\n//target".encode()}], indirect=True)
def test_literal_in_comments_calls_and_definitions_is_not_a_symbol_binding(installed):
    g, _, _ = installed
    response = write(installed, sdk(installed, query="text", name="Target"))
    assert "result" in response, response.get("error", {}).get("code")
    page = response["result"]["semantic"]
    assert page["profile"] == "module-literal-v1" and page["total_matches"] == 4
    assert page["query_sha256"] == hashlib.sha256(b"Target").hexdigest()
    assert page["next_offset"] is None and page["scanned"] == page["modules"] == 3
    coords = []
    for row in page["rows"]:
        assert set(row) == {"kind", "path", "sha256", "line", "column", "length"}
        assert row["kind"] == "text" and row["length"] == 6
        path = row["path"].removeprefix("base/")
        assert row["sha256"] == hashlib.sha256(g.contents[path]).hexdigest()
        coords.append((path, row["line"], row["column"]))
    assert coords == [("CommonModules/Callee/Ext/Module.bsl", 1, 11),
                      (MODULE, 2, 8), ("private.bsp", 1, 5), ("private.bsp", 1, 11)]
    remaining = write(installed, sdk(installed, query="text", name="Target", offset=2))["result"]["semantic"]
    assert remaining["rows"] == page["rows"][2:] and remaining["reused"] == 3 and remaining["scanned"] == 0
    symbols = write(installed, sdk(installed, query="definitions", name="Target"))["result"]["semantic"]
    assert [row["kind"] for row in symbols["rows"]] == ["definition"]
    for change in [{}, {"name": " "}, {"name": "x\n"}, {"name": "я"*129}, {"name": "x", "path": MODULE},
                   {"name": "x", "layer": "base"}, {"name": "Target", "offset": 5}]:
        assert "error" in write(installed, sdk(installed, query="text", **change))
    withheld = sdk(installed, query="text", name="Target")
    with g.state.transaction(g.owner, write=True) as tx:
        revoke_membership(tx, g.principal)
    assert "error" in write(installed, withheld)


@native
@pytest.mark.parametrize("installed", [{f"Page{i}.bsl": "// 😀ИскомыйТекст\r\n".encode()*50
                                        for i in range(10)}], indirect=True)
def test_literal_pages_share_verified_module_counts_across_cli_and_sdk(installed, monkeypatch, capsys):
    from rentgen_core import resolver
    g, runtime, (lib, digest, cache) = installed
    if sys.platform == "darwin":
        monkeypatch.setattr(resolver, "sys", SimpleNamespace(platform="linux"))
    monkeypatch.setattr(cli, "current_local_principal", lambda: g.principal)
    term = "ИскомыйТекст"
    args = ["semantic-query", "--registry", str(runtime.registry_path), "--project", PROJECT,
            "--snapshot", g.snapshot.snapshot_id, "--semantic-module", str(lib),
            "--semantic-sha256", digest, "--semantic-cache", str(cache), "--query", "text", "--name", term]
    assert cli.main(args) == 0
    first = json.loads(capsys.readouterr().out)["result"]["semantic"]
    assert first["next_offset"] == 200 and first["total_matches"] == 500
    reads = []
    original = posix._PosixSnapshotSession.read_source

    def count(self, ref):
        reads.append(ref.relative_path)
        return original(self, ref)

    monkeypatch.setattr(posix._PosixSnapshotSession, "read_source", count)
    second = write(installed, sdk(installed, query="text", name=term, offset=200))["result"]["semantic"]
    assert reads == [f"Page{i}.bsl" for i in range(4, 8)]
    assert second["read_modules"] == 4 and second["next_offset"] == 400
    reads.clear()
    assert cli.main([*args, "--offset", "400"]) == 0
    last = json.loads(capsys.readouterr().out)["result"]["semantic"]
    assert reads == ["Page8.bsl", "Page9.bsl"] and last["next_offset"] is None
    rows = first["rows"] + second["rows"] + last["rows"]
    assert [(r["path"], r["line"], r["column"]) for r in rows] == [
        (f"base/Page{i}.bsl", line, 5) for i in range(10) for line in range(1, 51)]
    withheld = sdk(installed, query="text", name=term, offset=400)
    with g.state.transaction(g.owner, write=True) as tx:
        revoke_membership(tx, g.principal)
    assert "error" in write(installed, withheld)
    assert "error" in write(installed, sdk(installed, query="text", name=term, offset=200))


@native
@pytest.mark.parametrize("layer,expected_id", [
    ("base","adc52bb8-354f-427a-9de7-0e6dc8114a01"),
    ("addon","adc52bb8-354f-427a-9de7-0e6dc8114a02"),
    ("edt","512b3395-962c-45c1-873c-999123d430c9"),
])
def test_installed_host_sources_have_matching_descriptors_in_real_scoped_sdk(
        tmp_path, monkeypatch, make_generation, layer, expected_id):
    """Read the actual editor test documents through independent CLI and SDK processes.

    One POSIX layer per fixture. The installed host checks cross-layer selection.
    """
    from scripts.verification.editor_workbench.fixture import write_sources
    monkeypatch.syspath_prepend(str(Path(__file__).resolve().parents[2] / "scripts/verification/editor_workbench"))
    from semantic_probe import sdk as through_stdio
    source = tmp_path / "source"
    write_sources(source)
    root = source / layer
    inputs = {file.relative_to(root).as_posix(): file.read_bytes() for file in root.rglob("*") if file.is_file()}
    fmt = "edt" if layer == "edt" else "designer_xml"
    g, runtime, (lib, digest, cache) = owned_installation(tmp_path, monkeypatch, make_generation, (fmt, inputs))
    module = next(key for key in inputs if "/Forms/" in key and key.endswith("Module.bsl"))
    path = "base/" + module
    pin = g.snapshot.snapshot_id
    opts = ["--registry", str(runtime.registry_path), "--semantic-module", str(lib),
            "--semantic-sha256", digest, "--semantic-cache", str(cache)]
    cli_args = ["semantic-query", "--project", PROJECT, "--snapshot", pin, "--query", "identity",
                "--path", path, *opts]
    def invoke(*args):
        proc = subprocess.run([sys.executable, "-I", "-B", "-X", "utf8", private_launcher(tmp_path), *args],
                              cwd=tmp_path, capture_output=True, check=True, timeout=60)
        assert not proc.stderr
        return json.loads(proc.stdout)["result"]

    first = invoke(*cli_args)["semantic"]
    assert (first["scanned"], first["reused"]) == ({"base": 3, "addon": 2, "edt": 2}[layer], 0)
    assert first["identity"]["object"]["uuid"] == expected_id
    assert first["identity"]["sha256"] == hashlib.sha256(inputs[module]).hexdigest()
    assert first["identities"] == (4 if layer == "base" else 3)
    term = "EdtProducts" if layer == "edt" else "Срок поставки"
    common = ["--project", PROJECT, "--snapshot", pin]
    old = invoke("metadata-search", *common, *opts[:2], "--query", term)
    page = invoke("semantic-query", *common, *opts, "--query", "metadata", "--name", term)["semantic"]
    assert page["completeness"] == "supported_layer_inventory"
    assert page["scanned"] == (1 if layer == "addon" else 2)
    assert old["total_matches"] == page["total_matches"] == 1
    row, expected = page["rows"][0], old["objects"][0]
    assert row["path"] == "base/" + expected["source_ref"]["relative_path"]
    assert row["sha256"] == expected["source_ref"]["raw_sha256"]
    for key in ("type", "name", "synonym", "observed_uuid", "uuid_status", "matched_field"):
        assert row.get(key) == expected.get(key)

    async def run():
        async with asyncio.timeout(90):
            entrypoint = [str(private_launcher(tmp_path,server=True))]
            evidence = await through_stdio([PROJECT,pin,path,*opts], identity=True, entrypoint=entrypoint)
            combined = await through_stdio([PROJECT,pin,path,*opts], module_source=True, entrypoint=entrypoint)
            verified = await through_stdio([PROJECT,pin,path,*opts], module_source=True,
                                           verify_inputs=True, entrypoint=entrypoint)
            check = await through_stdio([PROJECT,pin,path,*opts], identity=True,
                                        verify_inputs=True, entrypoint=entrypoint)
            return evidence, combined, verified, check
    reopened, joint, verified, check = asyncio.run(run())
    parsed = 1 if layer == "edt" else 2
    assert reopened == first | {"scanned": parsed, "reused": first["scanned"] - parsed}
    row = joint.pop("source")
    assert joint == reopened
    assert base64.b64decode(row["data"], validate=True) == inputs[module]
    assert row["ref"]["relative_path"] == module and row["raw_sha256"] == first["identity"]["sha256"]
    assert verified == check | {"source": row}
    assert verified["source_set"] == first["source_set"] and verified["reused"] == 0
    assert verified["verification"]["bytes"] == sum(len(raw) for raw in g.contents.values())
    assert verified == invoke("module-source", *common, *opts, "--path", path, "--verify-inputs")["module_source"]


@native
@pytest.mark.skipif(not os.environ.get("RENTGEN_TEST_BLOCK_PREVIEW"), reason="Rust block preview example required")
def test_saved_cli_draft_and_two_retained_module_identities_replay_in_rust(tmp_path, monkeypatch, make_generation):
    """Use fresh private CLI processes and the same Rust fixture as the separate timing control."""
    from shutil import copytree
    from uuid import uuid4
    from project_access_test_support import grant_membership
    from rentgen_core.snapshots import SnapshotLayer

    engine = os.environ["RENTGEN_TEST_BLOCK_PREVIEW"]
    folder = tmp_path / "preview"
    subprocess.run([engine, "fixture", folder], check=True, capture_output=True, timeout=20)
    module = "CommonModules/Склад/Ext/Module.bsl"
    descriptor = ('<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses">'
                  '<CommonModule uuid="1779fb0b-402b-4da9-ae35-b3d5c5d22fff">'
                  '<Properties><Name>Склад</Name></Properties></CommonModule></MetaDataObject>').encode()
    objects = {"CommonModules/Склад.xml": descriptor, module: (folder / "base").read_bytes()}
    fmt = "designer_xml"
    first, runtime, (lib, digest, cache) = owned_installation(tmp_path, monkeypatch, make_generation, (fmt, objects))
    with first.state.transaction(first.owner, write=True) as tx:
        grant_membership(tx, first.principal, {"project:read", "source:edit"})
    launcher = private_launcher(tmp_path)

    def invoke(*args):
        p = subprocess.run([sys.executable, "-I", "-B", "-X", "utf8", launcher, *args,
                            "--registry", str(runtime.registry_path), "--project", PROJECT],
                           cwd=tmp_path, capture_output=True, timeout=60)
        response = json.loads(p.stdout)
        assert p.returncode == 0 and not p.stderr, response.get("error", {}).get("code")
        return response["result"]

    def observed(g):
        pin = g.snapshot.snapshot_id
        data = invoke("source-read", "--snapshot", pin, "--layer", "base", "--path", module, "--base64")
        page = invoke("semantic-query", "--snapshot", pin, "--query", "identity", "--path", "base/" + module,
                      "--semantic-module", str(lib), "--semantic-sha256", digest, "--semantic-cache", str(cache))
        identity = page["semantic"]["identity"]
        joint = invoke("module-source", "--snapshot", pin, "--path", "base/" + module,
                       "--semantic-module", str(lib), "--semantic-sha256", digest,
                       "--semantic-cache", str(cache))["module_source"]
        assert joint.pop("source") == data and joint == page["semantic"]
        assert joint["source_set"]["files"] == len(g.contents) == 5
        assert joint["source_set"]["layers"] == 1
        assert identity["object"]["sha256"] == hashlib.sha256(descriptor).hexdigest()
        return data["ref"], identity, base64.b64decode(data["data"], validate=True)

    ref, original, before = observed(first)
    ref_file = folder / "ref.json"
    ref_file.write_text(json.dumps(ref), "utf-8")
    proposal = invoke("proposal-create", "--snapshot", first.snapshot.snapshot_id, "--source-ref-json", ref_file,
                      "--replacement-file", folder / "current")["proposal"]
    proposal_file = folder / "proposal.json"
    proposal_file.write_text(json.dumps(proposal), "utf-8")
    draft_id, operation_id = str(uuid4()), str(uuid4())
    receipt = invoke("draft-save", "--draft-id", draft_id, "--operation-id", operation_id,
                     "--snapshot", first.snapshot.snapshot_id, "--expected-revision", "0",
                     "--proposal-json", proposal_file, "--title", "Два изменения")
    second = make_generation(extra=objects | {module: (folder / "upstream").read_bytes()}, source_format=fmt)
    copytree(second.path, first.root / second.catalog.generation_relpath)
    with first.state.transaction(first.owner, write=True) as tx:
        tx.commit_publication(expected_head=tx.get_project_head(), catalog=second.catalog,
                              layers=(SnapshotLayer("base", 0, "base", None, "unresolved", fmt),),
                              operation_id=str(uuid4()))
    head = invoke("project-head")
    assert head["snapshot"] == asdict(second.snapshot)
    assert observed(first) == (ref, original, before)
    new_ref, incoming, latest = observed(second)
    saved = invoke("draft-get", "--draft-id", draft_id, "--revision", "1")
    assert saved["receipt"] == receipt and receipt["source_ref"] == ref
    replacement = saved["proposal"]["replacement"]
    local = base64.b64decode(replacement["base64"], validate=True)
    header = dict(base=original, upstream=incoming, source_ref=ref, upstream_ref=new_ref, head=head,
                  proposal_content_id=receipt["proposal_content_id"],
                  draft=dict(draft_id=draft_id, revision=receipt["revision"], operation_id=receipt["operation_id"],
                             sha256=replacement["raw_sha256"]), sizes=list(map(len, (before, local, latest))))
    for name, raw in (("base", before), ("current", local), ("upstream", latest)):
        assert (folder / name).read_bytes() == raw
    (folder / "header.json").write_text(json.dumps(header), "utf-8")
    result = subprocess.run([engine, "measure", folder], check=True, capture_output=True, timeout=20)
    assert json.loads(result.stdout)["sha256"] == hashlib.sha256((folder / "expected").read_bytes()).hexdigest()
    assert invoke("project-head") == head
    assert invoke("draft-history", "--draft-id", draft_id)["items"] == [receipt]


@native
@pytest.mark.parametrize("installed", [{"Documents/Order.xml": DOC}], indirect=True)
def test_real_sdk_uses_project_scoped_stdio_and_reopens_cli_pages(installed, monkeypatch, tmp_path):
    """Run the same SDK probe as on Windows using the private POSIX fixture."""
    monkeypatch.syspath_prepend(str(Path(__file__).resolve().parents[2] / "scripts/verification/editor_workbench"))
    from semantic_probe import sdk as through_stdio

    g, runtime, (lib, digest, cache) = installed
    opts = ["--registry", str(runtime.registry_path), "--semantic-module", str(lib),
            "--semantic-sha256", digest]
    pin = g.snapshot.snapshot_id
    cli_args = ["semantic-query", "--project", PROJECT, "--snapshot", pin, "--query", "metadata",
                "--name", "delivery", *opts, "--semantic-cache", str(cache)]
    proc = subprocess.run([sys.executable, "-I", "-B", "-X", "utf8", private_launcher(tmp_path), *cli_args],
                          cwd=tmp_path, capture_output=True, check=True, timeout=60)
    assert not proc.stderr
    expected = json.loads(proc.stdout)["result"]["semantic"]
    assert expected["scanned"] == expected["total_matches"] == 1
    entrypoint = [str(private_launcher(tmp_path, server=True))]

    async def run():
        async with asyncio.timeout(90):
            page = await through_stdio([PROJECT, pin, "delivery", *opts, "--semantic-cache", str(cache)],
                                       metadata=True, entrypoint=entrypoint)
            assert page == expected | {"scanned": 0, "reused": 1}
            hits = await through_stdio([PROJECT, pin, "Target", *opts, "--semantic-cache", str(cache)],
                                       text=True, entrypoint=entrypoint)
            assert [row["kind"] for row in hits["rows"]] == ["text", "text"]
            assert hits["snapshot"] == pin and hits["modules"] == hits["scanned"] == 2
            refs = batch_refs(g)
            batch = await through_stdio([PROJECT, pin, json.dumps(refs), *opts], batch=True, entrypoint=entrypoint)
            assert [r["ref"] for r in batch["sources"]] == refs
            assert [base64.b64decode(r["data"], validate=True) for r in batch["sources"]] == [
                g.contents[ref["relative_path"]] for ref in refs]

    asyncio.run(run())


@pytest.mark.skipif(sys.platform != "darwin" or not os.environ.get("RENTGEN_TEST_PAIRED_SOURCES")
                    or not os.environ.get("RENTGEN_TEST_METADATA_ZIP"), reason="Opt-in pinned descriptor benchmark")
@native
def test_private_metadata_process_pairs(tmp_path, monkeypatch, make_generation):
    """Only a private POSIX storage fixture and fresh CLI dispatch, no installed host claim."""
    import zipfile
    from rentgen_core import metadata

    prefix = "Tasks-8c2a054484eb243989825f74d56b6855c3618dfb/src/cf/"
    descriptors = {}
    with Path(os.environ["RENTGEN_TEST_METADATA_ZIP"]).open("rb") as image:
        assert hashlib.file_digest(image, "sha256").hexdigest() == (
            "a73c99ceda45f5f21156d3f3d73431324da715bcc382a9b0cb8380f351930df7")
        with zipfile.ZipFile(image) as z:
            for member in z.infolist():
                relative = member.filename.removeprefix(prefix)
                if relative == member.filename or not metadata._candidate(relative):
                    continue
                assert member.file_size <= 4 * 1024**2 and relative not in descriptors
                assert "\\" not in relative and all(p not in {"", ".", ".."} for p in relative.split("/"))
                descriptors[relative] = z.read(member)
    assert len(descriptors) == 1938 and sum(map(len, descriptors.values())) == 12788190
    g, runtime, (lib, digest, cache) = owned_installation(
        tmp_path, monkeypatch, make_generation, ("designer_xml", descriptors))
    request = dict(snapshot=asdict(g.snapshot), term="Пользователь", candidates=1938, matches=55, cache=str(cache))
    compare = []
    if os.environ.get("RENTGEN_TEST_PRIOR_CORE") or os.environ.get("RENTGEN_TEST_PRIOR_MODULE"):
        root = Path(os.environ["RENTGEN_TEST_PRIOR_CORE"])
        old = Path(os.environ["RENTGEN_TEST_PRIOR_MODULE"])
        assert root.is_absolute() and (root / "rentgen_core" / "local.py").is_file()
        assert old.is_absolute() and old.name == "_rentgen_semantic.so"
        previous = tmp_path / "baseline"
        previous.mkdir(mode=0o700)
        compare = ["--sessions", private_launcher(previous, root=root), old, hashlib.sha256(old.read_bytes()).hexdigest()]
    result = subprocess.run([os.environ["RENTGEN_TEST_PAIRED_SOURCES"], *compare, "--metadata", sys.executable,
        private_launcher(tmp_path), runtime.registry_path, "fixture", lib, digest, json.dumps(request)],
        check=True, capture_output=True, timeout=720, cwd=tmp_path)
    data = json.loads(result.stdout)
    assert data["installed"] is False and data["identical_rows"] is True and not result.stderr
    assert data["matches"] == 55 and data["candidates"] == 1938
    assert data["module_sha256"] == digest and data["snapshot"] == g.snapshot.snapshot_id
    assert len(data["samples"]) == (24 if compare else 18)
    if compare:
        assert data["previous_module_sha256"] == compare[-1] and len(data["image_sha256"]) == 64
        assert set(data["medians"]) == {"before_cold", "before_reopen", "after_cold", "after_reopen"}
    (tmp_path / "measurements.json").write_bytes(result.stdout)
    print(data["medians"])


@native
@pytest.mark.skipif(sys.platform != "darwin" or not all(os.environ.get(key) for key in (
    "RENTGEN_TEST_PAIRED_SOURCES", "RENTGEN_TEST_PRIOR_CORE", "RENTGEN_TEST_PRIOR_MODULE")),
    reason="Opt-in comparison with prior module-source and retained source set support")
@pytest.mark.parametrize("size", [0, 32 * 1024**2])
def test_internal_input_pairs(tmp_path, monkeypatch, make_generation, size):
    extra = BOUND_FORM[1] | {"data/opaque.bin": b"\xff" * size}
    g, runtime, (lib, digest, cache) = owned_installation(
        tmp_path, monkeypatch, make_generation, ("designer_xml", extra))
    previous = tmp_path / "baseline"
    previous.mkdir(mode=0o700)
    root = Path(os.environ["RENTGEN_TEST_PRIOR_CORE"])
    old = Path(os.environ["RENTGEN_TEST_PRIOR_MODULE"])
    assert root.is_absolute() and (root / "rentgen_core" / "local.py").is_file()
    assert old.is_absolute() and old.name == "_rentgen_semantic.so"
    before = hashlib.sha256(old.read_bytes()).hexdigest()
    result = subprocess.run([os.environ["RENTGEN_TEST_PAIRED_SOURCES"], "--sessions",
        private_launcher(previous, root=root), old, before, "--input-checks", sys.executable,
        private_launcher(tmp_path), runtime.registry_path, lib, digest, PROJECT, g.snapshot.snapshot_id,
        "base/" + FORM_MODULE, cache], check=True, capture_output=True, timeout=720, cwd=tmp_path)
    data = json.loads(result.stdout)
    assert not result.stderr and data["method"] == "retained-inputs-posix-v1" and data["installed"] is False
    assert data["module_sha256"] == digest and data["prior_module_sha256"] == before
    assert data["verification"]["bytes"] == sum(len(f) for f in g.contents.values())
    assert data["verification"]["files"] == len(g.contents) and len(data["samples"]) == 24
    assert set(data["medians"]) == {"before", "ordinary", "joint", "separate"}
    assert not list((cache / "joint").iterdir())
    (tmp_path / "measurements.json").write_bytes(result.stdout)
    print(size, data["medians"])


@pytest.mark.skipif(sys.platform != "darwin" or not os.environ.get("RENTGEN_TEST_PAIRED_SOURCES"),
                    reason="Opt-in Darwin internal POSIX contract timing only")
@native
@pytest.mark.parametrize("installed", [None, {f"data{i}.bin": bytes([i])*196608 for i in range(4)}],
                         indirect=True, ids=["two_modules", "four_binary"])
def test_internal_posix_fresh_process_pairs(installed, tmp_path):
    """Exercise the same private POSIX fixture in fresh processes; no macOS adapter or installation."""
    g, runtime, (lib, digest, _) = installed
    launcher = private_launcher(tmp_path)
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
@pytest.mark.parametrize("route", [(False, None), (True, None), (False, "00000000-0000-4000-8000-000000000001")])
def test_batch_retains_only_selected_original_refs_during_read(installed, route):
    import gc
    import weakref
    from rentgen_core.local import _semantic_module
    from rentgen_core.sources import SourceEntry, SourceRef

    g, runtime, (lib, digest, _) = installed
    module = _semantic_module(lib, digest)
    identity = PROJECT, g.snapshot.snapshot_id
    paths = list(g.contents)
    assert len(paths) > 2
    wanted = [paths[-1], paths[0]]
    refs = [next(row for row in batch_refs(g) if row["relative_path"] == p) for p in wanted]
    weak, events = {}, []

    def entries():
        # Mint fresh references. The test deliberately does not keep this
        # inventory alive. Only the native transport owns the selected refs.
        events.append("inventory")
        result = []
        for path, raw in g.contents.items():
            ref = SourceRef(g.snapshot, "base", path, hashlib.sha256(raw).hexdigest())
            weak[path] = weakref.ref(ref)
            result.append(SourceEntry(ref, len(raw), None))
        return tuple(result)

    def read(ref):
        gc.collect()
        assert set(weak) == set(paths)
        assert {p for p, pointer in weak.items() if pointer() is not None} == set(wanted)
        assert weak[ref.relative_path]() is ref
        events.append(ref.relative_path)
        return g.contents[ref.relative_path]

    session = SimpleNamespace(entries=entries, read_source=read, checkpoint=lambda: events.append("checkpoint"))
    hooks = (lambda: events.append("exit"), lambda: events.append("authorize"), lambda: False)
    response = json.loads(module.sources(str(runtime.registry_path), identity, json.dumps(refs), route, session, hooks))
    page = response if not route[1] else response["result"]["source_batch"]
    assert [row["ref"] for row in page["sources"]] == refs
    assert [base64.b64decode(row["data"], validate=True) for row in page["sources"]] == [g.contents[p] for p in wanted]
    assert events == ["authorize", "inventory", *wanted, "checkpoint", "exit", "authorize"]
    gc.collect()
    assert all(pointer() is None for pointer in weak.values())


@native
@pytest.mark.parametrize("route", [(False, None), (True, None), (False, "00000000-0000-4000-8000-000000000001")])
def test_batch_uses_exact_source_spelling_across_python_and_rust(installed, route):
    from rentgen_core.local import _semantic_module

    g, runtime, (lib, digest, _) = installed
    module = _semantic_module(lib, digest)
    identity = PROJECT, g.snapshot.snapshot_id
    pin = asdict(g.snapshot)
    # These pairs share an index search key. Exact source references still
    # name different input bytes, including when only one is selected.
    names = ["Модули/Ёж.bsl", "модули/ёж.bsl", "e\u0301/Straße", "é/strasse", "🧾/Форма.bsl", "я" * 2174]
    contents = {name: bytes([n]) for n, name in enumerate(names)}
    requests = [dict(snapshot=pin, layer_id="base", relative_path=name,
                     raw_sha256=hashlib.sha256(contents[name]).hexdigest()) for name in names]
    reads = []

    class Text(str):
        pass

    def rows():
        return [SimpleNamespace(size_bytes=1, ref=SimpleNamespace(
            snapshot=g.snapshot, layer_id=Text("base"), relative_path=Text(r["relative_path"]),
            raw_sha256=Text(r["raw_sha256"]))) for r in requests]

    def read(ref):
        reads.append(ref.relative_path)
        return contents[ref.relative_path]

    session = SimpleNamespace(entries=rows, read_source=read, checkpoint=lambda: None)
    hooks = (lambda: None, lambda: None, lambda: False)
    for selected in (requests[::-1], requests[::2]):
        reads.clear()
        wire = module.sources(str(runtime.registry_path), identity, json.dumps(selected), route, session, hooks)
        answer = json.loads(wire)
        values = (answer["result"]["source_batch"] if route[1] else answer)["sources"]
        assert [row["ref"] for row in values] == selected
        assert reads == [r["relative_path"] for r in selected]
        assert [base64.b64decode(row["data"], validate=True) for row in values] == [contents[k] for k in reads]


@native
def test_batch_checks_even_unrequested_rows_and_counts_before_read(installed):
    from rentgen_core.local import _semantic_module

    g, runtime, (lib, digest, _) = installed
    module = _semantic_module(lib, digest)
    identity = PROJECT, g.snapshot.snapshot_id
    refs = batch_refs(g)
    valid, peer = refs[:2]
    calls = []

    def row(ref):
        value = dict(ref, snapshot=SimpleNamespace(**ref["snapshot"]))
        return SimpleNamespace(ref=SimpleNamespace(**value), size_bytes=len(g.contents[peer["relative_path"]]))

    class Rows(list):
        difference = 0

        def __len__(self):
            return super().__len__() + self.difference

    requested = row(valid)
    requested.size_bytes = len(g.contents[valid["relative_path"]])
    other = row(peer)
    hooks = (lambda: calls.append("exit"), lambda: None, lambda: False)
    for neighbor, difference, expected in [
        ([other, other], 0, "SEMANTIC_INVALID_SOURCE"),
        ([other, requested], 0, "SEMANTIC_INVALID_SOURCE"),
        ([row(dict(peer, raw_sha256="g" * 64))], 0, "SEMANTIC_INVALID_SOURCE"),
        ([row(dict(peer, raw_sha256="A" * 64))], 0, "SEMANTIC_INVALID_SOURCE"),
        ([row(dict(peer, raw_sha256="a" * 63))], 0, "SEMANTIC_INVALID_SOURCE"),
        ([row(dict(peer, raw_sha256="1" * 63 + "F"))], 0, "SEMANTIC_INVALID_SOURCE"),
        ([row(dict(peer, raw_sha256="a" * 62 + "я"))], 0, "SEMANTIC_INVALID_SOURCE"),
        ([row(dict(peer, raw_sha256="a" * 65))], 0, "SEMANTIC_INVALID_SOURCE"),
        ([row(dict(peer, raw_sha256="a" * 31 + "\0" + "0" * 32))], 0, "SEMANTIC_INVALID_SOURCE"),
        ([row(dict(peer, relative_path="я" * 2174 + "x"))], 0, "SEMANTIC_INVALID_SOURCE"),
        ([row(dict(peer, relative_path="Модуль/../Документ"))], 0, "SEMANTIC_INVALID_SOURCE"),
        ([row(dict(peer, relative_path="a\0b"))], 0, "SEMANTIC_INVALID_SOURCE"),
        ([row(dict(peer, relative_path="a//b"))], 0, "SEMANTIC_INVALID_SOURCE"),
        ([row(dict(peer, relative_path="a\\b"))], 0, "SEMANTIC_INVALID_SOURCE"),
        ([row(dict(peer, relative_path="ё/É")), other, row(dict(peer, relative_path="ё/É"))],
         0, "SEMANTIC_INVALID_SOURCE"),
        ([row(dict(peer, layer_id="base/foreign"))], 0, "SEMANTIC_INVALID_SOURCE"),
        ([row(dict(peer, snapshot=dict(peer["snapshot"], manifest_hash="!" * 64)))], 0, "SEMANTIC_INVALID_SOURCE"),
        ([other], -1, "SEMANTIC_INVALID_SOURCE"),
        ([other], 1, "SEMANTIC_INVALID_SOURCE"),
        ([other], 100000, "SEMANTIC_LIMIT_EXCEEDED"),
    ]:
        rows = Rows([requested, *neighbor])
        rows.difference = difference
        session = SimpleNamespace(entries=lambda: rows, read_source=lambda ref: calls.append(ref),
                                  checkpoint=lambda: calls.append("checkpoint"))
        with pytest.raises(CoreError) as failure:
            module.sources(str(runtime.registry_path), identity, json.dumps([valid]), (False, None), session, hooks)
        assert failure.value.code == expected
        assert not calls


@native
@pytest.mark.parametrize("installed", [{f"Templates/M{i}.xml": bytes([65+i])*4096 for i in range(12)}], indirect=True)
def test_native_batch_holds_only_requested_bytes_but_checks_every_peer(installed, monkeypatch, capsys):
    g, runtime, (lib, digest, _) = installed
    refs = [row for row in batch_refs(g) if row["relative_path"].endswith(".bsl")]
    assert len(refs) == 2
    sessions = []
    enter = posix._PosixSnapshotSession.__enter__

    def record(self):
        active = enter(self)
        assert self._used == g.copied
        assert {key.relative_path for key in self._buffers} == {r["relative_path"] for r in refs}
        assert self._source_bytes == sum(len(g.contents[r["relative_path"]]) for r in refs)
        sessions.append(self)
        return active

    monkeypatch.setattr(posix._PosixSnapshotSession, "__enter__", record)
    monkeypatch.setattr(cli, "current_local_principal", lambda: g.principal)
    args = ["source-batch", "--registry", str(runtime.registry_path), "--project", PROJECT,
            "--snapshot", g.snapshot.snapshot_id, "--semantic-module", str(lib),
            "--semantic-sha256", digest, "--refs", json.dumps(refs)]
    assert cli.main(args) == 0
    output = json.loads(capsys.readouterr().out)["result"]["source_batch"]
    assert [v["ref"] for v in output["sources"]] == refs
    assert write(installed, sdk(installed, tool=BATCH, refs=refs))["result"]["source_batch"] == output
    assert len(sessions) == 2 and all(s._phase == "closed" and not s._buffers for s in sessions)
    (g.path / "sources/base/Templates/M9.xml").write_bytes(b"z"*4096)
    assert cli.main(args) != 0
    assert json.loads(capsys.readouterr().out)["error"]["code"] == "SNAPSHOT_CORRUPT"
    assert "error" in write(installed, sdk(installed, tool=BATCH, refs=refs))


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
@pytest.mark.parametrize("event,code", [
    pytest.param("ok", None, id="ok"),
    pytest.param("last_byte", "SEMANTIC_INVALID_SOURCE", id="last_byte"),
    pytest.param("close", "STATE_UNAVAILABLE", id="close"),
    pytest.param("cancel", "OPERATION_INTERRUPTED", id="cancel"),
    pytest.param("revoke", "PROJECT_FORBIDDEN", id="revoke"),
])
def test_native_batch_cli_publishes_only_after_verified_exit(installed, monkeypatch, event, code):
    g, runtime, (lib, digest, _) = installed
    ctx = runtime.state_context(g.principal, PROJECT)
    refs = batch_refs(g)
    paths = [r["relative_path"] for r in refs]
    assert len(paths) > 1 and g.contents[paths[-1]]
    request_id = "00000000-0000-4000-8000-000000000001"
    reads, exits = [], []
    read = posix._PosixSnapshotSession.read_source
    close = posix._PosixSnapshotSession.__exit__

    def observed(session, ref):
        data = read(session, ref)
        reads.append((session, ref.relative_path))
        # Damage only the last transport byte, after the POSIX reader verified it.
        if event == "last_byte" and ref.relative_path == paths[-1]:
            return data[:-1] + bytes([data[-1] ^ 1])
        return data

    def after_exit(session, *exc):
        result = close(session, *exc)
        exits.append(session)
        if event == "close":
            raise CoreError("STATE_UNAVAILABLE", "Close failed after releasing the session")
        if event == "revoke":
            with g.state.transaction(g.owner, write=True) as tx:
                revoke_membership(tx, g.principal)
        return result

    monkeypatch.setattr(posix._PosixSnapshotSession, "read_source", observed)
    monkeypatch.setattr(posix._PosixSnapshotSession, "__exit__", after_exit)

    def request():
        return runtime.source_batch(ctx, g.snapshot.snapshot_id, (lib, digest, None), json.dumps(refs),
                                    cli_id=request_id, cancelled=lambda: event == "cancel" and bool(exits))

    if code:
        with pytest.raises(CoreError) as failure:
            request()
        assert failure.value.code == code
    else:
        frame = request()
        scope = hashlib.sha256(f"semantic-v1\0{runtime.registry_path}\0{PROJECT}".encode()).hexdigest()
        rows = []
        for ref in refs:
            data = g.contents[ref["relative_path"]]
            rows.append(dict(ref=ref, raw_sha256=ref["raw_sha256"], size_bytes=len(data),
                             encoding="base64", data=base64.b64encode(data).decode()))
        page = dict(scope=scope, snapshot=g.snapshot.snapshot_id,
                    total_bytes=sum(row["size_bytes"] for row in rows), sources=rows)
        expected = dict(result=dict(source_batch=page), request_id=request_id)
        wire = json.dumps(expected, ensure_ascii=False, separators=(",", ":")).encode() + b"\n"
        assert type(frame) is bytes and frame == wire
    session, = exits
    assert [path for _, path in reads] == paths and all(s is session for s, _ in reads)
    assert session._phase == "closed" and not session._buffers and not session._directories


@native
@pytest.mark.parametrize("action", ["revoke", "extra_frame", "wrong_id", "wrong_family"])
@pytest.mark.parametrize("installed,command", [({}, "source-batch"), (BOUND_FORM, "module-source")],
                         indirect=["installed"])
def test_batch_cli_guards_the_exact_final_frame(installed, monkeypatch, capsys, action, command):
    g, runtime, (lib, digest, cache) = installed
    method = command.replace("-", "_")
    original = getattr(LocalRuntime, method)

    def after_read(*args, **kwargs):
        frame = original(*args, **kwargs)
        assert json.loads(frame)["request_id"] == kwargs["cli_id"]
        if action == "extra_frame":
            return frame + frame
        if action == "wrong_id":
            return frame.replace(kwargs["cli_id"].encode(), b"0"*36)
        if action == "wrong_family":
            other = b"module_source" if method == "source_batch" else b"source_batch"
            return frame.replace(method.encode(), other, 1)
        with g.state.transaction(g.owner, write=True) as tx:
            revoke_membership(tx, g.principal)
        return frame

    monkeypatch.setattr(LocalRuntime, method, after_read)
    monkeypatch.setattr(cli, "current_local_principal", lambda: g.principal)
    extra = (["--refs", json.dumps(batch_refs(g))] if command == "source-batch"
             else ["--path", "base/" + FORM_MODULE, "--semantic-cache", str(cache)])
    status = cli.main([command, "--registry", str(runtime.registry_path), "--project", PROJECT,
        "--snapshot", g.snapshot.snapshot_id, "--semantic-module", str(lib),
        "--semantic-sha256", digest, *extra])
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
def test_native_catalog_match_requires_the_project_pin_and_exact_sqlite_types(installed):
    from rentgen_core import local
    g, _, config = installed
    compare = local._semantic_module(*config[:2]).Checkpoints.same_catalog
    pin = g.snapshot.snapshot_id
    with g.state.transaction(g.principal) as tx:
        record = tx.get_snapshot(pin)
    fields = (record.snapshot.manifest_hash, record.source_digest, record.graph_hash,
              record.generation_relpath, record.manifest_version, record.published_at)
    assert compare(PROJECT, pin, record, fields)
    assert not compare("11111111-1111-4111-8111-111111111112", pin, record, fields)
    assert not compare(PROJECT, "f" * 64, record, fields)
    for row in [None, fields[:4], fields + (None,), list(fields),
                fields[:4] + (True,) + fields[5:], fields[:4] + (1.0,) + fields[5:],
                (fields[0].encode(),) + fields[1:], fields[:5] + (None,)]:
        assert not compare(PROJECT, pin, record, row)


@native
def test_every_native_checkpoint_reads_all_catalog_fields_but_decodes_only_changes(installed, monkeypatch):
    from rentgen_core.snapshots import SnapshotCatalogEntry
    decoded = []
    checkpoints = []
    active = []
    decode = SnapshotCatalogEntry.__post_init__
    original = posix._PosixSnapshotSession._checkpoint

    def observe(row):
        if active:
            decoded.append(row)
        return decode(row)

    def checkpoint(session):
        active.append(session)
        try:
            value = original(session)
            checkpoints.append(value)
            return value
        finally:
            active.pop()

    monkeypatch.setattr(SnapshotCatalogEntry, "__post_init__", observe)
    monkeypatch.setattr(posix._PosixSnapshotSession, "_checkpoint", checkpoint)
    assert write(installed, sdk(installed))["result"]["semantic"]["scanned"] == 2
    assert len(checkpoints) >= 2 * len(installed[0].contents)
    assert len(decoded) == 1
    assert all(value is decoded[0] for value in checkpoints)


@native
@pytest.mark.parametrize("field,changed", [
    ("manifest_hash", "a" * 64),
    ("source_digest", "b" * 64),
    ("graph_hash", "c" * 64),
    ("generation_relpath", "generations/b578ee17-9958-44c3-b9ae-48e13ba8b11a"),
    ("manifest_version", 2),
    ("published_at", "2022-04-19T17:27:12+00:00"),
    ("published_at", "no timestamp"),
])
def test_catalog_rechecks_match_the_older_reader_on_changes(installed, monkeypatch, field, changed):
    from rentgen_core import local
    g, runtime, config = installed
    module = local._semantic_module(*config[:2])
    pin = g.snapshot.snapshot_id
    with g.state.transaction(g.principal) as tx:
        original = tx.get_snapshot(pin)
    value = original.snapshot.manifest_hash if field == "manifest_hash" else getattr(original, field)
    assert value != changed
    before = posix._PosixSnapshotSession._entry

    def edited(reader):
        armed = []
        # The fixture schema disallows invalid manifest hashes and versions.
        # Supply these rows only via the SQLite result hook, after a real read.
        simulated = field in ("manifest_version", "manifest_hash")
        connect = sqlite3.connect

        def open_db(*args, **kwargs):
            db = connect(*args, **kwargs)
            def observe(cursor, row):
                if armed and tuple(c[0] for c in cursor.description) == (
                    "manifest_hash", "source_digest", "graph_hash", "generation_relpath",
                    "manifest_version", "published_at"):
                    changes = list(row)
                    changes[0 if field == "manifest_hash" else 4] = changed
                    return tuple(changes)
                return row
            db.row_factory = observe
            return db

        def change(session, ref):
            entry = before(session, ref)
            assert not armed
            armed.append(True)
            if simulated:
                return entry
            with _sqlite.transaction(g.state.path, write=True) as db:
                assert db.execute(f"UPDATE snapshots SET {field}=? WHERE snapshot_id=?",
                                  (changed, pin)).rowcount == 1
            return entry
        try:
            with monkeypatch.context() as m:
                if simulated:
                    m.setattr(sqlite3, "connect", open_db)
                m.setattr(posix._PosixSnapshotSession, "_entry", change)
                m.setattr(local, "_semantic_module", lambda *_: reader)
                with pytest.raises(CoreError) as failure:
                    runtime.semantic_query(runtime.state_context(g.principal, PROJECT), pin, config, ARGS)
                assert armed and not list(config[2].glob("*.rgs"))
                return failure.value.code
        finally:
            if not simulated:
                with _sqlite.transaction(g.state.path, write=True) as db:
                    assert db.execute(f"UPDATE snapshots SET {field}=? WHERE snapshot_id=?",
                                      (value, pin)).rowcount == 1

    control = edited(SimpleNamespace(ABI=1, query=module.query))
    assert control == edited(module)
    if (field, changed) not in [("manifest_version", 2), ("published_at", "no timestamp")]:
        assert control == "SNAPSHOT_CORRUPT"


@native
def test_snapshot_checks_reopen_transactions_without_reopening_wal(installed, monkeypatch):
    g, _, _ = installed
    connections = []
    transactions = []
    connect = sqlite3.connect

    def trace(path, *args, **kwargs):
        db = connect(path, *args, **kwargs)
        if str(path).startswith(g.state.path.as_uri() + "?"):
            statements = []
            db.set_trace_callback(statements.append)
            connections.append(db)
            transactions.append(statements)
        return db

    monkeypatch.setattr(sqlite3, "connect", trace)
    assert write(installed, sdk(installed))["result"]["semantic"]["scanned"] == 2
    checkpoints = [events for events in transactions if events.count("BEGIN") > 1]
    assert len(checkpoints) == 1
    checks = checkpoints[0]
    count = checks.count("BEGIN")
    assert count >= 2 * len(g.contents) and count == checks.count("COMMIT")
    assert checks.count("PRAGMA query_only=ON") == 1
    assert sum(" FROM snapshots WHERE " in sql for sql in checks) == count
    assert sum(" FROM membership_permissions " in sql for sql in checks) >= count
    for connection in connections:
        with pytest.raises(sqlite3.ProgrammingError, match="closed database"):
            connection.execute("SELECT 1")


@native
@pytest.mark.parametrize("change", ["mode", "symlink"])
def test_native_chain_stops_publication_after_a_retained_directory_changes(installed, monkeypatch, change):
    g, runtime, config = installed
    original = posix._PosixSnapshotSession._entry
    held = []
    moved = g.path.with_name("other")

    def changed(session, ref):
        entry = original(session, ref)
        if not held:
            held.extend(session._descriptor_caps)
            assert held and all(callable(cap._verify_chain) for cap in held)
            assert all(callable(cap._verify_private) == (sys.platform == "linux") for cap in held)
            assert all(callable(cap._verify_darwin) == (sys.platform == "darwin") for cap in held)
            if change == "mode":
                g.path.chmod(0o755)
            else:
                g.path.rename(moved)
                g.path.symlink_to(moved.name, target_is_directory=True)
        return entry

    monkeypatch.setattr(posix._PosixSnapshotSession, "_entry", changed)
    try:
        with pytest.raises(CoreError) as failure:
            runtime.semantic_query(runtime.state_context(g.principal, PROJECT),
                                   g.snapshot.snapshot_id, config, ARGS)
        assert failure.value.code == "SNAPSHOT_CORRUPT"
        assert held and all(cap._closed for cap in held)
        assert not list(config[2].glob("*.rgs"))
    finally:
        if g.path.is_symlink():
            g.path.unlink()
        if moved.is_dir():
            moved.rename(g.path)
        if change == "mode":
            g.path.chmod(0o700)


@native
@pytest.mark.parametrize("event,code", [
    ("revoke", "PROJECT_FORBIDDEN"), ("catalog", "SNAPSHOT_CORRUPT"),
    ("replace", "STATE_UNAVAILABLE"), ("link", "STATE_UNAVAILABLE"),
    ("-shm", "STATE_UNAVAILABLE"), ("-wal", "STATE_UNAVAILABLE"),
    ("cancel", "OPERATION_INTERRUPTED"),
])
def test_mid_read_checkpoint_refuses_disclosure_and_cache(installed, monkeypatch, event, code):
    g, runtime, config = installed
    pin = g.snapshot.snapshot_id
    original = posix._PosixSnapshotSession._entry
    readers = []

    def changed(session, ref):
        entry = original(session, ref)
        assert not readers and session._checkpoints is not None
        readers.append(session._checkpoints)
        path = g.state.path
        if event == "revoke":
            with g.state.transaction(g.owner, write=True) as tx:
                revoke_membership(tx, g.principal)
        elif event == "catalog":
            with _sqlite.transaction(path, write=True) as db:
                db.execute("UPDATE snapshots SET graph_hash=?", ("f" * 64,))
        elif event in {"-shm", "-wal"}:
            sidecar = Path(str(path) + event)
            sidecar.chmod(0o400)
        elif event in {"replace", "link"}:
            # Same path and contents, different namespace binding. Only our
            # private fixture is affected. Do not open the replacement in SQLite.
            old = path.rename(path.with_suffix(".old"))
            if event == "link":
                path.symlink_to(old.name)
            else:
                path.write_bytes(old.read_bytes())
                path.chmod(old.stat().st_mode & 0o777)
        return entry

    monkeypatch.setattr(posix._PosixSnapshotSession, "_entry", changed)
    with pytest.raises(CoreError) as failure:
        runtime.semantic_query(runtime.state_context(g.principal, PROJECT), pin, config, ARGS,
                               cancelled=lambda: event == "cancel" and bool(readers))
    assert len(readers) == 1 and failure.value.code == code
    assert not list(config[2].glob("*.rgs"))
    with pytest.raises(CoreError, match="binding changed"):
        readers[0].checkout(g.state.path, lambda *_: pytest.fail("Closed checkpoint reopened"))


@native
def test_reader_close_error_prevents_publishing_the_index(installed, monkeypatch):
    g, runtime, config = installed
    connect = sqlite3.connect
    failed = []

    class Reader(sqlite3.Connection):
        begins = 0

        def execute(self, sql, *args, **kwargs):
            self.begins += sql == "BEGIN"
            return super().execute(sql, *args, **kwargs)

        def close(self):
            super().close()
            if self.begins > 1:
                failed.append(self)
                raise sqlite3.OperationalError("close failed after releasing connection")

    def observed(path, *args, **kwargs):
        if str(path).startswith(g.state.path.as_uri() + "?"):
            kwargs["factory"] = Reader
        return connect(path, *args, **kwargs)

    monkeypatch.setattr(sqlite3, "connect", observed)
    with pytest.raises(CoreError) as failure:
        runtime.semantic_query(runtime.state_context(g.principal, PROJECT), g.snapshot.snapshot_id, config, ARGS)
    assert len(failed) == 1 and failure.value.code == "STATE_UNAVAILABLE"
    assert not list(config[2].glob("*.rgs"))


@native
def test_older_abi_and_non_wal_state_have_the_same_answers(installed, monkeypatch):
    from rentgen_core import local

    g, runtime, config = installed
    module = local._semantic_module(*config[:2])
    reader = module.Checkpoints(g.state.path)
    try:
        with pytest.raises(CoreError, match="requires a read transaction"):
            with _sqlite.transaction(g.state.path, write=True, checkpoints=reader):
                pytest.fail("A checkpoint was promoted to a writer")
        with _sqlite.transaction(g.state.path, checkpoints=reader) as db:
            with pytest.raises(sqlite3.OperationalError, match="readonly"):
                db.execute("UPDATE snapshots SET graph_hash=graph_hash")
            with pytest.raises(CoreError, match="binding changed"):
                with _sqlite.transaction(g.state.path, checkpoints=reader):
                    pytest.fail("Reader transaction was nested")
    finally:
        reader.close()
    page = write(installed, sdk(installed))["result"]["semantic"]
    expected = page | {"scanned": 0, "reused": 2}
    with monkeypatch.context() as m:
        m.setattr(local, "_semantic_module", lambda *_: SimpleNamespace(ABI=1, query=module.query))
        assert write(installed, sdk(installed))["result"]["semantic"] == expected
    connection = sqlite3.connect(g.state.path, isolation_level=None)
    try:
        assert connection.execute("PRAGMA journal_mode=DELETE").fetchone() == ("delete",)
    finally:
        connection.close()
    assert write(installed, sdk(installed))["result"]["semantic"] == expected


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
@pytest.mark.parametrize("damage", ["scope", "project", "content", "error_flag", "revocation", "family"])
@pytest.mark.parametrize("installed,tool", [({},TOOL), ({},BATCH), (BOUND_FORM,MODULE_SOURCE)],
                         indirect=["installed"])
def test_mcp_guards_both_sdk_representations(installed, damage, tool):
    g, _, _ = installed
    if tool == MODULE_SOURCE:
        reply = sdk(installed, tool=tool, path="base/" + FORM_MODULE)
    elif tool == BATCH:
        reply = sdk(installed, tool=tool, refs=batch_refs(g))
    else:
        reply = sdk(installed, query="definitions", name="Target")
    result = reply["result"]
    assert result["structuredContent"]["result"][{TOOL:"semantic", BATCH:"source_batch", MODULE_SOURCE:"module_source"}[tool]]
    if damage == "scope":
        del result["_meta"]
    elif damage == "family":
        result["_meta"]["rentgenOutputScope"]["family"] = "semantic" if tool != TOOL else "module_source"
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
