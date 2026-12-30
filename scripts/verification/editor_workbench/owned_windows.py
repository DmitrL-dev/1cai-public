"""Replay only the approved Linux fixture comparison in a fresh Windows project.

The bridge never trusts a Linux review ID as authority for a local read. Every
visible action reopens both archives and both callers through the installed
Windows Core. No analyzer, executable entry points or external inputs here.
"""
from contextlib import contextmanager
import json
import os
from pathlib import Path
import re
import runpy
import secrets
import shutil
import stat
import subprocess
import sys
from types import SimpleNamespace

HERE = Path(__file__).resolve().parent
wire = SimpleNamespace(**runpy.run_path(str(HERE.parent / "owned_editor_binding.py")))
ROOT = wire.ROOT
FILES = {"old.bin": 2 * wire.MIB, "new.bin": 2 * wire.MIB, "Delivery.xml": 65536,
         "Module.bsl": wire.MIB, "owned-review.json": wire.MIB}
SIDES = ("old", "new")
DENIED = {"review": "PROJECT_FORBIDDEN", "source": "PROJECT_FORBIDDEN"}
SCHEME = "owned-delivery-windows-projection-v1"


def require(ok, reason):
    if not ok:
        raise ValueError("OWNED_BRIDGE_" + reason)


def canonical(obj):
    return json.dumps(obj, ensure_ascii=False, sort_keys=True, allow_nan=False, separators=(",", ":")).encode()


def hashed(obj):
    return wire.digest(canonical(obj))


def picks(actual, editor_pin, archive, review):
    wire.expect(editor_pin, actual, archive)
    editor = review["editor"]
    binding = editor["binding"]
    digests = {"linux_wasm_sha256", "windows_wasm_sha256", "source_inventory_sha256", "input_sha256"}
    require(set(binding) == set(editor_pin["origin"]) | digests |
            {"scope", "editor_launched", "transfer", "archive_sha256", "archive_bytes"}
            and binding["editor_launched"] is False and binding["scope"] == "owned-windows-editor-bytes-under-linux-node"
            and all(re.fullmatch("[a-f0-9]{64}", binding[key]) for key in digests)
            and all(binding[k] == v for k, v in editor_pin["origin"].items())
            and binding["transfer"] == archive and binding["archive_sha256"] == editor_pin["sha256"]
            and binding["archive_bytes"] == editor_pin["bytes"], "EDITOR")
    require(type(review["schema"]) is int and review["schema"] == 1 and all(review[k] == actual[k] for k in ("source", "tree", "run"))
            and review["runtime_observed"] is False and review["analyzer_started"] is False
            and review["call_to_export_confirmed"] is False and review["revoked"] == DENIED["review"]
            and review["cancelled"] == "OPERATION_INTERRUPTED"
            and review["zword"] == "9c1c018516588125ae42fa8869b19bb490ae880b"
            and re.fullmatch("[0-9a-f]{64}", review["review_id"])
            and re.fullmatch("[0-9a-f]{64}", editor["linux_projection_sha256"])
            and editor["linux_projection_sha256"] == editor["windows_projection_sha256"], "PROVENANCE")
    require(type(editor.get("window")) is dict and type(editor["window"].get("observation")) is dict, "LINUX_WINDOW")
    window = editor["window"]
    obs = window["observation"]
    require(obs["installed"] is True and obs["active"] is True and obs["ownedReview"] is True
            and obs["focus"] == [1, 2, 1] and obs["columns"] == [1, 2]
            and obs["selections"] == [[8, 27, 8, 17], [1, 4, 1, 31], [8, 27, 8, 17]]
            and obs["retry"] == obs["revoked"] == DENIED["review"]
            and len(obs["review_lines_sha256"]) == 8
            and all(re.fullmatch("[0-9a-f]{64}", h) for h in obs["review_lines_sha256"])
            and review["explanation"]["partial"] is True,
            "LINUX_WINDOW")
    require(set(review["sides"]) == set(SIDES)
            and review["sides"]["old"]["selected"]["sha256"] != review["sides"]["new"]["selected"]["sha256"],
            "SELECTION")
    return binding


