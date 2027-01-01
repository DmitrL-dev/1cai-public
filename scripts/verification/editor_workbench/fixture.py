"""Create only owned synthetic inputs using the actual installed Core CLI."""
import argparse
from dataclasses import asdict
import hashlib
import importlib.metadata
import json
from pathlib import Path
import shutil
import subprocess
import sys

MODULE = "Documents/Order/Forms/Item/Ext/Form/Module.bsl"
ATTACHMENT = "CommonModules/DeliveryProbe/Ext/Module.bsl"
ATTACHMENT_SHA256 = "dce01a94772589fd05fa57ade1768d5eb3f47e94384ee43e097d4a1c5c76c420"
ORIGINAL = '// Owned form event\r\nProcedure Probe() Export\r\n    Value = 1;\r\nEndProcedure\r\n'
ADDON = ORIGINAL.replace("Probe", "Other") + "// Procedure Withdrawn()\r\n"
EDITED = 'Procedure Probe() Export\r\n    Message("saved revision");\r\nEndProcedure\r\n'
LATER = 'Procedure Probe() Export\r\n    Value = 2;\r\nEndProcedure\r\n'
UPDATE_PATH = "CommonModules/WorkbenchProbe/Ext/Module.bsl"
UPDATE_BASE = ("Procedure Shared() Export\r\n    Value = 10;\r\nEndProcedure\r\n"
               "Function Amount() Export\r\n    Return 20;\r\nEndFunction\r\n")


def write(path, value):
    path.write_text(json.dumps(value, ensure_ascii=False, indent=2) + "\n", "utf-8")
    return path


def cli(registry, project, command, *extra):
    args = [sys.executable, "-I", "-m", "rentgen_core", command, "--registry", str(registry)]
    if project:
        args += ["--project", project]
    result = subprocess.run(args + list(map(str, extra)), stdin=subprocess.DEVNULL,
                            capture_output=True, timeout=90, check=False)
    if len(result.stdout) > 2 * 1024**2 + 1 or len(result.stderr) > 64 * 1024:
        raise RuntimeError("Installed fixture CLI output bound")
    value = json.loads(result.stdout)
    if result.returncode or "error" in value:
        raise RuntimeError("Installed fixture CLI refused: " + value.get("error", {}).get("code", "CLI_FAILED"))
    return value["result"]


def install_bsl(java_home, jar, local_app_data):
    from rentgen_diagnostics._runtime_pins import RuntimePins
    from rentgen_diagnostics.bsl_language_server import _runtime_descriptor

    descriptor, expected = _runtime_descriptor()
    runtime = local_app_data / "Rentgen" / "runtimes" / descriptor["profile_id"]
    runtime.mkdir(parents=True, exist_ok=False)
    (runtime / "jdk").mkdir()
    pins = RuntimePins()
    try:
        pins.tree(java_home, expected)
        pins.file(jar, expected_size=descriptor["bsl"]["jar_size_bytes"],
                  expected_sha256=descriptor["bsl"]["jar_sha256"])
        for name in sorted(expected):
            target = runtime / "jdk" / name
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(java_home / name, target)
        shutil.copyfile(jar, runtime / "bsl-language-server.jar")
        pins.verify()
    finally:
        pins.close()
    pins = RuntimePins()
    try:
        pins.tree(runtime / "jdk", expected)
        pins.file(runtime / "bsl-language-server.jar", expected_size=descriptor["bsl"]["jar_size_bytes"],
                  expected_sha256=descriptor["bsl"]["jar_sha256"])
        pins.verify()
    finally:
        pins.close()
    return {"profile_id": descriptor["profile_id"], "java_files": len(expected),
            "java_manifest_sha256": descriptor["java"]["manifest_sha256"],
            "jar_sha256": descriptor["bsl"]["jar_sha256"],
            "java_version": descriptor["java"]["version"], "bsl_version": descriptor["bsl"]["version"]}


