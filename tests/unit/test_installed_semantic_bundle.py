"""File and binding guards only. CI exercises the real installed SDK separately."""
import importlib.util
import json
import os
from pathlib import Path
import sys

import pytest


ROOT = Path(__file__).resolve().parents[2]
VERIFIER = ROOT / "scripts/verification/installed_semantic_bundle.py"
EXPORTER = ROOT / "scripts/release/prepare_owned_linux.py"
pytestmark = pytest.mark.skipif(
    sys.platform != "linux" or not (ROOT / ".git").exists(),
    reason="Linux source checkout only",
)


def load(path):
    spec = importlib.util.spec_from_file_location(path.stem, path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


@pytest.fixture
def package(tmp_path, monkeypatch):
    verifier, kit = load(VERIFIER), load(EXPORTER)
    files = {verifier.MODULE: b"opaque test bytes", verifier.NOTICES: b"test notice", "Cargo.lock": b"test lock"}
    monkeypatch.setenv("RENTGEN_SEMANTIC_NOTICES_SHA256", kit.sha(files[verifier.NOTICES]))
    binding = dict(schema=1, release_authority=False, source_commit="1" * 40, installed_inventory="a" * 64)
    bundle = verifier.Bundle(kit, tmp_path.resolve() / "bundle", binding, files["Cargo.lock"])
    digest = bundle.write(files)
    return verifier, bundle, digest, files


def test_private_copy_and_fresh_recovery(package):
    verifier, bundle, digest, files = package
    work = bundle.directory.parent
    with bundle.install(digest, work / "first") as (first, damage):
        original = files[verifier.MODULE]
        assert first.read_bytes() == original and not first.samefile(bundle.directory / verifier.MODULE)
        damage()
        assert sum(x != y for x, y in zip(first.read_bytes(), original, strict=True)) == 1
        assert bundle.read(digest) == files
        with pytest.raises(FileExistsError), bundle.install(digest, work / "first"):
            pytest.fail("An existing directory was reused")
        with bundle.install(digest, work / "second") as (second, _):
            assert not second.samefile(first) and second.read_bytes() == original


@pytest.mark.parametrize("case", ["bytes", "lock", "notices", "extra", "symlink", "hardlink", "manifest", "digest"])
def test_recovery_rereads_all_bytes_before_install(package, case):
    verifier, bundle, digest, files = package
    root = bundle.directory
    outside = root.parent / "outside"
    module = root / verifier.MODULE
    if case in ("symlink", "hardlink"):
        module.rename(outside)
        if case == "symlink":
            module.symlink_to(outside)
        else:
            os.link(outside, module)
    elif case == "digest":
        digest = "0" * 64
    elif case == "extra":
        (root / "unexpected").write_bytes(b"x")
    else:
        path = {"bytes": module, "lock": root / "Cargo.lock", "notices": root / verifier.NOTICES,
                "manifest": root / verifier.MANIFEST}[case]
        raw = path.read_bytes()
        path.write_bytes(raw[:-1] + bytes([raw[-1] ^ 1]))
    with pytest.raises(ValueError), bundle.install(digest, root.parent / "restore"):
        pytest.fail("A changed bundle was installed")
    assert not (root.parent / "restore").exists()
    if outside.exists():
        assert outside.read_bytes() == files[verifier.MODULE]


@pytest.mark.parametrize("changed", ["source_commit", "installed_inventory", "release_authority", "Cargo.lock", "NOTICES.txt"])
def test_even_a_new_manifest_pin_must_match_external_inputs(package, changed):
    verifier, bundle, _, _ = package
    manifest = bundle.directory / verifier.MANIFEST
    value = json.loads(manifest.read_bytes())
    if changed in value["files"]:
        (bundle.directory / changed).write_bytes(b"changed")
        value["files"][changed] = verifier.pin(b"changed")
    else:
        value[changed] = True if changed == "release_authority" else "0" * len(value[changed])
    raw = bundle.kit.json_bytes(value)
    manifest.write_bytes(raw)
    with pytest.raises(ValueError, match="manifest"):
        bundle.read(bundle.kit.sha(raw))