def inventory(folder, actual, editor_pin, archive):
    require({p.name for p in folder.iterdir()} == set(FILES), "ENTRIES")
    raw = {name: wire.read(folder / name, limit) for name, limit in FILES.items()}
    hashes = {k: wire.digest(b) for k, b in raw.items()}
    review = wire.decoded(raw["owned-review.json"])
    binding = picks(actual, editor_pin, archive, review)
    require(hashes["Module.bsl"] == review["editor"]["window"]["observation"]["source_sha256"]
            and raw["Module.bsl"] == wire.git("show", "HEAD:rust/platform-research/fixtures/attached.bsl")
            and all(hashes[k + ".bin"] == review["sides"][k]["archive_sha256"] for k in SIDES),
            "INPUTS")
    return dict(context=actual, files=hashes), review, binding


def expected():
    actual = wire.context()
    pin = wire.decoded(os.environ["OWNED_EDITOR_PIN"])
    archive = wire.producer("ARCHIVE")
    wire.expect(pin, actual, archive)
    return actual, pin, archive


def seal(temp):
    actual, pin, archive = expected()
    samples = temp / "owned-fixture"
    require(sys.platform == "linux" and samples.resolve(strict=True) == samples, "PRODUCER")
    data = wire.read(ROOT.parent / "owned-review.json", FILES["owned-review.json"])
    with (samples / "owned-review.json").open("xb") as stream:
        stream.write(data)
    stamp, _, _ = inventory(samples, actual, pin, archive)
    with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as out:
        print("stamp=" + wire.encoded(stamp), file=out)


def projection(review, stamp, reading):
    """Pair immutable observations with the locally authorized snapshots."""
    details = reading["metadata"]
    project = details["project_id"]
    require(re.fullmatch(r"[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}", project)
            and project != "11111111-1111-4111-8111-111111111111"
            and type(details["revision"]) is int and details["revision"] == 2
            and type(details["source_revision"]) is int and details["source_revision"] == 1, "PROJECT")
    old, new = (details[k] for k in SIDES)
    require(old["template_declaration"] == new["template_declaration"]
            and old["callsite"] == new["callsite"]
            and new["callsite"]["confirmed"] is None
            and new["callsite"]["raw_sha256"] == stamp["files"]["Module.bsl"]
            and new["template_declaration"]["raw_sha256"] == stamp["files"]["Delivery.xml"], "CALLER")
    local = {}
    for key in SIDES:
        item, source = details[key], review["sides"][key]
        require(item["project_id"] == project and item["runtime_observed"] is False
                and item["analyzer_started"] is False and item["selected"] == source["selected"]
                and item["archive"]["raw_sha256"] == source["archive_sha256"] == stamp["files"][key + ".bin"]
                and item["archive"]["source"] == "base/CommonTemplates/Delivery/Ext/Template.bin", "ARCHIVE")
        local[key] = dict(source, snapshot=item["snapshot_id"])
    require(len({p["snapshot"] for p in [*review["sides"].values(), *local.values()]}) == 4, "PAIR")
    ref = reading["source"]["ref"]
    current = local["new"]["snapshot"]
    require(ref == dict(snapshot=dict(project_id=project, snapshot_id=current, manifest_hash=current), layer_id="base",
                        relative_path="CommonModules/Shipping/Ext/Module.bsl", raw_sha256=stamp["files"]["Module.bsl"]),
            "SOURCE")
    link = dict(schema=SCHEME, inputs=stamp, linux_review_id=review["review_id"],
                linux_projection_sha256=review["editor"]["linux_projection_sha256"], project_id=project, sides=local)
    report = dict(schema=1, profile="owned-delivery-review-linux-x86_64", zword=review["zword"], project_id=project,
                  **local, archive_source=new["archive"]["source"], template_declaration=new["template_declaration"],
                  callsite=new["callsite"], comparison=review["comparison"], explanation=review["explanation"],
                  runtime_observed=False, analyzer_started=False, call_to_export_confirmed=False, review_id=hashed(link))
    require(report["review_id"] != review["review_id"], "LOCAL_ID")
    pins = dict(previous_snapshot=local["old"]["snapshot"], review_id=report["review_id"], report_sha256=hashed(report))
    return report, pins


