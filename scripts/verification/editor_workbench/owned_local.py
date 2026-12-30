"""Private Windows CI child. Only the supervisor may receive the source frame.

Run in the installed, isolated interpreter for each init/read/revoke/restore.
The Linux receipt pins selections, never a Windows snapshot or an OS identity.
"""
import base64
from contextlib import contextmanager, redirect_stderr
from dataclasses import asdict
from io import StringIO
from pathlib import Path
import re
import runpy
import stat
import sys
from types import SimpleNamespace
from uuid import uuid4


# Load just these two checkout helpers. Keep the checkout off sys.path under -I.
HERE = Path(__file__).resolve().parent
wire = SimpleNamespace(**runpy.run_path(str(HERE.parent / "owned_editor_binding.py")))
fixture = SimpleNamespace(**runpy.run_path(str(HERE / "fixture.py")))
SIDES = ("old", "new")
CALLER = "CommonModules/Shipping/Ext/Module.bsl"
ARCHIVE = "CommonTemplates/Delivery/Ext/Template.bin"
DESCRIPTOR = "CommonTemplates/Delivery.xml"
TEMPLATE_ID = "18000000-0000-4000-8000-000000000009"
XML = (f'<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses"><CommonTemplate uuid="{TEMPLATE_ID}">'
       '<Properties><Name>Delivery</Name></Properties></CommonTemplate></MetaDataObject>').encode()
LABEL = "Owned Delivery comparison"
DENIED = "PROJECT_FORBIDDEN"
MODULE = "_rentgen_semantic.pyd"


class Rejected(ValueError):
    pass


def require(value, code):
    if not value:
        raise Rejected("OWNED_LOCAL_" + code)


def plain(path):
    info = path.lstat()
    require(path.is_absolute() and path.resolve(strict=True) == path and stat.S_ISREG(info.st_mode)
            and info.st_nlink == 1 and not getattr(info, "st_file_attributes", 0) & 0x400, "FILE")
    return path


def read(path, limit):
    return wire.read(plain(path), limit)


def write(path, raw):
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("xb") as stream:
        stream.write(raw)


def selections(options):
    raw = read(Path(options["inputs"]) / "owned-review.json", wire.MIB)
    require(wire.digest(raw) == options["review_sha256"], "RECEIPT")
    receipt = wire.decoded(raw)
    sides = receipt["sides"]
    require(type(receipt["schema"]) is int and receipt["schema"] == 1 and set(sides) == set(SIDES), "PAIR")
    for side in SIDES:
        pin = sides[side]
        selected = pin["selected"]
        require(set(pin) == {"snapshot", "archive_sha256", "selected"}
                and set(selected) == {"manifest_sha256", "sha256", "bytes"}
                and all(re.fullmatch("[0-9a-f]{64}", value) for value in
                        (pin["snapshot"], pin["archive_sha256"], selected["manifest_sha256"], selected["sha256"]))
                and type(selected["bytes"]) is int and 0 < selected["bytes"] <= wire.MIB, "PAIR")
    old, new = (sides[key] for key in SIDES)
    require(old["snapshot"] != new["snapshot"] and old["archive_sha256"] != new["archive_sha256"]
            and old["selected"]["manifest_sha256"] == new["selected"]["manifest_sha256"]
            and old["selected"]["sha256"] != new["selected"]["sha256"], "PAIR")
    return sides


@contextmanager
def graph_progress():
    # One synchronous, fresh graph per capture in this short-lived process.
    # Neither graph diagnostics nor other text belong on the private IPC channel.
    with redirect_stderr(StringIO()) as progress:
        yield
    require(progress.getvalue() == (
        "[stage] reading source identity and declarations ...\n"
        "[bind] retaining calls and resolving bounded static targets ...\n"
    ), "PROGRESS")


