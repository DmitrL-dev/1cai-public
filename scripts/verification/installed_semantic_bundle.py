"""Bind a development-only Linux module to an already verified offline kit.

Run in the original CI job. Only the packing step uses the build products and
offline Cargo metadata. Installation and recovery re-open the four-file bundle
under a separately supplied manifest digest. No candidate files are modified.
"""
from contextlib import contextmanager
from hashlib import sha256
import json
import os
from pathlib import Path
import platform
import re
import stat
import subprocess
import sys
import tomllib
from types import ModuleType


ROOT = Path(__file__).absolute().parents[2]
EXPORTER = "scripts/release/prepare_owned_linux.py"
SCENARIO = "scripts/verification/installed_source_queries.py"
VERIFIER = "scripts/verification/installed_semantic_bundle.py"
PROBE = "scripts/verification/owned_linux_sdk_probe.py"
LOCK = "rust/semantic-core/Cargo.lock"
TARGET = "x86_64-unknown-linux-gnu"
MODULE = "_rentgen_semantic.so"
NOTICES = "NOTICES.txt"
MANIFEST = "manifest.json"
LIMITS = {MODULE: 32 * 1024**2, NOTICES: 4 * 1024**2, "Cargo.lock": 1024**2}


def require(ok, message):
    if not ok:
        raise ValueError(message)


def pin(raw):
    return dict(sha256=sha256(raw).hexdigest(), size_bytes=len(raw))


def git(*args):
    return subprocess.check_output(["git", "--no-replace-objects", *args], cwd=ROOT, timeout=30)


def source_bytes(source, name):
    raw = git("show", source + ":" + name)
    path = ROOT / name
    require(path.resolve(strict=True) == path and path.is_file() and path.stat().st_size == len(raw)
            and path.read_bytes() == raw,
            "Development verification source differs from the selected commit")
    return raw


def load_code(name, path, raw):
    # Execute the selected bytes directly. A stale adjacent .pyc is not an input.
    module = ModuleType(name)
    module.__file__ = str(path)
    exec(compile(raw, str(path), "exec"), module.__dict__)
    return module


def read_digest(directory, name, digest, limit):
    size = os.stat(name, dir_fd=directory.fd, follow_symlinks=False).st_size
    return directory.read(name, dict(sha256=digest, size_bytes=size), limit=limit)


def local_input(kit, path, limit):
    """Stage a bounded local input for comparison with its independent evidence."""
    with kit.OwnedDirectory(path.parent) as directory:
        fd = os.open(path.name, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK, dir_fd=directory.fd)
        with os.fdopen(fd, "rb") as stream:
            info = os.fstat(fd)
            require(stat.S_ISREG(info.st_mode) and info.st_nlink == 1 and 0 < info.st_size <= limit,
                    "Expected a bounded, single-link verification input")
            raw = stream.read(limit + 1)
        return directory.read(path.name, pin(raw), limit=limit)


def candidate(kit, output, source, tree, exporter_sha):
    """Recheck independently pinned public inputs and the installed receipts."""
    archive_sha = os.environ["OWNED_LINUX_ARCHIVE_SHA256"]
    manifest_sha = os.environ["OWNED_LINUX_MANIFEST_SHA256"]
    receipt_sha = os.environ["OWNED_LINUX_ACCEPTANCE_SHA256"]
    with kit.OwnedDirectory(output / "owned-linux-public") as directory:
        receipt = read_digest(directory, "owned-linux-acceptance.json", receipt_sha, kit.MAX_JSON)
        approval = kit.parse_json(receipt)
        require(approval["schema"] == 1 and approval["profile"] == kit.PROFILE
                and approval["source_commit"] == source and approval["source_tree"] == tree
                and approval["candidate"] is True and approval["release_authority"] is False
                and approval["runtime"]["python"] == "3.11.15" and approval["runtime"]["architecture"] == "x86_64"
                and approval["runtime"]["implementation"] == "cpython" and approval["sdk"]["accepted"] is True
                and approval["sdk"]["imports"]["mcp_version"] == "1.30.0"
                and approval["qualification_tooling_sha256"][EXPORTER] == exporter_sha
                and approval["archive"]["sha256"] == archive_sha and approval["manifest"]["sha256"] == manifest_sha,
                "Owned Linux candidate acceptance differs")
        asset = kit.asset_name(approval["version"]) + ".tar.gz"
        require(set(os.listdir(directory.fd)) == {asset, kit.MANIFEST, kit.CHECKSUMS, "owned-linux-acceptance.json"},
                "Unexpected candidate inventory")
        sums = (archive_sha + "  " + asset + "\n" + manifest_sha + "  " + kit.MANIFEST + "\n").encode()
        directory.read(kit.CHECKSUMS, pin(sums), limit=1024)
        manifest = kit.parse_json(directory.read(kit.MANIFEST, approval["manifest"], limit=kit.MAX_JSON))
        payload = kit.verified_payload(directory.read(asset, approval["archive"]), manifest)
    inputs = manifest["inputs"]
    installed = output / "installed-owned-linux"
    kit.read_pinned(installed / "acceptance.json", pin(receipt), limit=kit.MAX_JSON)
    wheel = inputs["wheel"]
    wheel_pin = pin(payload["wheelhouse/" + wheel["asset"]])
    scanner_pin = pin(payload["bin/bsl-scan-owned-linux"])
    kit.read_pinned(installed / "kit/bin/bsl-scan-owned-linux", scanner_pin)
    kit.read_pinned(installed / "kit/wheelhouse" / wheel["asset"], wheel_pin)
    cli_raw = local_input(kit, installed / "cli/acceptance.json", kit.MAX_JSON)
    cli = kit.parse_json(cli_raw)
    canonical = json.dumps(cli, sort_keys=True, separators=(",", ":"), ensure_ascii=False, allow_nan=False).encode()
    require(cli_raw == canonical + b"\n" and kit.sha(canonical) == approval["cli_receipt_sha256"]
            and inputs["source_commit"] == cli["source_commit"] == source
            and inputs["source_tree"] == cli["source_tree"] == tree
            and inputs["version"] == cli["version"] == approval["version"]
            and wheel_pin == {k: wheel[k] for k in wheel_pin} == {k: cli["wheel"][k] for k in wheel_pin}
            and scanner_pin == approval["scanner"], "Installed candidate source or CLI differs")
    return approval, wheel