def products(temp, stamp, binding, windows):
    """Accept only artifacts from the exact Windows producer that Linux consumed."""
    src = stamp["context"]["source"]
    kit_input = temp / "owned-kit"
    kit, = (kit_input / "core-kit").glob("rentgen-core-*-windows-py311.zip")
    vsix, = kit_input.glob("rentgen-companion-*-development.vsix")
    files = wire.unpack(wire.read(temp / "owned-editor-input/owned-editor.zip", wire.ARCHIVE_LIMIT), windows)
    receipt = wire.decoded(files["acceptance.json"])
    installed = receipt["artifact_bindings"]
    wasm = wire.build(wire.decoded(files["wasm-build.json"]), "x86_64-pc-windows-msvc", src, files["workbench.wasm"])
    module = temp / "owned-semantic/_rentgen_semantic.pyd"
    require(receipt["source_commit"] == receipt["trigger_head"] == src and receipt["accepted"] is True
            and receipt["all_editor_process_trees_closed"] is True
            and receipt["exact_source_and_installed_bytes_verified"] is True
            and installed["files_unchanged"] is True and installed["licenses_and_notices_retained"] is True
            and installed["workbench_wasm_sha256"] == wasm == binding["windows_wasm_sha256"]
            and installed["source_inventory_sha256"] == binding["source_inventory_sha256"]
            and installed["vsix_sha256"] == binding["vsix_sha256"] == wire.digest(wire.read(vsix, 16 * wire.MIB))
            and installed["semantic_module_sha256"] == wire.digest(wire.read(module, 32 * wire.MIB))
            and installed["kit_sha256"] == wire.digest(wire.read(kit, 128 * wire.MIB)), "ARTIFACTS")
    return kit, vsix, files["workbench.wasm"], module, installed


def attest(temp):
    actual, pin, archive = expected()
    stamp, review, binding = inventory(temp / "owned-fixture", actual, pin, archive)
    require(stamp == wire.decoded(os.environ["OWNED_LINUX_STAMP"]), "STAMP")
    chain = dict(semantic=wire.producer("SEMANTIC"), fixture=wire.producer("FIXTURE"))
    ids = [chain["fixture"]["id"], chain["semantic"]["id"], archive["id"],
           *(binding[k]["id"] for k in ("kit", "module", "evidence"))]
    require(len(set(ids)) == len(ids), "REUSED_ID")
    return stamp, review, binding, chain, products(temp, stamp, binding, pin)