def prepare(api, principal, profile, options):
    from rentgen_core.publication import capture_and_publish
    from rentgen_core.registry import ProjectRegistry
    from rentgen_graph.snapshot_adapter import RentgenCapturedGoBuilder

    inputs, scanner, module = (Path(options[key]) for key in ("inputs", "scanner", "semantic"))
    require(inputs.is_absolute() and inputs.resolve(strict=True) == inputs
            and {p.name for p in inputs.iterdir()} ==
            {"old.bin", "new.bin", "Module.bsl", "Delivery.xml", "owned-review.json"}, "INPUTS")
    sides = selections(options)
    caller = read(inputs / "Module.bsl", wire.MIB)
    descriptor = read(inputs / "Delivery.xml", 65536)
    require(wire.digest(caller) == fixture.ATTACHMENT_SHA256 and descriptor == XML, "INPUTS")
    payloads = {key: read(inputs / (key + ".bin"), 2 * wire.MIB) for key in SIDES}
    require(all(wire.digest(payloads[key]) == sides[key]["archive_sha256"] for key in SIDES), "INPUTS")
    require(scanner.name == "bsl-scan.exe" and wire.digest(read(scanner, 64 * wire.MIB)) == options["scanner_sha256"]
            and module.name in {"_rentgen_semantic.dll", MODULE} and module.is_absolute()
            and module.resolve(strict=True) == module, "TOOLS")
    # Cargo may hard-link its own output. Only the private pinned copy is loaded.
    library = wire.read(module, 32 * wire.MIB)
    require(wire.digest(library) == options["semantic_sha256"], "TOOLS")
    profile.mkdir()
    write(profile / MODULE, library)
    source = profile / "source"
    write(source / CALLER, caller)
    write(source / DESCRIPTOR, descriptor)
    write(source / ARCHIVE, payloads["old"])
    registry = ProjectRegistry.create(api.registry_path)
    project = registry.register(principal, source_root=source, state_root=profile / "state",
                                display_name=LABEL, source_format="designer_xml").project_id
    ctx = api.state_context(principal, project, permissions=("analysis:run",))
    builder = RentgenCapturedGoBuilder(scanner)
    head = api.head(principal, project)
    snapshots = {}
    for key in SIDES:
        if key == "new":
            replacement = source / "new.tmp"
            write(replacement, payloads[key])
            replacement.replace(source / ARCHIVE)
        with graph_progress():
            result = capture_and_publish(ctx, expected_head=head, builder=builder, operation_id=str(uuid4()))
        require(result.publication == "committed" and result.head.revision == head.revision + 1, "PUBLISH")
        head = result.head
        snapshots[key] = result.snapshot.snapshot_id
    require(len({*snapshots.values(), *(item["snapshot"] for item in sides.values())}) == 4
            and wire.digest(read(scanner, 64 * wire.MIB)) == options["scanner_sha256"], "PUBLISH")
    return dict(project=project, snapshots=snapshots, operations=[str(uuid4()) for _ in range(4)])


def checked_row(page, ref):
    row, = page["sources"]
    raw = base64.b64decode(row["data"], validate=True)
    require(set(row) == {"ref", "raw_sha256", "size_bytes", "encoding", "data"}
            and row["ref"] == ref and page["snapshot"] == ref["snapshot"]["snapshot_id"]
            and row["raw_sha256"] == ref["raw_sha256"] == wire.digest(raw) == fixture.ATTACHMENT_SHA256
            and row["encoding"] == "base64" and row["size_bytes"] == page["total_bytes"] == len(raw), "SOURCE")
    return row


def checked_archive(item, project, snapshot, pin):
    archive, site = item["archive"], item["callsite"]
    require(set(item) == {"schema", "profile", "project_id", "snapshot_id", "archive", "selected",
                          "template_declaration", "callsite", "runtime_observed", "analyzer_started"}
            and item["schema"] == 1 and item["profile"] == "owned-delivery-archive-linux-x86_64"
            and item["project_id"] == project and item["snapshot_id"] == snapshot
            and archive["source"] == "base/" + ARCHIVE and archive["raw_sha256"] == pin["archive_sha256"]
            and archive["manifest_member"] == "MANIFEST.XML" and archive["component_member"] == "delivery.so"
            and item["selected"] == pin["selected"] and item["template_declaration"] == dict(
                source="base/" + DESCRIPTOR, raw_sha256=wire.digest(XML), uuid=TEMPLATE_ID,
                name="Delivery", source_format="designer_xml", payload_verified=True)
            and site["source"] == "base/" + CALLER and site["raw_sha256"] == fixture.ATTACHMENT_SHA256
            and (site["line"], site["column"]) == (9, 14) and site["confirmed"] is None
            and site["attachment"] == dict(template="Delivery", alias="Route", line=2, column=5)
            and [(entry["name"], entry["line"]) for entry in site["candidates"]] ==
                [("AddIn.Route.Fast", 4), ("AddIn.Route.Standard", 6)]
            and item["analyzer_started"] is False and item["runtime_observed"] is False, "ARCHIVE")
    return item


