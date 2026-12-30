"""Install one bound Companion in a private, pinned Linux VSCodium tree on CI."""
from contextlib import nullcontext
from hashlib import sha256
from io import BytesIO
import json
import os
from pathlib import Path
import re
import shutil
import stat
import subprocess
import sys
import tarfile
import traceback
from zipfile import ZipFile


HERE = Path(__file__).resolve().parent
# Isolated Python omits the script directory. The existing workbench runner
# imports its helpers as siblings, including when loaded from another harness.
sys.path.insert(0, str(HERE))
try:
    import archive
    import inputs
    companion_files = inputs.load(HERE / "run.py", "owned_workbench").companion_files
finally:
    sys.path.pop(0)

binding = inputs.load(HERE.parent / "owned_editor_binding.py", "owned_linux_binding")
PIN = {
    "version": "1.135.06055", "api_version": "1.135.0", "asset_id": 552377075,
    "product_commit": "1a46a584725d5dd330e0bcd7f5510f24990efcf2",
    "url": "https://github.com/VSCodium/vscodium/releases/download/1.135.06055/VSCodium-linux-x64-1.135.06055.tar.gz",
    "size_bytes": 243185899,
    "sha256": "c09d8ac8dd7f52b09ee159ee24b440541dfd8f937a0f6f88cc428c78e48ee1f2",
    "license": "MIT", "license_url": "https://github.com/VSCodium/vscodium/blob/1.135.06055/LICENSE",
}
COMPANION = "rentgen.project-companion"
DIRECTORY = ("directory",)


def _download(path):
    # The downloader owns its pin table. Load a private instance, leaving the
    # Windows inputs used by run.py and any embedding harness untouched.
    downloader = inputs.load(HERE / "inputs.py", "owned_linux_download")
    downloader.PINS = {"editor": PIN}
    downloader.download("editor", path)


def _plain(path):
    inputs.require(path.is_absolute() and ".." not in path.parts, "Absolute private path required")
    for parent in (*reversed(path.parents), path):
        archive._plain_directory(parent)


def _regular(path):
    info = path.lstat()
    inputs.require(stat.S_ISREG(info.st_mode) and info.st_nlink == 1, "Unexpected file or alias")
    return info


def _name(value):
    name = value.removeprefix("./")
    inputs.require(name and "\\" not in name and ":" not in name and name.isprintable()
                   and all(part not in ("", ".", "..") for part in name.split("/")), "Unsafe tar path")
    return name


def _check_link(name, target, entries):
    # Resolve in the archive namespace only. Even a cancelled component in
    # "a/../b" must be a real directory, never another link.
    parts = name.split("/")[:-1]
    inputs.require(target and not target.startswith("/") and "\\" not in target
                   and ":" not in target and target.isprintable(), "Unsafe symlink")
    for part in target.split("/"):
        inputs.require(not parts or entries.get("/".join(parts)) == DIRECTORY, "Indirect symlink")
        if part == "..":
            inputs.require(parts, "Symlink escapes editor")
            parts.pop()
        elif part not in ("", "."):
            parts.append(part)
    resolved = "/".join(parts)
    inputs.require(resolved in entries and entries[resolved][0] in {"file", "directory"}
                   and not name.startswith(resolved + "/"), "Dangling or cyclic symlink")


def _contents(package, destination):
    """Stream regular files first. No tar path is ever opened through a link."""
    entries, explicit, total = {}, set(), 0
    for index, item in enumerate(package):
        inputs.require(index < archive.MAX_ENTRIES and not item.issparse()
                       and 0 <= item.size <= archive.MAX_MEMBER_BYTES
                       and (item.isreg() or item.size == 0), "Unsupported or oversized tar entry")
        if item.isdir() and item.name == ".":
            continue
        name = _name(item.name)
        inputs.require(name not in explicit and (name not in entries or item.isdir()), "Duplicate tar path")
        explicit.add(name)
        parts = name.split("/")
        for length in range(1, len(parts)):
            parent = "/".join(parts[:length])
            inputs.require(entries.setdefault(parent, DIRECTORY) == DIRECTORY, "Non-directory tar parent")
        inputs.require(len(entries) < archive.MAX_ENTRIES, "Editor tree too large")
        if destination is not None:
            archive._directories(destination, parts if item.isdir() else parts[:-1])
            path = destination / name
        if item.isdir():
            entries[name] = DIRECTORY
        elif item.issym():
            entries[name] = ("link", item.linkname)
        elif item.islnk():
            # Materialize references to earlier plain members as independent files.
            reference = _name(item.linkname)
            inputs.require(reference in entries and entries[reference][0] == "file", "Unsafe hard link")
            entries[name] = entries[reference]
            total += entries[name][1]
            inputs.require(total <= archive.MAX_TOTAL_BYTES, "Expanded editor exceeds limit")
            if destination is not None:
                with (destination / reference).open("rb") as source, path.open("xb") as target:
                    shutil.copyfileobj(source, target)
                path.chmod(entries[name][2])
        else:
            inputs.require(item.type in (tarfile.REGTYPE, tarfile.AREGTYPE), "Special tar entry")
            total += item.size
            inputs.require(total <= archive.MAX_TOTAL_BYTES, "Expanded editor exceeds limit")
            mode = 0o700 if item.mode & 0o111 else 0o600
            digest, size = sha256(), 0
            output = path.open("xb") if destination is not None else nullcontext()
            with output as target, package.extractfile(item) as source:
                while chunk := source.read(1024 * 1024):
                    size += len(chunk)
                    inputs.require(size <= item.size, "Oversized tar payload")
                    digest.update(chunk)
                    if target is not None:
                        target.write(chunk)
            inputs.require(size == item.size, "Truncated tar payload")
            if destination is not None:
                path.chmod(mode)
            entries[name] = ("file", size, mode, digest.hexdigest())
    for name, entry in entries.items():
        if entry[0] == "link":
            _check_link(name, entry[1], entries)
            if destination is not None:
                (destination / name).symlink_to(entry[1])
    return entries