LOCAL_MODES = {"init", "read", "revoke", "restore"}
LOCAL_CODES = {"OWNED_LOCAL_" + label for label in (
    "ACCESS ARCHIVE AUDIT BINDING COMMAND CONTROL DENIAL FILE FRAME HEAD HOST INPUTS LAYERS PAIR "
    "PROFILE PROGRESS PROJECT PUBLISH RECEIPT SOURCE TOOLS"
).split()}
WINDOW_CODES = {"OWNED_EDITOR_BINDING_MISMATCH"}
for prefix, labels in (
    ("BRIDGE", "ARCHIVE ARTIFACTS CALLER CHECKOUT CURRENT EDITOR ENTRIES HOST IDENTITY INPUTS INSTALL "
               "INTERPRETER JOB KIT LINES LINUX_WINDOW LOCAL_ID MODE OBSERVATION ORDER PAIR PRODUCER "
               "PRODUCT PROJECT PROVENANCE READBACK RECEIPT RECHECK RESTORE RETRY REUSED_ID REVOKE "
               "SELECTION SIZE SOURCE STAMP WINDOW WORKSPACE WORKSPACE_CHANGED"),
    ("PIPE", "ACL ACL_FREE CLOSE CLOSED CONNECT CREATE DISCONNECTED EXIT EXTRA_REQUEST FRAME HOST "
             "INCOMPLETE ORDER OWNER PEER READ REQUEST TIMEOUT WRITE"),
    ("WINDOW", "ACTIVATE BYTES_CHANGED COMPANION COMPARE CONCEAL DISK DISPLAY EDITOR EDITOR_CHANGED "
               "EDITOR_VERSION ENV EXPLANATION EXTENSION EXTENSIONS EXTRA_REQUEST FILE FORCED_EXIT FRAME "
               "HOST INCOMPLETE INDEX INSTALL INSTALL_CHANGED INSTALL_TIMEOUT NEW_OBSERVATION NEW_SOCKET "
               "NO_OBSERVATION OBSERVATION OBSERVER OBSERVER_CHANGED OBSERVER_SOURCE OBSOLETE ORDER ORIGIN "
               "PATH PEER PEER_DEPTH PEER_ORIGIN PREPARED PROCESS PROCESS_TIMEOUT PROFILE PROJECT RECEIPT "
               "REOPEN RETRY RETURN ROOT_CHANGED SELECT SOURCE START START_TIMEOUT TEMP TIMEOUT TREE VSIX "
               "WASM WASM_CHANGED"),
):
    WINDOW_CODES.update("OWNED_" + prefix + "_" + label for label in labels.split())


def safe_code(code, window):
    if code in LOCAL_CODES or re.fullmatch(r"OWNED_LOCAL_STEP_[0-9]{1,4}", code):
        return True
    return window and (code in WINDOW_CODES or re.fullmatch(
        r"OWNED_BRIDGE_(?:STEP_[0-9]{1,4}|(?:WINDOW|INIT|READ|REVOKE|RESTORE)_(?:EXIT|STDERR|MIXED|OUTPUT|TIMEOUT))",
        code,
    ) is not None)


def private_call(command, cwd, stdin, env, timeout, mode):
    require(mode == "window" or mode in LOCAL_MODES, "MODE")
    prefix = "OWNED_BRIDGE_" + mode.upper() + "_"
    try:
        result = subprocess.run(list(map(str, command)), input=canonical(stdin), capture_output=True, cwd=cwd,
                                env=env, timeout=timeout)
    except subprocess.TimeoutExpired:
        raise RuntimeError(prefix + "TIMEOUT") from None
    if result.returncode != 0 or result.stderr:
        # Only one approved ASCII failure on its own channel can cross the boundary.
        if result.returncode == 0:
            raise RuntimeError(prefix + "STDERR")
        if result.stdout:
            raise RuntimeError(prefix + "MIXED")
        if not result.stderr:
            raise RuntimeError(prefix + "EXIT")
        match = re.fullmatch(rb"(OWNED_[A-Z_0-9]{1,64})(?:\r?\n)?", result.stderr)
        if match:
            code = match[1].decode("ascii")
            if safe_code(code, mode == "window"):
                raise RuntimeError(code)
        raise RuntimeError(prefix + "OUTPUT")
    require(0 < len(result.stdout) <= 65536, "SIZE")
    return wire.decoded(result.stdout)


def local_call(root, module, installed, stamp, desktop, mode, timeout=45):
    args = dict(inputs=str(root.parent / "owned-fixture"), scanner=str(root / "kit" / kit_name(root) / "bsl-scan.exe"),
                scanner_sha256=installed["scanner_sha256"], semantic=str(module),
                semantic_sha256=installed["semantic_module_sha256"], review_sha256=stamp["files"]["owned-review.json"])
    return private_call([root / "python/python.exe", "-I", "-B", "-X", "utf8", HERE / "owned_local.py", mode],
                        root, args, desktop.workbench.clean_env(), timeout, mode)