def write_sources(source, *, attachment=False):
    """Same relative paths and field synonym in two layers, distinct targets."""
    for layer, handler, suffix in (("base", "Probe", "1"), ("addon", "Other", "2")):
        root = source / layer
        module = root / MODULE
        module.parent.mkdir(parents=True)
        module.write_bytes((ADDON if layer == "addon" else ORIGINAL).encode("utf-8"))
        extra = '\r\n<Event name="OnClose">Withdrawn</Event>' if layer == "addon" else ""
        (module.parent.parent / "Form.xml").write_bytes(
            f'<Form><Events><Event name="OnOpen">{handler}</Event>{extra}</Events></Form>'.encode())
        (root / "Documents/Order.xml").write_bytes((
            '<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses">'
            '<Document uuid="6d493a08-e8f2-4c4b-a94b-0e5ef9e6133' + suffix + '">'
            '<Properties><Name>Order</Name></Properties><ChildObjects>'
            '<Attribute uuid="9c0642aa-3bb0-48f0-81f2-362bab9205a' + suffix + '">'
            '<Properties><Name>DueDate</Name><Synonym><item><lang>ru</lang>'
            '<content>Срок поставки</content></item></Synonym></Properties>'
            '</Attribute><Form>Item</Form></ChildObjects></Document></MetaDataObject>').encode("utf-8"))
        (root / "Documents/Order/Forms/Item.xml").write_bytes((
            '<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses">'
            '<Form uuid="adc52bb8-354f-427a-9de7-0e6dc8114a0' + suffix + '">'
            '<Properties><Name>Item</Name></Properties></Form></MetaDataObject>').encode())
    common = source / "base/CommonModules"
    common.mkdir()
    (common / "WorkbenchProbe.xml").write_bytes(
        b'<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses">'
        b'<CommonModule uuid="e907b315-5664-4ac4-b783-83cb92ddb542"><Properties><Name>WorkbenchProbe</Name>'
        b'</Properties></CommonModule></MetaDataObject>')
    (common / "WorkbenchProbe/Ext").mkdir(parents=True)
    (source / "base" / UPDATE_PATH).write_bytes(UPDATE_BASE.encode("utf-8"))
    if attachment:
        raw = (Path(__file__).resolve().parents[3] / "rust/platform-research/fixtures/attached.bsl").read_bytes()
        if hashlib.sha256(raw).hexdigest() != ATTACHMENT_SHA256:
            raise RuntimeError("Attachment fixture differs")
        linked = source / "base" / ATTACHMENT
        linked.parent.mkdir(parents=True)
        linked.write_bytes(raw)
        (common / "DeliveryProbe.xml").write_bytes(
            b'<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses">'
            b'<CommonModule uuid="75e9a351-21c6-4554-a764-b5321a968df7"><Properties><Name>DeliveryProbe</Name>'
            b'</Properties></CommonModule></MetaDataObject>')
    # Explicit EDT source layer. The event type, unrelated field name and
    # actual handler differ, so a textual or positional guess cannot pass.
    edt = source / "edt"
    (edt / "Configuration").mkdir(parents=True)
    (edt / "Configuration/Configuration.mdo").write_bytes(
        b'<md:Configuration xmlns:md="http://g5.1c.ru/v8/dt/metadata/mdclass" '
        b'uuid="75213f41-aa1e-40ec-8612-e61423349963"><name>Sample</name></md:Configuration>')
    obj = edt / "Catalogs/EdtProducts"
    form = obj / "Forms/Item"
    form.mkdir(parents=True)
    (obj / "EdtProducts.mdo").write_bytes(
        b'<md:Catalog xmlns:md="http://g5.1c.ru/v8/dt/metadata/mdclass" '
        b'uuid="7990fb77-09a4-41f7-bc86-02482542b7cb"><name>EdtProducts</name>'
        b'<forms uuid="512b3395-962c-45c1-873c-999123d430c9"><name>Item</name></forms></md:Catalog>')
    (form / "Form.form").write_bytes(
        b'<form:Form xmlns:form="http://g5.1c.ru/v8/dt/form"><items><name>Code</name>'
        b'<handlers><event>AutoComplete</event><name>CodeChanged</name></handlers></items></form:Form>')
    (form / "Module.bsl").write_bytes(
        b"Procedure AutoComplete()\r\nEndProcedure\r\nProcedure CodeChanged()\r\nEndProcedure\r\n")