def registration(api, profile, project):
    plain(api.registry_path)
    plain(profile / "state/state.sqlite3")
    record = api.registry.get(project)
    require(record.project_id == project and record.display_name == LABEL
            and record.source_root == profile / "source" and record.state_root == profile / "state", "PROJECT")
    return record


def binding(api, profile, ctx, pins):
    from rentgen_core.authorization import OWNER_PERMISSIONS
    from rentgen_core.snapshots import SnapshotLayer
    from rentgen_core.source_configuration import SourceLayerSpec

    record = registration(api, profile, ctx.project_id)
    require(record.state_root == ctx.state.path.parent and record.source_root == ctx.source_root, "PROJECT")
    records = []
    with ctx.state.transaction(ctx.principal) as tx:
        tx.require_all({"project:read"})
        head = tx.get_project_head()
        source = tx.get_source_configuration()
        access = tx.list_memberships()
        for key in SIDES:
            snapshot = pins["snapshots"][key]
            catalog = tx.get_snapshot(snapshot)
            layers = tx.get_snapshot_layers(snapshot)
            require(layers == (SnapshotLayer("base", 0, "base", None, "unresolved", "designer_xml"),), "LAYERS")
            records.append(asdict(catalog))
    require(head.revision == 2 and head.source_revision == source.revision == 1 and
            asdict(head.snapshot) == records[1]["snapshot"] and
            source.layers == (SourceLayerSpec("base", 0, "base", ".", "designer_xml"),), "HEAD")
    require(access["revision"] in (0, 4) and access["next_after"] is None and access["memberships"] == [
        dict(principal=asdict(ctx.principal), permissions=sorted(OWNER_PERMISSIONS))], "ACCESS")
    # Keep the full catalog (including generation locator) bound across processes.
    fingerprint = wire.digest(wire.encoded(records).encode())
    return head, fingerprint, access["revision"]


def denied(call):
    from rentgen_core.errors import CoreError

    try:
        call()
    except CoreError as error:
        require(error.code == DENIED, "DENIAL")
        return error.code
    raise Rejected("OWNED_LOCAL_DENIAL")


def controller(ctx, pins, grant):
    from rentgen_core.access import change_membership
    from rentgen_core.context import Principal

    admin = Principal("fixture-admin:" + ctx.project_id, "local_os")
    receipt = change_membership(ctx.state, ctx.principal, target=admin,
        permissions=("project:admin", "project:read") if grant else None,
        action="membership.set" if grant else "membership.revoke",
        operation_id=pins["operations"][0 if grant else 3], expected_revision=0 if grant else 3)
    require(receipt["changed"] is True and receipt["revision"] == (1 if grant else 4)
            and receipt["actor"] == asdict(ctx.principal) and receipt["target"] == asdict(admin), "CONTROL")


def membership(mode, principal, pins):
    restoring = mode == "restore"
    revision = 2 if restoring else 1
    operation = pins["operations"][revision]
    receipt = fixture.control_member(Path(sys.executable), pins["project"], principal, mode, revision, operation)
    require(receipt["operation_id"] == operation and receipt["revision"] == revision + 1
            and receipt["changed"] is True and receipt["target"] == asdict(principal)
            and receipt["actor"] == dict(id="fixture-admin:" + pins["project"], authority="local_os")
            and receipt["before" if restoring else "after"] is None, "CONTROL")
    return receipt