def window(temp, root, desktop):
    """Run in the private interpreter, never inside the extension host."""
    pipe_api = desktop.inputs.load(HERE / "owned_pipe.py", "owned_pipe_bridge")
    stamp, review, binding, chain, (_, vsix, _, module, installed) = attest(temp)
    python = root / "python/python.exe"
    require(Path(sys.executable).resolve(strict=True) == python and Path(sys.prefix).resolve() == python.parent,
            "INTERPRETER")
    operations = []

    def local(mode, timeout=45):
        operations.append(mode)
        return local_call(root, module, installed, stamp, desktop, mode, timeout)

    issued = local("init")
    report, pins = projection(review, stamp, issued)
    ready = desktop.prepare(root, vsix, installed["vsix_sha256"])
    with pipe_api.OwnedPipe(timeout=130) as pipe:
        env = dict(PROFILE=str(root / "wasm"), WASM=installed["workbench_wasm_sha256"],
                   PROJECT=report["project_id"], PIPE=pipe.name[-64:], REPORT=pins["report_sha256"])

        def exchange(child):
            pipe.connect(child)
            for operation in ("source", "compare", "return"):
                pipe.receive(operation)
                current = local("read", min(13, pipe.remaining()))
                require(current == issued and projection(review, stamp, current) == (report, pins), "CURRENT")
                row = current["source"]
                frame = dict(source=row)
                if operation == "source":
                    frame.update(ref=row["ref"], pins=pins)
                elif operation == "compare":
                    frame["report"] = report
                pipe.answer(frame)
            pipe.receive("reopen")
            refusal = local("revoke", min(13, pipe.remaining()))
            require(refusal == DENIED, "REVOKE")
            pipe.answer(refusal)
            pipe.finish()
            return report["explanation"], stamp["files"]["Module.bsl"]

        observation = desktop.run(root, vsix, installed["vsix_sha256"],
                                  {"RENTGEN_OWNED_WINDOWS_" + k: v for k, v in env.items()}, exchange, prepared=ready)
    require(local("read") == DENIED, "RETRY")
    require(local("restore") == issued and local("read") == issued, "RESTORE")
    require(operations == ["init", "read", "read", "read", "revoke", "read", "restore", "read"], "ORDER")
    linux = review["editor"]["window"]["observation"]
    observed = observation["observation"]
    require(all(observed[k] == linux[k] for k in ("source_sha256", "focus", "selections", "columns",
                                                 "review_lines_sha256", "revoked", "retry", "concealed_sha256"))
            and observation["process_tree_closed"] is True and observation["installed_bytes_rechecked"] is True
            and observation["wasm_sha256"] == installed["workbench_wasm_sha256"]
            and observation["install"]["vsix_sha256"] == installed["vsix_sha256"], "OBSERVATION")
    return dict(schema=1, scope=SCHEME, **stamp, artifacts=chain, binding=binding, window=observation,
                linux_review_id=review["review_id"], linux_projection_sha256=review["editor"]["linux_projection_sha256"],
                local_review_id=pins["review_id"], report_sha256=pins["report_sha256"],
                local_snapshots=[report[k]["snapshot"] for k in SIDES], authorizations=operations,
                linux_lines_matched=True, restored=True, revoked=DENIED, engine_started_on_windows=False,
                runtime_observed=False, call_to_export_confirmed=False, native_session=False, release_authority=False)


def kit_name(root):
    kit, = (root / "kit").iterdir()
    require(kit.is_dir() and not kit.is_symlink() and (kit / "bsl-scan.exe").is_file(), "KIT")
    return kit.name