def prepare_git(source, fixture):
    git = Path(shutil.which("git")).resolve(strict=True)
    digest = hashlib.sha256(git.read_bytes()).hexdigest()
    run = subprocess.run([fixture.resolve(strict=True), git, source], check=True, timeout=60,
                         stdin=subprocess.DEVNULL, capture_output=True)
    commits = json.loads(run.stdout)
    expected = {"base_commit", "intermediate_commit", "tip_commit", "preview_commit", "resolution_commit",
                "current_commit", "ancestor_commit", "renamed_commit"}
    if (commits.pop("git_sha256") != digest or set(commits) != expected
            or len(set(commits.values())) != len(expected)):
        raise RuntimeError("Unexpected synthetic Git history")
    return dict(repository=str(source), executable=str(git), sha256=digest), commits


def fixture_version(executable, source, flag):
    """Only the Rust verifier can transition this checked synthetic source."""
    subprocess.run([executable.resolve(strict=True), flag, source], check=True, timeout=60,
                   stdin=subprocess.DEVNULL, capture_output=True)


def prepare_project_peer(root, scanner, layers, profile, primary):
    """A second installed profile, sharing only the registry and Windows account."""
    peer = root.with_name("profile-b")
    peer.mkdir()
    source = peer / "source"
    source.mkdir()
    write_sources(source)
    body = ORIGINAL.replace("Value = 1;", "Value = 73;").encode()
    (source / "base" / MODULE).write_bytes(body)
    registry = Path(profile["registry"])
    project = cli(registry, None, "project-register", "--source-root", source,
                  "--state-root", peer / "state", "--name", "Owned second editor project")["project_id"]
    cli(registry, project, "layers-set", "--expected-revision", 1, "--layers-json", layers)
    cli(registry, project, "capture", "--scanner", scanner.resolve(strict=True))
    head = cli(registry, project, "project-head")
    snap = head["snapshot"]
    rows = cli(registry, project, "source-list", "--snapshot", snap["snapshot_id"], "--kind", "module")
    ref, = [entry["ref"] for entry in rows["entries"]
            if entry["ref"]["layer_id"] == "base" and entry["ref"]["relative_path"] == MODULE]
    if (project == profile["project_id"] or snap["project_id"] != project or snap != ref["snapshot"]
            or snap["snapshot_id"] == primary["snapshot"]["snapshot_id"]
            or ref["raw_sha256"] != hashlib.sha256(body).hexdigest() or ref["raw_sha256"] == primary["raw_sha256"]):
        raise RuntimeError("Expected two isolated project captures at the same path")
    workspace = peer / "workspace"
    workspace.mkdir()
    (workspace / "README.txt").write_text("Owned second editor fixture.\n", "utf-8")
    (peer / "local-app-data").mkdir()
    shutil.copyfile(root / "workbench.wasm", peer / "workbench.wasm")
    # Only the base CLI and Rust WASM are needed. Do not reuse a Git repository,
    # semantic cache, user settings, or the first project's BSL installation.
    config = {k: profile[k] for k in ("schema", "registry", "python", "core_version", "workbench_wasm_sha256")}
    write(peer / "profile.json", dict(config, project_id=project))
    write(peer / "scenario.json", dict(schema=1, workspace=str(workspace), head=head, snapshot=snap,
                                       ref=ref, module=MODULE, original_sha256=ref["raw_sha256"], other=primary))