def exercise(mode, api, profile, options, principal, pins):
    from rentgen_core.errors import CoreError

    project = pins["project"]
    registration(api, profile, project)

    def context():
        return api.state_context(principal, project, permissions=("project:read",))

    if mode == "restore":
        denied(context)
        restored = membership("restore", principal, pins)
        ctx = context()
        controller(ctx, pins, False)
        with ctx.state.transaction(principal) as tx:
            grant, removed, saved, dropped = (tx.get_membership_receipt(op) for op in pins["operations"])
        require(saved == restored and removed["before"] == saved["after"] and removed["after"] is None
                and grant["after"] == dropped["before"] and grant["before"] is dropped["after"] is None, "AUDIT")
    else:
        try:
            ctx = context()
        except CoreError as error:
            if mode == "read" and error.code == DENIED:
                return dict(review=DENIED, source=DENIED)
            raise

    before = binding(api, profile, ctx, pins)
    head, fingerprint, revision = before
    if mode == "init":
        pins["catalog_sha256"] = fingerprint
    require(pins["catalog_sha256"] == fingerprint and
            (mode == "read" or revision == (4 if mode == "restore" else 0)), "BINDING")
    sides = selections(options)
    config = plain(profile / MODULE), options["semantic_sha256"], None

    def source(key):
        snapshot = pins["snapshots"][key]
        ref = dict(snapshot=dict(project_id=project, snapshot_id=snapshot, manifest_hash=snapshot),
                   layer_id="base", relative_path=CALLER, raw_sha256=fixture.ATTACHMENT_SHA256)
        page = api.source_batch(ctx, snapshot, config, wire.encoded([ref]))["source_batch"]
        return checked_row(page, ref)

    def archive(key):
        snapshot, pin = pins["snapshots"][key], sides[key]
        item = api.owned_archive(ctx, snapshot, config, "base/" + ARCHIVE, pin["archive_sha256"],
                                 pin["selected"]["manifest_sha256"], pin["selected"]["sha256"],
                                 callsite=("base/" + CALLER, fixture.ATTACHMENT_SHA256, 9, 14),
                                 template_pin=(wire.digest(XML), TEMPLATE_ID))
        return checked_archive(item, project, snapshot, pin)

    if mode == "revoke":
        controller(ctx, pins, True)
        membership("revoke", principal, pins)
        # Exercise both retained inputs through the already issued context as
        # well as a fresh authentication. No cached review may bypass denial.
        for key in SIDES:
            denied(lambda: archive(key))
            denied(lambda: source(key))
        denied(context)
        return dict(review=DENIED, source=DENIED)

    rows = {key: source(key) for key in SIDES}
    archives = {key: archive(key) for key in SIDES}
    require(archives["old"]["callsite"] == archives["new"]["callsite"]
            and binding(api, profile, ctx, pins) == before, "BINDING")
    return dict(metadata=dict(project_id=project, revision=head.revision, source_revision=head.source_revision,
                              **archives), source=rows["new"])


def run(mode, options):
    require(sys.platform == "win32" and sys.maxsize > 2**32 and sys.implementation.name == "cpython"
            and sys.version_info[:2] == (3, 11) and sys.flags.isolated, "HOST")
    exe = Path(sys.executable)
    work = exe.parent.parent
    require(re.fullmatch("rg-editor-[0-9a-f]{12}", work.name) and exe == work / "python/python.exe"
            and exe.resolve(strict=True) == exe and Path(sys.prefix).resolve(strict=True) == exe.parent, "HOST")
    require(mode in {"init", "read", "revoke", "restore"} and set(options) == {
        "inputs", "scanner", "scanner_sha256", "semantic", "semantic_sha256", "review_sha256"}, "COMMAND")

    import rentgen_core
    import rentgen_graph
    from rentgen_core.local import LocalRuntime
    from rentgen_core.local_identity import current_local_principal

    for package in (rentgen_core, rentgen_graph):
        require(Path(package.__file__).resolve(strict=True).is_relative_to(exe.parent / "Lib/site-packages"), "HOST")
    profile = work / "profile"
    private = profile / "owned-local.json"
    principal = current_local_principal()
    request = wire.digest(wire.encoded([options, asdict(principal)]).encode())
    api = LocalRuntime(profile / "registry.sqlite3")
    if mode == "init":
        pins = dict(prepare(api, principal, profile, options), request_sha256=request)
    else:
        pins = wire.decoded(read(private, 8192))
        require(pins["request_sha256"] == request, "PROFILE")
    frame = exercise(mode, api, profile, options, principal, pins)
    if mode == "init":
        write(private, wire.encoded(pins).encode())
    return frame


def failure_code(error):
    code = str(error) if isinstance(error, Rejected) else ""
    if re.fullmatch("OWNED_LOCAL_[A-Z]{1,24}", code):
        return code  # The receiver also checks the exact set of known failures.
    frame = error.__traceback__
    line = 0
    while frame:
        if frame.tb_frame.f_code.co_filename == __file__:
            line = frame.tb_lineno
        frame = frame.tb_next
    return "OWNED_LOCAL_STEP_" + str(line)


if __name__ == "__main__":
    try:
        command, = sys.argv[1:]
        raw = sys.stdin.buffer.read(16385)
        require(0 < len(raw) <= 16384, "COMMAND")
        reply = wire.encoded(run(command, wire.decoded(raw))).encode() + b"\n"
        require(len(reply) <= 65536, "FRAME")
        sys.stdout.buffer.write(reply)
        sys.stdout.buffer.flush()
    except Exception as error:
        # Never echo paths, SIDs, source text, an untrusted exception or the frame.
        print(failure_code(error), file=sys.stderr)
        raise SystemExit(1) from None