def public_result(result, stamp, review, binding, chain, pins, desktop, *, reading):
    # This is the only boundary between the isolated child and the published
    # observation. Reject unexpected peer fields rather than redacting by name.
    required = {"schema", "scope", "context", "files", "artifacts", "binding", "window", "linux_review_id",
                "linux_projection_sha256", "local_review_id", "report_sha256", "local_snapshots",
                "authorizations", "linux_lines_matched", "restored", "revoked", "engine_started_on_windows",
                "runtime_observed", "call_to_export_confirmed", "native_session", "release_authority"}
    require(type(result) is dict and set(result) == required
            and type(result["schema"]) is int and result["schema"] == 1
            and result["scope"] == SCHEME and result["context"] == stamp["context"] and result["files"] == stamp["files"]
            and canonical(result["binding"]) == canonical(binding) and result["artifacts"] == chain and result["revoked"] == DENIED
            and result["linux_review_id"] == review["review_id"]
            and result["linux_projection_sha256"] == review["editor"]["linux_projection_sha256"]
            and result["linux_lines_matched"] is result["restored"] is True
            and all(result[k] is False for k in ("engine_started_on_windows", "runtime_observed",
                                                 "call_to_export_confirmed", "native_session", "release_authority"))
            and result["authorizations"] == ["init", "read", "read", "read", "revoke", "read", "restore", "read"],
            "RECEIPT")
    require(type(reading) is dict and set(reading) == {"metadata", "source"}, "READBACK")
    report, expected = projection(review, stamp, reading)
    pair = result["local_snapshots"]
    require(type(pair) is list and pair == [report[k]["snapshot"] for k in SIDES]
            and result["local_review_id"] == expected["review_id"]
            and result["report_sha256"] == expected["report_sha256"]
            and all(type(value) is str and re.fullmatch("[a-f0-9]{64}", value)
                    for value in [*pair, result["local_review_id"], result["report_sha256"]])
            and len({*pair, *(review["sides"][k]["snapshot"] for k in SIDES)}) == 4, "IDENTITY")
    window = result["window"]
    require(set(window) == {"schema", "scope", "install", "observer_sha256", "wasm_sha256", "observation",
                            "jobs", "process_tree_closed", "installed_bytes_rechecked", "native_session"}
            and type(window["schema"]) is int and window["schema"] == 1
            and window["scope"] == "installed-owned-review-vscodium-windows-x64"
            and window["process_tree_closed"] is window["installed_bytes_rechecked"] is True
            and window["native_session"] is False and window["wasm_sha256"] == pins["workbench_wasm_sha256"]
            and window["observer_sha256"] == wire.digest(wire.read(HERE / "owned-window.cjs", 32768))
            and set(window["jobs"]) == {"install", "window"}, "WINDOW")
    for job in window["jobs"].values():
        require(set(job) == {"exit_code", "active_before_owned_cleanup", "cleanup_complete"}
                and type(job["exit_code"]) is int and job["exit_code"] == 0 and job["cleanup_complete"] is True
                and type(job["active_before_owned_cleanup"]) is int
                and 0 <= job["active_before_owned_cleanup"] < 65536, "JOB")
    install = window["install"]
    require(set(install) == {"version", "api_version", "commit", "archive_sha256", "editor_exe_sha256",
                             "editor_tree_sha256", "vsix_sha256", "companion_id", "companion_version",
                             "companion_tree_sha256"}
            and install["version"] == desktop.PIN["version"] and install["api_version"] == desktop.PIN["api_version"]
            and install["archive_sha256"] == desktop.PIN["sha256"] and install["companion_id"] == desktop.COMPANION
            and install["companion_version"] == review["editor"]["window"]["observation"]["companion_version"]
            and install["editor_exe_sha256"] == pins["editor_exe_sha256"]
            and install["vsix_sha256"] == pins["vsix_sha256"] and re.fullmatch("[a-f0-9]{40}", install["commit"])
            and all(re.fullmatch("[a-f0-9]{64}", install[k]) for k in ("editor_tree_sha256", "companion_tree_sha256")),
            "INSTALL")
    observed = desktop.shared.verify_observation(window["observation"], review["explanation"],
                                                  stamp["files"]["Module.bsl"], install)
    require(observed["review_lines_sha256"] == review["editor"]["window"]["observation"]["review_lines_sha256"],
            "LINES")


def _directory(path):
    info = path.lstat()
    require(stat.S_ISDIR(info.st_mode) and not getattr(info, "st_file_attributes", 0) & 0x400, "WORKSPACE_CHANGED")
    return info


