"""Hosted Windows CI only. Install Companion and observe one real, empty window.

Prepare before opening the private pipe. The caller owns the temporary root,
the endpoint and the Core exchange. Only the editor child runs inside our Job.
"""
from io import BytesIO
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import time
from typing import NamedTuple
from zipfile import ZipFile

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
try:
    import archive
    import inputs
    import owned_window as shared
    import supervisor
    workbench = inputs.load(HERE / "run.py", "owned_desktop_workbench")
finally:
    sys.path.pop(0)
binding = inputs.load(HERE.parent / "owned_editor_binding.py", "owned_desktop_binding")
PIN = inputs.PINS["editor"]
COMPANION = "rentgen.project-companion"
KEYS = {"RENTGEN_OWNED_WINDOWS_" + name for name in ("PROFILE", "WASM", "PROJECT", "PIPE", "REPORT")}
DIRECTORIES = ("temp", "user-profile", "app-data", "local-app-data", "observer", "extensions")
require = shared.require


class _Prepared(NamedTuple):
    base: Path
    identity: os.stat_result
    vsix: Path
    install: dict
    bundle: dict
    job: dict


def _plain(path):
    require(path.is_absolute() and ".." not in path.parts, "PATH")
    for parent in (*reversed(path.parents), path):
        archive._plain_directory(parent)


def _read(path, limit):
    _plain(path.parent)
    require(path.lstat().st_nlink == 1, "FILE")
    return binding.read(path, limit)


def _digest(entries):
    return binding.digest(binding.encoded(entries).encode())


def _host(root):
    require(sys.platform == "win32" and sys.maxsize > 2**32
            and os.environ.get("GITHUB_ACTIONS") == "true" and os.environ.get("RUNNER_OS") == "Windows"
            and os.environ.get("RUNNER_ARCH") == "X64"
            and os.environ.get("RUNNER_ENVIRONMENT", "github-hosted") == "github-hosted", "HOST")
    temp = Path(os.environ["RUNNER_TEMP"])
    require(temp.is_absolute() and re.fullmatch("[a-zA-Z]:", temp.drive) and temp in root.parents, "TEMP")
    _plain(root)
    require(root.resolve(strict=True) == root, "TEMP")