def prepare(args):
    import rentgen_core
    from rentgen_core.local_identity import current_local_principal

    if sys.platform != "win32" or sys.version_info[:2] != (3, 11):
        raise RuntimeError("Actual Windows CPython3.11 required; no skipped acceptance")
    package = Path(rentgen_core.__file__).resolve()
    if not package.is_relative_to(Path(sys.prefix).resolve() / "Lib/site-packages"):
        raise RuntimeError("Core must be installed in the isolated runtime")
    root = args.root.resolve(strict=True)
    source = root / "source"
    source.mkdir()
    if args.with_attachment and (args.git_fixture or args.durable_navigation):
        raise RuntimeError("Separate attachment and durable trials required")
    write_sources(source, attachment=args.with_attachment)
    registry = root / "registry.sqlite3"
    cli(registry, None, "registry-init")
    project = cli(registry, None, "project-register", "--source-root", source,
                  "--state-root", root / "state", "--name", "Owned editor workbench acceptance")["project_id"]
    layers = write(root / "layers.json", [{"layer_id": "base", "ordinal": 0,
        "kind": "base", "root_relative_path": "base", "source_format": "designer_xml"},
        {"layer_id": "addon", "ordinal": 1, "kind": "extension",
         "root_relative_path": "addon", "source_format": "designer_xml"},
        {"layer_id": "edt", "ordinal": 2, "kind": "extension",
         "root_relative_path": "edt", "source_format": "edt"}])
    cli(registry, project, "layers-set", "--expected-revision", 1, "--layers-json", layers)
    if args.git_fixture:
        fixture_version(args.git_fixture, source, "--ancestor")
        cli(registry, project, "capture", "--scanner", args.scanner.resolve(strict=True))
        ancestor = cli(registry, project, "project-head")["snapshot"]
        fixture_version(args.git_fixture, source, "--restore")
    cli(registry, project, "capture", "--scanner", args.scanner.resolve(strict=True))
    head = cli(registry, project, "project-head")
    rows = cli(registry, project, "source-list", "--snapshot", head["snapshot"]["snapshot_id"], "--kind", "module")
    ref = next(row["ref"] for row in rows["entries"] if row["ref"]["relative_path"] == MODULE and row["ref"]["layer_id"] == "base")
    other = next(row["ref"] for row in rows["entries"] if row["ref"]["relative_path"] == MODULE and row["ref"]["layer_id"] == "addon")
    update = next(row["ref"] for row in rows["entries"] if row["ref"]["relative_path"] == UPDATE_PATH and row["ref"]["layer_id"] == "base")
    if update["raw_sha256"] != hashlib.sha256(UPDATE_BASE.encode()).hexdigest():
        raise RuntimeError("Fixture common module bytes differ")
    if other["raw_sha256"] != hashlib.sha256(ADDON.encode()).hexdigest():
        raise RuntimeError("Fixture extension bytes differ")
    if ref["raw_sha256"] != hashlib.sha256(ORIGINAL.encode()).hexdigest():
        raise RuntimeError("Fixture retained bytes differ")
    local = root / "local-app-data"
    local.mkdir()
    runtime = install_bsl(args.java_home.resolve(strict=True), args.jar.resolve(strict=True), local)
    workspace = root / "workspace"
    workspace.mkdir()
    (workspace / "README.txt").write_text("Rentgen editor sample. Synthetic data only. No AI or changes to live data.\n", "utf-8")
    wasm = root / "workbench.wasm"
    shutil.copyfile(args.wasm, wasm)
    profile = {"workbench_wasm_sha256": hashlib.sha256(wasm.read_bytes()).hexdigest(), "schema": 1, "core_version": importlib.metadata.version("rentgen-core"),
               "python": sys.executable, "registry": str(registry), "project_id": project}
    if args.durable_navigation:
        profile["workbench_navigation"] = "durable-v1"
    if args.semantic:
        lib, cache = root / "_rentgen_semantic.pyd", root / "semantic-cache"
        shutil.copyfile(args.semantic, lib)
        cache.mkdir()
        profile["semantic"] = dict(module=str(lib), sha256=hashlib.sha256(lib.read_bytes()).hexdigest(),
                                   cache=str(cache), source_batch=True, metadata_search=True,
                                   text_search=True, module_identity=True, module_source=True, compile_save=True)
    commits = None
    if args.git_fixture:
        profile["semantic"]["git_base"], commits = prepare_git(source, args.git_fixture)
    write(root / "profile.json", profile)
    write(root / "principal.json", asdict(current_local_principal()))
    from rentgen_core.authorization import OWNER_PERMISSIONS
    write(root / "owner-permissions.json", sorted(OWNER_PERMISSIONS))
    write(root / "read-admin-permissions.json", ["project:admin", "project:read"])
    scenario = {"schema": 1, "head": head, "snapshot": head["snapshot"], "ref": ref, "addon_ref": other,
                "module": MODULE, "source": str(source / "base"), "original_sha256": ref["raw_sha256"],
                "scanner": str(args.scanner.resolve(strict=True)),
                "edited": EDITED, "later": LATER, "runtime": runtime,
                "update_ref": update, "update_base": UPDATE_BASE,
                "local_app_data": str(local), "workspace": str(workspace)}
    if args.with_attachment:
        target, = [row["ref"] for row in rows["entries"] if row["ref"]["relative_path"] == ATTACHMENT
                   and row["ref"]["layer_id"] == "base"]
        if target["raw_sha256"] != ATTACHMENT_SHA256 or target["snapshot"] != head["snapshot"]:
            raise RuntimeError("Unbound attachment source")
        scenario["attachment_ref"] = target
    if commits:
        scenario["git"] = dict(commits, ancestor_snapshot=ancestor["snapshot_id"])
    if args.project_peer:
        if not args.git_fixture or args.durable_navigation or args.with_attachment:
            raise RuntimeError("Only the main Windows recovery trial supports a second project")
        prepare_project_peer(root, args.scanner, layers, profile, ref)
        scenario["project_peer"] = True
    write(root / "scenario.json", scenario)
    return {"prepared": True, "project_id": project, "snapshot_id": ref["snapshot"]["snapshot_id"], "runtime": runtime}