def _check_root(work, identity):
    for parent in reversed(work.parents):
        _directory(parent)
    require(identity.st_ino and os.path.samestat(identity, _directory(work)), "WORKSPACE_CHANGED")


@contextmanager
def _workspace(temp):
    # Check the entire private tree before deleting anything. Leave an
    # ambiguous workspace untouched for the ephemeral runner to discard.
    require(temp.is_absolute() and ".." not in temp.parts, "WORKSPACE")
    work = temp / ("rg-editor-" + secrets.token_hex(6))
    for parent in reversed(work.parents):
        _directory(parent)
    work.mkdir(mode=0o700)
    identity = _directory(work)
    try:
        yield work, identity
    finally:
        _check_root(work, identity)
        allowed = {"evidence", "kit", "python", "wasm", "profile", "desktop"}
        pending = [work]
        while pending:
            directory = pending.pop()
            _directory(directory)
            for path in directory.iterdir():
                info = path.lstat()
                require(not getattr(info, "st_file_attributes", 0) & 0x400
                        and info.st_dev == identity.st_dev, "WORKSPACE_CHANGED")
                if stat.S_ISDIR(info.st_mode):
                    require(directory != work or path.name in allowed, "WORKSPACE_CHANGED")
                    pending.append(path)
                else:
                    require(directory != work and stat.S_ISREG(info.st_mode) and info.st_nlink == 1,
                            "WORKSPACE_CHANGED")
        _check_root(work, identity)
        shutil.rmtree(work)


def _attempt(temp, work, identity, desktop):
    private = work / "evidence"
    private.mkdir()
    stamp, review, binding, chain, (kit_zip, vsix, wasm, module, pins) = attest(temp)
    src = stamp["context"]["source"]
    installed, tooling = desktop.workbench, desktop.inputs
    checkout = tooling.bind_checkout(ROOT, src, src, vsix)
    require(wire.digest(json.dumps(checkout["files"], sort_keys=True).encode()) == pins["source_inventory_sha256"],
            "CHECKOUT")
    delivery = tooling.load(HERE.parent / "verify_service_scm_delivery.py", "owned_delivery")
    build = wire.decoded(wire.read(kit_zip.parent / "acceptance.json", 8 * wire.MIB))
    require(delivery.validate_provenance(kit_zip, build, src) == pins["kit_sha256"], "PROVENANCE")
    kit, wheel, manifest = delivery.unpack(kit_zip, work / "kit", src, build)
    require(tooling.digest(wheel) == pins["wheel_sha256"]
            and tooling.digest(kit / "bsl-scan.exe") == pins["scanner_sha256"], "KIT")
    runtime = work / "python"
    copied = delivery.copy_interpreter(runtime)
    python = runtime / "python.exe"
    for label, args in (
        ("ensurepip", ["ensurepip", "--default-pip"]),
        ("install", ["pip", "install", "--no-index", "--require-hashes", "--only-binary=:all:",
                     "--find-links", kit, "--find-links", kit / "wheels", "-r", kit / "mcp-requirements.lock"]),
        ("check", ["pip", "check"]),
    ):
        installed.command([python, "-I", "-B", "-m", *args], work, private, label)
    inventory_before = installed.installed_files(wheel, runtime, checkout)
    require(len(inventory_before) == pins["installed_product_files"]
            and delivery.direct_probe(python, env=installed.clean_env())["version"] == manifest["version"], "INSTALL")
    profile = work / "wasm"
    profile.mkdir()
    with (profile / "workbench.wasm").open("xb") as stream:
        stream.write(wasm)
    # Do not pass tokens, command files or service endpoints to the child.
    keys = {"GITHUB_ACTIONS", "GITHUB_SHA", "GITHUB_REF", "GITHUB_EVENT_NAME", "GITHUB_REPOSITORY",
            "GITHUB_RUN_ID", "GITHUB_RUN_ATTEMPT", "RUNNER_OS", "RUNNER_ARCH", "RUNNER_ENVIRONMENT", "RUNNER_TEMP",
            "ARCHIVE_ID", "ARCHIVE_DIGEST", "SEMANTIC_ID", "SEMANTIC_DIGEST", "FIXTURE_ID", "FIXTURE_DIGEST",
            "OWNED_LINUX_STAMP", "OWNED_EDITOR_PIN"}
    env = installed.clean_env() | {k: os.environ[k] for k in keys if k in os.environ}
    result = private_call([python, "-I", "-B", "-X", "utf8", Path(__file__).resolve(), "window"], work, {}, env,
                          850, "window")
    recheck = {wheel: "wheel_sha256", kit / "bsl-scan.exe": "scanner_sha256",
               work / "profile/_rentgen_semantic.pyd": "semantic_module_sha256",
               profile / "workbench.wasm": "workbench_wasm_sha256"}

    def verify_installation():
        _check_root(work, identity)
        require(all(wire.digest(wire.read(path, 64 * wire.MIB)) == pins[k] for path, k in recheck.items()), "PRODUCT")
        require(installed.installed_files(wheel, runtime, checkout) == inventory_before
                and tooling.bind_checkout(ROOT, src, src, vsix)["files"] == checkout["files"]
                and all(tooling.digest(runtime / name) == h for name, h in copied.items())
                and attest(temp)[0] == stamp, "RECHECK")

    # Reopen the restored project from the parent, independently of the
    # window's eight authorizations. Never include the source frame in output.
    verify_installation()
    reading = local_call(work, module, pins, stamp, desktop, "read")
    public_result(result, stamp, review, binding, chain, pins, desktop, reading=reading)
    verify_installation()
    hashes = {k: pins[k] for k in ("kit_sha256", "wheel_sha256", "scanner_sha256", "semantic_module_sha256",
                                  "workbench_wasm_sha256", "vsix_sha256")}
    result.update(installed=hashes, installed_files=len(inventory_before), installed_unchanged=True,
                  bootstrap_authorizations=["read"])
    return result