def _inventory(path, destination=None):
    _plain(path.parent)
    info = _regular(path)
    with path.open("rb") as source:
        inputs.require(os.path.samestat(info, os.fstat(source.fileno())), "Archive replaced")
        archive._verify_source(source, PIN["sha256"], PIN["size_bytes"])
        if destination is not None:
            archive._new_destination(destination)
            destination.mkdir(mode=0o700)
        with tarfile.open(fileobj=source, mode="r:gz") as package:
            entries = _contents(package, destination)
        archive._verify_source(source, PIN["sha256"], PIN["size_bytes"])
    return entries


def _check_tree(base, entries):
    _plain(base)
    pending, count = [base], 0
    while pending:
        for path in pending.pop().iterdir():
            count += 1
            entry = entries.get(path.relative_to(base).as_posix())
            inputs.require(entry, "Unexpected editor entry")
            info = path.lstat()
            if entry == DIRECTORY:
                archive._plain_directory(path)
                pending.append(path)
            elif entry[0] == "link":
                inputs.require(stat.S_ISLNK(info.st_mode) and os.readlink(path) == entry[1], "Changed editor link")
            else:
                inputs.require(_regular(path).st_size == entry[1] and stat.S_IMODE(info.st_mode) == entry[2]
                               and inputs.digest(path) == entry[3], "Changed editor file")
    inputs.require(count == len(entries), "Incomplete editor tree")


def _editor(base, entries):
    _check_tree(base, entries)
    app = base / "resources/app"
    for name in ("codium", "resources/app/out/cli.js", "resources/app/product.json", "resources/app/package.json"):
        inputs.require(entries.get(name, (None,))[0] == "file", "Missing editor input")
    product = binding.decoded((app / "product.json").read_bytes())
    package = binding.decoded((app / "package.json").read_bytes())
    # Both manifests carry the distribution build. Only the live extension
    # host reports the API version, checked separately in the window receipt.
    inputs.require(entries["codium"][2] == 0o700 and product.get("applicationName") == "codium"
                   and package.get("name") == "VSCodium"
                   and package.get("version") == product.get("version") == PIN["version"]
                   and product.get("commit") == PIN["product_commit"],
                   "Editor identity mismatch")
    inputs.require(all(any(word in name.lower() and entry[0] == "file" for name, entry in entries.items())
                       for word in ("license", "thirdpartynotices")), "Editor notices missing")
    return product["commit"]