def bind(output, source, tree):
    require(sys.flags.isolated and sys.dont_write_bytecode and __debug__
            and sys.platform == "linux" and platform.machine() == "x86_64"
            and sys.implementation.name == "cpython" and sys.version_info[:3] == (3, 11, 15)
            and output == ROOT / "output" and output.resolve(strict=True) == output
            and source == os.environ["GITHUB_SHA"] == git("rev-parse", "HEAD").decode().strip()
            and tree == git("rev-parse", "HEAD^{tree}").decode().strip(),
            "Expected the isolated Linux development job and exact checkout")
    exporter = source_bytes(source, EXPORTER)
    kit = load_code("owned_kit", ROOT / EXPORTER, exporter)
    approval, wheel = candidate(kit, output, source, tree, kit.sha(exporter))
    inventory = approval["sdk"]["inventory"]["verified_inventory_sha256"]
    kit.digest(inventory)
    probe = source_bytes(source, PROBE)
    require(kit.sha(probe) == approval["source_probe_sha256"] == approval["qualification_tooling_sha256"][PROBE],
            "Installed SDK probe differs from selected source")
    kit.read_pinned(output / "installed-owned-linux/sdk-work/probe.py", pin(probe), limit=kit.MAX_JSON)
    config = local_input(kit, output / "installed-owned-linux/sdk-work/probe-inputs.json", 8 * 1024**2)
    cargo = tomllib.loads(source_bytes(source, "rust/semantic-core/Cargo.toml").decode())
    require(cargo["dependencies"]["pyo3"] == {"version": "=0.29.0", "features": ["abi3-py311"]},
            "Unconfirmed semantic module ABI")
    binding = dict(schema=1, kind="rentgen-semantic-development-linux-v1", development_only=True,
                   release_authority=False, profile=kit.PROFILE, source_commit=source, source_tree=tree,
                   target=TARGET, python="3.11.15", python_abi="abi3-py311", abi=1, pyo3="0.29.0", mcp="1.30.0",
                   archive_sha256=approval["archive"]["sha256"], manifest_sha256=approval["manifest"]["sha256"],
                   acceptance_sha256=os.environ["OWNED_LINUX_ACCEPTANCE_SHA256"], wheel_sha256=wheel["sha256"],
                   installed_inventory=inventory, scenario_sha256=kit.sha(source_bytes(source, SCENARIO)),
                   verifier_sha256=kit.sha(source_bytes(source, VERIFIER)), source_probe_sha256=kit.sha(probe),
                   probe_inputs_sha256=kit.sha(config))
    return Bundle(kit, output / "semantic-development", binding, source_bytes(source, LOCK)), approval, wheel, probe