def bootstrap(temp, desktop):
    """Install the verified kit offline and run the checked-out verifier with its interpreter."""
    require(sys.platform == "win32" and sys.flags.isolated and sys.version_info[:2] == (3, 11)
            and temp == Path(os.environ["RUNNER_TEMP"]) and shutil.disk_usage(temp).free >= 4 * 1024**3, "HOST")
    with _workspace(temp) as (work, identity):
        desktop._host(work)
        result = _attempt(temp, work, identity, desktop)
    with (temp / "owned-windows.json").open("xb") as stream:
        stream.write(canonical(result) + b"\n")


def main(mode):
    temp = Path(os.environ["RUNNER_TEMP"]).resolve(strict=True)
    if mode == "seal":
        seal(temp)
        return
    require(sys.platform == "win32" and mode in ("bootstrap", "window") and sys.flags.isolated, "MODE")
    desktop = SimpleNamespace(**runpy.run_path(str(HERE / "owned_desktop.py")))
    if mode == "bootstrap":
        bootstrap(temp, desktop)
        return
    root = Path(sys.executable).resolve(strict=True).parent.parent
    require(root.parent == temp and re.fullmatch(r"rg-editor-[0-9a-f]{12}", root.name), "WORKSPACE")
    sys.stdout.buffer.write(canonical(window(temp, root, desktop)) + b"\n")


if __name__ == "__main__":
    try:
        main(sys.argv[1])
    except Exception as error:
        code = str(error)
        # Fixed code and deepest checked-out location only, never log paths or
        # contents from the installed profile or the analyzer.
        if not safe_code(code, True):
            frame = error.__traceback__
            line = 0
            while frame:
                if frame.tb_frame.f_code.co_filename == __file__:
                    line = frame.tb_lineno
                frame = frame.tb_next
            code = "OWNED_BRIDGE_STEP_" + str(line)
        print(code, file=sys.stderr)
        raise SystemExit(1) from None