def _vsix(path, expected_sha):
    _plain(path.parent)
    _regular(path)
    raw = binding.read(path, 16 * binding.MIB)
    inputs.require(binding.digest(raw) == expected_sha, "VSIX differs from accepted binding")
    with ZipFile(BytesIO(raw)) as package:
        metadata = binding.decoded(package.read("extension/package.json"))
    inputs.require(metadata["publisher"] + "." + metadata["name"] == COMPANION
                   and re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", metadata["version"]), "Unexpected Companion")
    return raw, metadata["version"]


def installed_extension(extensions, raw, identity, version):
    # The 1.135.0 local VSIX installer creates ExtensionKey(id, version).
    # Only a gallery install puts a target platform in the directory name.
    _plain(extensions)
    name = identity + "-" + version
    for entry in extensions.iterdir():
        if entry.name == name:
            continue
        inputs.require(entry.name in {"extensions.json", ".obsolete"}, "Unexpected installed extension")
        _regular(entry)
        if entry.name == "extensions.json":
            item, = json.loads(binding.read(entry, binding.MIB))
            inputs.require(item["identifier"]["id"] == identity and item["version"] == version
                           and item.get("relativeLocation", name) == name, "Extension index mismatch")
            if "location" in item:
                location = item["location"]
                inputs.require(location["scheme"] == "file" and not location.get("authority")
                               and location["path"] == str(extensions / name), "External extension location")
        else:
            inputs.require(binding.decoded(binding.read(entry, binding.MIB)) == {}, "Obsolete extension")
    _plain(extensions / name)
    return companion_files(extensions / name, BytesIO(raw))


def _companion(extensions, raw, version):
    return installed_extension(extensions, raw, COMPANION, version)


def _receipt(entries):
    return binding.digest(binding.encoded(entries).encode())


def verify(root: Path, vsix: Path, expected_sha: str) -> dict:
    """Recompute from pinned bytes before/after the window. Only install is public."""
    for name in ("home", "tmp", "user-data", "user-data/User"):
        _plain(root / name)
    raw, version = _vsix(vsix, expected_sha)
    entries = _inventory(root / "editor.tar.gz")
    commit = _editor(root / "editor", entries)
    installed = _companion(root / "extensions", raw, version)
    install = dict(version=PIN["version"], api_version=PIN["api_version"], commit=commit,
                   archive_sha256=PIN["sha256"], editor_exe_sha256=entries["codium"][3],
                   editor_tree_sha256=_receipt(entries), vsix_sha256=expected_sha,
                   companion_id=COMPANION, companion_version=version, companion_tree_sha256=_receipt(installed))
    return dict(binary=root / "editor/codium", extensions=root / "extensions",
                extension_path=root / "extensions" / (COMPANION + "-" + version),
                user_data=root / "user-data", install=install)


def _install(root, vsix, *, settings=None):
    for name in ("home", "tmp", "extensions", "user-data/User"):
        (root / name).mkdir(mode=0o700, parents=True)
    inputs.save(root / "user-data/User/settings.json", {
        "update.mode": "none", "extensions.autoCheckUpdates": False, "extensions.autoUpdate": False,
        "extensions.ignoreRecommendations": True, "telemetry.telemetryLevel": "off",
        "workbench.startupEditor": "none", "window.restoreWindows": "none", "files.autoSave": "off",
        **(settings or {}),
    })
    env = dict(PATH="/usr/bin:/bin", LANG="C.UTF-8", HOME=str(root / "home"),
               TMPDIR=str(root / "tmp"), ELECTRON_RUN_AS_NODE="1")
    # Keep this child independent of setup-python's dynamic linker environment.
    command = ["/usr/bin/python3", "-I", "-B", HERE / "linux_tree.py", "100",
               root / "editor/codium", root / "editor/resources/app/out/cli.js",
               "--user-data-dir", root / "user-data", "--extensions-dir", root / "extensions",
               "--install-extension", vsix]
    subprocess.run(command, cwd=root, env=env, check=True, timeout=120, stdin=subprocess.DEVNULL,
                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def prepare():
    inputs.require(sys.platform == "linux" and os.uname().machine == "x86_64"
                   and os.environ.get("GITHUB_ACTIONS") == "true", "GitHub Linux x64 runner required")
    receipt = binding.decoded(os.environ["RENTGEN_EDITOR_BINDING"])
    inputs.require(receipt["scope"] == "owned-windows-editor-bytes-under-linux-node"
                   and receipt["editor_launched"] is False and receipt["context"] == binding.context(),
                   "Wrong editor handoff")
    temp = Path(os.environ["RUNNER_TEMP"])
    root, vsix = temp / "owned-codium", temp / "owned-editor-wasm/source.vsix"
    _plain(temp)
    expected_sha = receipt["vsix_sha256"]
    _vsix(vsix, expected_sha)
    root.mkdir(mode=0o700)
    path = root / "editor.tar.gz"
    _download(path)
    entries = _inventory(path, root / "editor")
    _editor(root / "editor", entries)
    _vsix(vsix, expected_sha)
    _install(root, vsix)
    return verify(root, vsix, expected_sha)


if __name__ == "__main__":
    try:
        inputs.require(sys.argv[1:] == ["prepare"], "Expected prepare")
        print(binding.encoded(prepare()["install"]))
    except Exception as error:
        # Never print subprocess arguments, exception messages, URLs or profiles.
        lines = [line for frame, line in traceback.walk_tb(error.__traceback__) if frame.f_globals is globals()]
        raise SystemExit(f"OWNED_LINUX_EDITOR_PREPARE_FAILED {type(error).__name__} line {lines[-1]}") from None