def control_member(executable,project,reader,mode,revision,operation):
    """Private installed-library test actor, never an OS login or a CLI option."""
    import re
    from rentgen_core.access import change_membership
    from rentgen_core.authorization import OWNER_PERMISSIONS
    from rentgen_core.context import Principal
    from rentgen_core.state import ProjectState

    attempt=executable.parent.parent
    target=attempt/"profile"/"state"/"state.sqlite3"
    if (mode not in {"revoke","restore"} or not re.fullmatch("rg-editor-[a-f0-9]{12}",attempt.name)
            or executable!=attempt/"python"/"python.exe" or not executable.is_file()
            or executable.resolve(strict=True)!=executable or target.resolve(strict=True)!=target
            or not target.is_file() or target.stat().st_nlink!=1):
        raise RuntimeError("Expected an isolated editor fixture")
    # Only the synthetic project owner can issue this temporary grant.
    # All reads by Companion still run under the real Windows process token.
    admin=Principal("fixture-admin:"+project,"local_os")
    return change_membership(ProjectState(target,project),admin,target=reader,
        permissions=OWNER_PERMISSIONS if mode=="restore" else None,
        action="membership.set" if mode=="restore" else "membership.revoke",
        operation_id=operation,expected_revision=revision)


if __name__ == "__main__" and sys.argv[1:2]==["--fixture-member"]:
    if not sys.flags.isolated or sys.platform!="win32" or len(sys.argv)!=6:
        raise SystemExit(2)
    from rentgen_core.local_identity import current_local_principal
    result=control_member(Path(sys.executable),sys.argv[2],current_local_principal(),
                          sys.argv[3],int(sys.argv[4]),sys.argv[5])
    print(json.dumps(result))
elif __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("root", "scanner", "java-home", "jar", "wasm"):
        parser.add_argument("--" + name, required=True, type=Path)
    parser.add_argument("--semantic", type=Path)
    parser.add_argument("--git-fixture", type=Path)
    parser.add_argument("--durable-navigation", action="store_true")
    parser.add_argument("--with-attachment", action="store_true")
    parser.add_argument("--project-peer", action="store_true")
    try:
        result = prepare(parser.parse_args())
    except Exception as error:
        print(json.dumps({"fixture_error": type(error).__name__, "message": str(error)}))
        raise SystemExit(1)
    print(json.dumps(result))