def _package(vsix, expected):
    raw = _read(vsix, 16 * binding.MIB)
    require(binding.digest(raw) == expected, "VSIX")
    with ZipFile(BytesIO(raw)) as package:
        metadata = binding.decoded(package.read("extension/package.json"))
    require(metadata["publisher"] + "." + metadata["name"] == COMPANION
            and metadata["main"] == "./extension.cjs"
            and re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", metadata["version"]), "COMPANION")
    return raw, metadata["version"]


def _location(location, path):
    expected = path.as_posix()
    if (type(location) is not dict or location.get("scheme") != "file"
            or any(location.get(key) for key in ("authority", "query", "fragment"))):
        return False
    if path.drive:
        # Only the drive letter can change case in a local VS Code URI.
        return location.get("path") in ("/" + expected[0].upper() + expected[1:],
                                        "/" + expected[0].lower() + expected[1:])
    return location.get("path") == expected


def _installed(base, raw, version):
    extensions = base / "extensions"
    extension = extensions / (COMPANION + "-" + version)
    _plain(extension)
    for entry in extensions.iterdir():
        if entry.name == extension.name:
            continue
        require(entry.name in {"extensions.json", ".obsolete"}, "EXTENSIONS")
        data = _read(entry, binding.MIB)
        if entry.name == ".obsolete":
            require(binding.decoded(data) == {}, "OBSOLETE")
            continue
        # The index is an array. Reject repeated keys in its nested objects.
        wrapped = binding.decoded(b'{"extensions":' + data + b'}')
        items = wrapped["extensions"]
        require(set(wrapped) == {"extensions"} and type(items) is list and len(items) == 1, "INDEX")
        item = items[0]
        require(item["identifier"]["id"] == COMPANION and item["version"] == version
                and item.get("relativeLocation", extension.name) == extension.name
                and ("location" not in item or _location(item["location"], extension)), "INDEX")
    return _digest(workbench.companion_files(extension, BytesIO(raw)))


def _profile(root, env):
    require(set(env) == KEYS and all(type(value) is str for value in env.values()), "ENV")
    for key in ("WASM", "PIPE", "REPORT"):
        require(re.fullmatch("[0-9a-f]{64}", env["RENTGEN_OWNED_WINDOWS_" + key]), "ENV")
    project = env["RENTGEN_OWNED_WINDOWS_PROJECT"]
    require(project != "11111111-1111-4111-8111-111111111111" and
            re.fullmatch(r"[a-f0-9]{8}-[a-f0-9]{4}-4[a-f0-9]{3}-[89ab][a-f0-9]{3}-[a-f0-9]{12}", project), "PROJECT")
    profile = root / "wasm"
    require(env["RENTGEN_OWNED_WINDOWS_PROFILE"] == str(profile), "PROFILE")
    _plain(profile)
    require([p.name for p in profile.iterdir()] == ["workbench.wasm"], "PROFILE")
    wasm = binding.digest(_read(profile / "workbench.wasm", 4 * binding.MIB))
    require(wasm == env["RENTGEN_OWNED_WINDOWS_WASM"], "WASM")
    return wasm


def _launch(base, vsix, version, owned=None):
    system = Path(os.environ["SYSTEMROOT"])
    env = {key.upper(): value for key, value in os.environ.items() if key.upper() in {
        "SYSTEMROOT", "WINDIR", "SYSTEMDRIVE", "COMSPEC", "PATHEXT", "NUMBER_OF_PROCESSORS",
        "PROCESSOR_ARCHITECTURE", "SESSIONNAME",
    }}
    env.update(PATH=os.pathsep.join((str(system / "System32"), str(system))),
               TEMP=str(base / "temp"), TMP=str(base / "temp"), HOME=str(base / "user-profile"),
               USERPROFILE=str(base / "user-profile"), APPDATA=str(base / "app-data"),
               LOCALAPPDATA=str(base / "local-app-data"))
    editor = str(base / "editor/VSCodium.exe")
    if owned is None:
        env["ELECTRON_RUN_AS_NODE"] = "1"
        return supervisor.editor_command(dict(editor=editor, vsix=str(vsix)), base, "install"), env
    require(set(owned) == KEYS, "ENV")
    env.update(owned, RENTGEN_WINDOW_RESULT=str(base / "observed.json"),
               RENTGEN_WINDOW_EXTENSION=str(base / "extensions" / (COMPANION + "-" + version)))
    return [editor, "--user-data-dir", str(base / "editor-user"), "--extensions-dir", str(base / "extensions"),
            "--extensionDevelopmentPath=" + str(base / "observer"), "--new-window",
            "--skip-welcome", "--skip-release-notes", "--disable-gpu", "--disable-updates", "--disable-telemetry"], env


def _spawn(owner, base, args, env, sink):
    # CreateProcessW inherits this single-threaded controller's environment.
    # Restore it immediately, before giving the live Job to the Core exchange.
    original = dict(os.environ)
    try:
        os.environ.clear()
        os.environ.update(env)
        return owner(subprocess.list2cmdline(args), args[0], sink, sink, cwd=base)
    finally:
        os.environ.clear()
        os.environ.update(original)


def _job(base, launch, exchange=None, start_by=None):
    from rentgen_core.native_process import OwnedProcess
    args, env = launch
    deadline = time.monotonic() + 120
    outcome = None
    label = "INSTALL" if exchange is None else "PROCESS"
    with open(os.devnull, "wb") as sink:
        with _spawn(OwnedProcess, base, args, env, sink) as child:
            if exchange is not None:
                require(time.monotonic() < start_by, "START_TIMEOUT")
                require(child.poll() is None and child.job.handle, "START")
                outcome = exchange(child)
            remaining = deadline - time.monotonic()
            require(remaining > 0, label + "_TIMEOUT")
            try:
                status = child.wait(timeout=remaining)
            except subprocess.TimeoutExpired:
                raise RuntimeError("OWNED_WINDOW_" + label + "_TIMEOUT") from None
            active = child.job.active()
    require(child.handle is None and child.job.handle is None, "TREE")
    require(status == 0, label)
    return dict(exit_code=status, active_before_owned_cleanup=active, cleanup_complete=True), outcome


def prepare(root, vsix, vsix_sha256):
    """Do all network, extraction and installation work before the pipe exists."""
    root, vsix = Path(root), Path(vsix)
    _host(root)
    require(shutil.disk_usage(root).free >= 3 * 1024**3, "DISK")
    raw, version = _package(vsix, vsix_sha256)
    observer = _read(HERE / "owned-window.cjs", 32768)
    source = os.environ["GITHUB_SHA"]
    require(re.fullmatch("[0-9a-f]{40}", source) and binding.git("rev-parse", "HEAD").decode().strip() == source
            and binding.git("show", source + ":scripts/verification/editor_workbench/owned-window.cjs") == observer,
            "OBSERVER")
    base = root / "desktop"
    archive._new_destination(base)
    base.mkdir(mode=0o700)
    identity = base.lstat()
    for name in DIRECTORIES:
        (base / name).mkdir(mode=0o700)
    settings = base / "editor-user/User"
    settings.mkdir(parents=True)
    inputs.save(settings / "settings.json", {
        "update.mode": "none", "extensions.autoCheckUpdates": False, "extensions.autoUpdate": False,
        "extensions.ignoreRecommendations": True, "telemetry.telemetryLevel": "off",
        "files.autoSave": "off", "files.eol": "\n", "window.restoreWindows": "none", "workbench.startupEditor": "none",
    })
    manifest = dict(name="owned-window-observer", publisher="rentgen", version="0.0.1",
                    main="./owned-window.cjs", engines=dict(vscode="^1.101.0"),
                    activationEvents=["onStartupFinished"])
    inputs.save(base / "observer/package.json", manifest)
    with (base / "observer/owned-window.cjs").open("xb") as out:
        out.write(observer)
    bundle = workbench.tree(base / "observer")
    require(set(bundle) == {"owned-window.cjs", "package.json"}
            and bundle["owned-window.cjs"]["sha256"] == binding.digest(observer)
            and binding.decoded(_read(base / "observer/package.json", 4096)) == manifest, "OBSERVER")
    inputs.download("editor", base / "editor.zip")
    editor = base / "editor"
    entries = archive.extract_verified(base / "editor.zip", editor, sha256=PIN["sha256"], size_bytes=PIN["size_bytes"])
    require({"VSCodium.exe", "resources/app/out/cli.js", "resources/app/product.json",
             "resources/app/package.json"} <= entries.keys()
            and all(any(label in name.casefold() for name in entries)
                    for label in ("license", "thirdpartynotices")), "EDITOR")
    product = binding.decoded(_read(editor / "resources/app/product.json", 4 * binding.MIB))
    package = binding.decoded(_read(editor / "resources/app/package.json", 4 * binding.MIB))
    require(package["version"] == product["version"] == PIN["version"]
            and re.fullmatch("[0-9a-f]{40}", product["commit"]), "EDITOR_VERSION")
    require(_read(vsix, len(raw)) == raw, "VSIX")
    job, _ = _job(base, _launch(base, vsix, version))
    installed = _installed(base, raw, version)
    require(workbench.tree(editor) == entries and workbench.tree(base / "observer") == bundle, "INSTALL_CHANGED")
    install = dict(version=PIN["version"], api_version=PIN["api_version"], commit=product["commit"],
                   archive_sha256=PIN["sha256"], editor_exe_sha256=entries["VSCodium.exe"]["sha256"],
                   editor_tree_sha256=_digest(entries), vsix_sha256=vsix_sha256,
                   companion_id=COMPANION, companion_version=version, companion_tree_sha256=installed)
    return _Prepared(base, identity, vsix, install, bundle, job)


def _verify(ready, vsix_sha256):
    base, install = ready.base, ready.install
    for name in (*DIRECTORIES, "editor", "editor-user/User"):
        _plain(base / name)
    require(os.path.samestat(ready.identity, base.lstat()), "ROOT_CHANGED")
    raw, version = _package(ready.vsix, vsix_sha256)
    require(version == install["companion_version"] and vsix_sha256 == install["vsix_sha256"]
            and _installed(base, raw, version) == install["companion_tree_sha256"], "INSTALL_CHANGED")
    require(workbench.tree(base / "observer") == ready.bundle, "OBSERVER_CHANGED")
    require(_digest(workbench.tree(base / "editor")) == install["editor_tree_sha256"], "EDITOR_CHANGED")


def _failure_stage(result):
    # An observer refusal may close the pipe before the next Core request.
    # Never use arbitrary file contents or exception text as a diagnostic.
    try:
        value = binding.decoded(_read(result, 16384))
    except (OSError, ValueError, RuntimeError):
        return None
    stage = value.get("error")
    if set(value) == {"error"} and type(stage) is str and stage in shared.STAGES:
        return stage
    return None


def run(root, vsix, vsix_sha256, env, exchange, *, prepared=None):
    """exchange(child) must bound its own IPC and return (explanation, source_sha256)."""
    root, vsix = Path(root), Path(vsix)
    ready = prepare(root, vsix, vsix_sha256) if prepared is None else prepared
    start_by = time.monotonic() + 30
    _host(root)
    require(isinstance(ready, _Prepared) and ready.base == root / "desktop"
            and ready.vsix == vsix and callable(exchange), "PREPARED")
    base = ready.base
    env = dict(env)
    wasm = _profile(root, env)
    _verify(ready, vsix_sha256)
    result = base / "observed.json"
    archive._new_destination(result)
    require(time.monotonic() < start_by, "START_TIMEOUT")
    launch = _launch(base, vsix, ready.install["companion_version"], env)
    try:
        job, (explanation, source_sha) = _job(base, launch, exchange, start_by)
    except Exception:
        stage = _failure_stage(result)
        if stage:
            raise RuntimeError("OWNED_WINDOW_" + stage) from None
        raise
    require(result.exists(), "NO_OBSERVATION")
    observed = shared.verify_observation(binding.decoded(_read(result, 16384)), explanation, source_sha, ready.install)
    _verify(ready, vsix_sha256)
    require(_profile(root, env) == wasm, "WASM_CHANGED")
    return dict(schema=1, scope="installed-owned-review-vscodium-windows-x64", install=ready.install,
                observer_sha256=ready.bundle["owned-window.cjs"]["sha256"], wasm_sha256=wasm, observation=observed,
                jobs=dict(install=ready.job, window=job), process_tree_closed=True,
                installed_bytes_rechecked=True, native_session=False)
