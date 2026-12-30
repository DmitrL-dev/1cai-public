"""Bind a same-run Windows editor module to the isolated Linux comparison."""
import hashlib
from io import BytesIO
import json
import os
from pathlib import Path
import re
import runpy
import stat
import subprocess
import sys
from zipfile import ZIP_STORED, ZipFile


ROOT = Path(__file__).resolve().parents[2]
MIB = 1024 * 1024
LIMITS = {"origin.json": 4096, "acceptance.json": 2 * MIB, "wasm-build.json": 8192,
          "NOTICES.txt": 4 * MIB, "workbench.wasm": 4 * MIB}
ARCHIVE_LIMIT = sum(LIMITS.values()) + 4096
LIBRARIES = ("core.cjs", "core-versions.cjs", "rust-index.cjs", "bsl-result.cjs", "tests-result.cjs", "owned-review.cjs")


def require(condition):
    if not condition:
        raise ValueError("OWNED_EDITOR_BINDING_MISMATCH")


def digest(raw):
    return hashlib.sha256(raw).hexdigest()


def encoded(value):
    return json.dumps(value, sort_keys=True, separators=(",", ":"), allow_nan=False)


def decoded(raw):
    def unique(items):
        obj = dict(items)
        require(len(items) == len(obj))
        return obj

    value = json.loads(raw, object_pairs_hook=unique)
    require(type(value) is dict)
    return value


def read(path, limit):
    info = path.lstat()
    require(stat.S_ISREG(info.st_mode) and not getattr(info, "st_file_attributes", 0) & 0x400
            and 0 < info.st_size <= limit)
    with path.open("rb") as stream:
        require(os.path.samestat(info, os.fstat(stream.fileno())))
        data = stream.read(info.st_size + 1)
    require(len(data) == info.st_size)
    return data


def git(*args):
    result = subprocess.run(["git", *args], cwd=ROOT, timeout=30, capture_output=True)
    require(result.returncode == 0 and not result.stderr)
    return result.stdout


def context():
    env = os.environ
    require(env["GITHUB_EVENT_NAME"] == "push" and env["GITHUB_REF"] == "refs/heads/main")
    source, tree, *message = git("show", "-s", "--format=%H%n%T%n%B", "HEAD").splitlines()
    require(source.decode() == env["GITHUB_SHA"] and any(b"[owned-editor]" in line for line in message))
    run = env["GITHUB_RUN_ID"] + "/" + env["GITHUB_RUN_ATTEMPT"]
    require(re.fullmatch(r"[1-9][0-9]*/[1-9][0-9]*", run))
    return dict(repository=env["GITHUB_REPOSITORY"], source=source.decode(), tree=tree.decode(), run=run)


def artifact(identifier, sha256):
    require(type(identifier) is str and re.fullmatch(r"[1-9][0-9]{0,18}", identifier))
    require(type(sha256) is str and re.fullmatch(r"[0-9a-f]{64}", sha256))
    return dict(id=identifier, sha256=sha256)


def producer(name):
    return artifact(os.environ[name + "_ID"], os.environ[name + "_DIGEST"].removeprefix("sha256:"))


def check_origin(origin, actual, transfer):
    require(set(origin) == {"context", "kit", "module", "evidence", "vsix_sha256"}
            and origin["context"] == actual and re.fullmatch("[a-f0-9]{64}", origin["vsix_sha256"]))
    ids = {transfer["id"]}
    for key in ("kit", "module", "evidence"):
        item = origin[key]
        require(item == artifact(item["id"], item["sha256"]) and item["id"] not in ids)
        ids.add(item["id"])


def seal(work, actual, kit):
    require(set(kit) == {"context", "vsix_sha256"} and kit["context"] == actual)
    origin = dict(**kit, kit=producer("KIT"), module=producer("MODULE"), evidence=producer("EVIDENCE"))
    files = {"origin.json": encoded(origin).encode()}
    for name in ("workbench.wasm", "NOTICES.txt", "acceptance.json", "wasm-build.json"):
        folder = "verified-module" if name in ("workbench.wasm", "NOTICES.txt") else "evidence"
        files[name] = read(work / folder / name, LIMITS[name])
    receipt = decoded(files["acceptance.json"])
    require(receipt["accepted"] is True and receipt["source_commit"] == actual["source"]
            and receipt["artifact_bindings"]["vsix_sha256"] == kit["vsix_sha256"]
            and receipt["artifact_bindings"]["workbench_wasm_sha256"] == digest(files["workbench.wasm"]))
    data = BytesIO()
    with ZipFile(data, "w", compression=ZIP_STORED) as archive:
        for name, raw in files.items():
            archive.writestr(name, raw)
    raw = data.getvalue()
    with (work / "owned-editor.zip").open("xb") as out:
        out.write(raw)
    return dict(origin=origin, bytes=len(raw), sha256=digest(raw))


def expect(pin, actual, transfer):
    require(set(pin) == {"origin", "bytes", "sha256"} and type(pin["bytes"]) is int
            and 0 < pin["bytes"] <= ARCHIVE_LIMIT and re.fullmatch("[0-9a-f]{64}", pin["sha256"]))
    check_origin(pin["origin"], actual, transfer)