def check_notices(lock, notices, license_text):
    """Check the binder's sections against this target, not Windows-only lock entries."""
    metadata = json.loads(subprocess.check_output([
        "cargo", "+1.92.0", "metadata", "--locked", "--offline", "--format-version=1",
        "--filter-platform", TARGET, "--manifest-path", "rust/semantic-core/Cargo.toml",
    ], cwd=ROOT, timeout=60))
    locked = {(p["name"], p["version"]): p for p in tomllib.loads(lock.decode())["package"] if "source" in p}
    packages = {(p["name"], p["version"]): p["source"] for p in metadata["packages"] if p["source"] is not None}
    for name, source in packages.items():
        require(source == locked[name]["source"] == "registry+https://github.com/rust-lang/crates.io-index"
                and re.fullmatch("[0-9a-f]{64}", locked[name]["checksum"]), "Unexpected Cargo source")
    text = notices.decode()
    headers = list(re.finditer(r"^--- ([A-Za-z0-9_-]+) (\S+) ---\n", text, re.MULTILINE))
    require(notices.startswith(license_text) and ("pyo3", "0.29.0") in packages
            and len(headers) == len(packages) and {m.groups() for m in headers} == set(packages),
            "Linux notice inventory differs from the locked dependencies")
    for index, header in enumerate(headers):
        end = headers[index + 1].start() if index + 1 < len(headers) else len(text)
        require(text[header.end():end].strip(), "Empty dependency notice")


class Bundle:
    def __init__(self, kit, directory, binding, lock):
        self.kit, self.directory, self.binding, self.lock = kit, directory, binding, lock

    def write(self, files):
        require(set(files) == set(LIMITS), "Unexpected development files")
        records = {name: pin(data) for name, data in files.items()}
        raw = self.kit.json_bytes(dict(self.binding, files=records))
        with self.kit.OwnedDirectory(self.directory, create=True) as target:
            for name, data in files.items():
                target.write(name, data)
            target.write(MANIFEST, raw)
        digest = self.kit.sha(raw)
        self.read(digest)
        return digest

    def read(self, digest):
        with self.kit.OwnedDirectory(self.directory) as directory:
            require(set(os.listdir(directory.fd)) == {*LIMITS, MANIFEST}, "Unexpected development inventory")
            raw = read_digest(directory, MANIFEST, digest, 65536)
            records = self.kit.parse_json(raw)["files"]
            require(set(records) == set(LIMITS) and raw == self.kit.json_bytes(dict(self.binding, files=records))
                    and records["Cargo.lock"] == pin(self.lock)
                    and records[NOTICES]["sha256"] == os.environ["RENTGEN_SEMANTIC_NOTICES_SHA256"],
                    "Development manifest does not match the selected kit and source")
            files = {name: directory.read(name, records[name], limit=limit) for name, limit in LIMITS.items()}
        return files

    @contextmanager
    def install(self, digest, dest):
        """Retain the original private descriptor even across the child processes."""
        raw = self.read(digest)[MODULE]
        with self.kit.OwnedDirectory(dest, create=True) as directory:
            fd = os.open(MODULE, os.O_RDWR | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o600, dir_fd=directory.fd)
            with os.fdopen(fd, "r+b") as stream:
                def verify(data):
                    stream.flush()
                    os.fsync(fd)
                    info = os.fstat(fd)
                    require(stat.S_IMODE(info.st_mode) == 0o600 and info.st_nlink == 1
                            and self.kit._stamp(info) == self.kit._stamp(
                                os.stat(MODULE, dir_fd=directory.fd, follow_symlinks=False)),
                            "Private module identity changed")
                    directory.read(MODULE, pin(data), limit=LIMITS[MODULE])

                def damage():
                    nonlocal raw
                    verify(raw)
                    raw = raw[:-1] + bytes([raw[-1] ^ 1])
                    stream.seek(-1, os.SEEK_END)
                    stream.write(raw[-1:])
                    verify(raw)

                stream.write(raw)
                verify(raw)
                yield dest / MODULE, damage
                verify(raw)


def main():
    output, source, tree = sys.argv[1:]
    bundle, _, wheel, _ = bind(Path(output), source, tree)
    kit = bundle.kit
    kit.read_pinned(ROOT / "dist" / wheel["asset"], {k: wheel[k] for k in ("sha256", "size_bytes")})
    semantic = kit.parse_json(local_input(kit, ROOT / "output/installed-linux-capture/semantic.json", kit.MAX_JSON))
    require(semantic["schema"] == 1 and semantic["source_commit"] == source
            and semantic["wheel_sha256"] == wheel["sha256"] and semantic["refused_wrong_pin"] is True,
            "Measured module and candidate differ")
    with kit.OwnedDirectory(ROOT / "output/verified-linux-semantic") as directory:
        module = read_digest(directory, MODULE, semantic["module_sha256"], LIMITS[MODULE])
        notices = read_digest(directory, NOTICES, os.environ["RENTGEN_SEMANTIC_NOTICES_SHA256"], LIMITS[NOTICES])
    kit.read_pinned(Path(os.environ["RENTGEN_SEMANTIC_MODULE"]), pin(module), limit=LIMITS[MODULE])
    kit.validate_elf(module, static=False)
    require(module[16:18] == b"\x03\x00", "Expected an ELF shared object")
    check_notices(bundle.lock, notices, source_bytes(source, "LICENSE"))
    print(bundle.write({MODULE: module, NOTICES: notices, "Cargo.lock": bundle.lock}))


if __name__ == "__main__":
    main()