def unpack(raw, pin):
    # The outer Actions envelope is transport. Its only payload is this
    # producer-pinned ZIP. Never open a member before checking the entire ZIP.
    require(len(raw) == pin["bytes"] and digest(raw) == pin["sha256"])
    with ZipFile(BytesIO(raw)) as archive:
        require(len(archive.infolist()) == len(LIMITS) and set(archive.namelist()) == set(LIMITS))
        for item in archive.infolist():
            require(item.orig_filename == item.filename and item.compress_type == ZIP_STORED
                    and item.compress_size == item.file_size and 0 < item.file_size <= LIMITS[item.filename]
                    and not item.flag_bits & 1 and stat.S_IFMT(item.external_attr >> 16) in (0, stat.S_IFREG))
        files = {name: archive.read(name) for name in LIMITS}
    require(files["origin.json"] == encoded(pin["origin"]).encode())
    return files


def build(proof, host, source, raw):
    sha = digest(raw)
    require(raw.startswith(b"\0asm\x01\0\0\0") and type(proof["schema"]) is int and proof["schema"] == 1
            and proof["scope"] == "workbench-wasm-local-rebuild-v1"
            and proof["source_commit"] == source and proof["host"] == host
            and proof["target"] == "wasm32-unknown-unknown"
            and proof["compiler_commit"] == "ded5c06cf21d2b93bffd5d884aa6e96934ee4234"
            and proof["module_bytes"] == len(raw) and proof["module_sha256"] == sha
            and proof["clean_builds"] == [sha, sha] and re.fullmatch("[a-f0-9]{64}", proof["input_sha256"]))
    return sha


def check_receipts(origin, files, linux_proof, linux_module, inventory):
    source = origin["context"]["source"]
    receipt, windows = decoded(files["acceptance.json"]), decoded(files["wasm-build.json"])
    wasm = build(windows, "x86_64-pc-windows-msvc", source, files["workbench.wasm"])
    local = build(linux_proof, "x86_64-unknown-linux-gnu", source, linux_module)
    require(windows["input_sha256"] == linux_proof["input_sha256"]
            and windows["source_files"] == linux_proof["source_files"])
    installed = receipt["artifact_bindings"]
    require(receipt["source_commit"] == receipt["trigger_head"] == source
            and receipt["accepted"] is True and receipt["all_editor_process_trees_closed"] is True
            and receipt["exact_source_and_installed_bytes_verified"] is True
            and installed["files_unchanged"] is True and installed["licenses_and_notices_retained"] is True
            and installed["workbench_wasm_sha256"] == wasm and installed["vsix_sha256"] == origin["vsix_sha256"]
            and installed["source_inventory_sha256"] == inventory)
    return dict(**origin, scope="owned-windows-editor-bytes-under-linux-node", editor_launched=False,
                linux_wasm_sha256=local, windows_wasm_sha256=wasm, input_sha256=windows["input_sha256"],
                source_inventory_sha256=inventory)


def vsix_inventory(folder, origin):
    # Execute only the two checkout tools, never a script from an artifact.
    def loaded(name):
        path = ROOT / name
        require(read(path, MIB) == git("show", "HEAD:" + name))
        return runpy.run_path(str(path))

    builder = loaded("integrations/vscode-rentgen/build.py")
    inputs = loaded("scripts/verification/editor_workbench/inputs.py")
    raw = builder["build_bytes"]()
    require(digest(raw) == origin["vsix_sha256"])
    with ZipFile(BytesIO(raw)) as archive:
        for name in LIBRARIES:
            path = ROOT / "integrations/vscode-rentgen/lib" / name
            require(archive.read("extension/lib/" + name) == read(path, MIB))
    vsix = folder / "source.vsix"
    with vsix.open("xb") as out:
        out.write(raw)
    sha = origin["context"]["source"]
    binding = inputs["bind_checkout"](ROOT, sha, sha, vsix)
    return digest(json.dumps(binding["files"], sort_keys=True).encode())


def verify(temp, pin, transfer):
    incoming = temp / "owned-editor-input"
    require({p.name for p in incoming.iterdir()} == {"owned-editor.zip"})
    files = unpack(read(incoming / "owned-editor.zip", ARCHIVE_LIMIT), pin)
    folder = temp / "owned-editor-wasm"
    folder.mkdir(mode=0o700)
    inventory = vsix_inventory(folder, pin["origin"])
    linux = temp / "owned-wasm"
    binding = check_receipts(pin["origin"], files, decoded(read(linux / "wasm-build.json", 8192)),
                             read(linux / "workbench.wasm", 4 * MIB), inventory)
    require(binding["linux_wasm_sha256"] == os.environ["RENTGEN_REVIEW_WASM_SHA256"])
    with (folder / "workbench.wasm").open("xb") as stream:
        stream.write(files["workbench.wasm"])
    return dict(**binding, transfer=transfer, archive_sha256=pin["sha256"], archive_bytes=pin["bytes"])


def main(mode):
    env, actual = os.environ, context()
    if mode == "kit":
        raw = read(ROOT / "output" / env["COMPANION_DEVELOPMENT_ASSET"], 16 * MIB)
        pin = dict(context=actual, vsix_sha256=digest(raw))
    elif mode == "seal":
        pin = seal(Path(env["EDITOR_WORKDIR"]), actual, decoded(env["OWNED_KIT"]))
    else:
        pin, transfer = decoded(env["OWNED_EDITOR_PIN"]), producer("ARCHIVE")
        expect(pin, actual, transfer)
        if mode == "verify":
            binding = verify(Path(env["RUNNER_TEMP"]), pin, transfer)
            with open(env["GITHUB_OUTPUT"], "a", encoding="utf-8") as output:
                print("binding=" + encoded(binding), file=output)
            return
        require(mode == "expect")
    with open(env["GITHUB_OUTPUT"], "a", encoding="utf-8") as output:
        print("archive_id=" + transfer["id"] if mode == "expect" else "pin=" + encoded(pin), file=output)


if __name__ == "__main__":
    main(sys.argv[1])
