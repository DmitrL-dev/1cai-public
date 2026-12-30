"""Offline admission tests. Only the hosted window run qualifies the real editor."""
from io import BytesIO
import json
import stat
import subprocess
import sys
import tarfile
import urllib.error
import urllib.request
from zipfile import ZipFile

import pytest

from scripts.verification.editor_workbench import linux_install as linux


linux_only = pytest.mark.skipif(sys.platform != "linux", reason="Linux modes and links required")


def test_public_asset_uses_shared_https_policy_without_replacing_the_windows_pin(monkeypatch, tmp_path):
    previous = linux.inputs.PINS["editor"]
    calls = []

    class Reject:
        def open(self, request, timeout):
            calls.append((request.full_url, request.get_header("Authorization"), timeout))
            raise urllib.error.HTTPError(request.full_url, 404, "missing", {}, None)

    def opener(redirect):
        assert isinstance(redirect, urllib.request.HTTPRedirectHandler)
        with pytest.raises(RuntimeError, match="Unapproved runtime redirect"):
            redirect.redirect_request(None, None, 302, "", {}, "http://github.com/example")
        return Reject()

    monkeypatch.setattr(urllib.request, "build_opener", opener)
    with pytest.raises(RuntimeError, match="download failed on attempt 1"):
        linux._download(tmp_path / "editor.tar.gz")
    assert calls == [("https://github.com/VSCodium/vscodium/releases/download/1.135.06055/"
                      "VSCodium-linux-x64-1.135.06055.tar.gz", None, 30)]
    assert linux.inputs.PINS["editor"] is previous and "win32-x64" in previous["url"]
    assert linux.PIN["size_bytes"] == 243185899 and linux.PIN["asset_id"] == 552377075
    assert linux.PIN["sha256"] == "c09d8ac8dd7f52b09ee159ee24b440541dfd8f937a0f6f88cc428c78e48ee1f2"


def archive(root, monkeypatch, members):
    path = root / "editor.tar.gz"
    with tarfile.open(path, "w:gz") as package:
        for name, value in members:
            info = tarfile.TarInfo(name)
            if isinstance(value, bytes):
                info.size = len(value)
                info.mode = 0o6755 if name == "./codium" else 0o644
                package.addfile(info, BytesIO(value))
            else:
                info.type, info.linkname = value
                package.addfile(info)
    monkeypatch.setitem(linux.PIN, "size_bytes", path.stat().st_size)
    monkeypatch.setitem(linux.PIN, "sha256", linux.inputs.digest(path))
    return path


@pytest.mark.parametrize("field", ["size_bytes", "sha256"])
def test_wrong_pin_refused_before_tar_parsing_or_destination_creation(tmp_path, monkeypatch, field):
    path = tmp_path / "editor.tar.gz"
    path.write_bytes(b"invalid tar")
    monkeypatch.setitem(linux.PIN, "size_bytes", path.stat().st_size if field == "sha256" else 1)
    monkeypatch.setitem(linux.PIN, "sha256", linux.inputs.digest(path) if field == "size_bytes" else "0" * 64)
    with pytest.raises(ValueError, match="Archive (size|bytes) differs? from pin"):
        linux._inventory(path, tmp_path / "editor")
    assert not (tmp_path / "editor").exists()


@linux_only
@pytest.mark.parametrize("members", [
    [("../outside", b"bad")], [("/absolute", b"bad")], [("a/../outside", b"bad")],
    [("./file", b"1"), ("file", b"2")], [("a/b", b"1"), ("a", b"2")],
    [("fifo", (tarfile.FIFOTYPE, ""))], [("a", (tarfile.LNKTYPE, "../outside"))],
    [("a", (tarfile.SYMTYPE, "/absolute"))], [("a/b", (tarfile.SYMTYPE, "../../outside"))],
    [("a", (tarfile.SYMTYPE, "missing"))], [("a", (tarfile.SYMTYPE, "a"))],
    [("a", (tarfile.SYMTYPE, "../outside")), ("a/child", b"bad")],
    [("a", (tarfile.SYMTYPE, "b")), ("b", (tarfile.SYMTYPE, "a"))],
    [("a", (tarfile.SYMTYPE, "b")), ("b", b"1"), ("c", (tarfile.SYMTYPE, "a/../b"))],
])
def test_tar_rejects_escapes_shadowing_and_special_files(tmp_path, monkeypatch, members):
    path = archive(tmp_path, monkeypatch, members)
    with pytest.raises(RuntimeError):
        linux._inventory(path, tmp_path / "editor")
    assert not (tmp_path / "outside").exists()


@linux_only
def test_tar_bounds_include_materialized_links_and_refuse_preexisting_paths(tmp_path, monkeypatch):
    path = archive(tmp_path, monkeypatch, [("a", b"12"), ("b", (tarfile.LNKTYPE, "a"))])
    destination = tmp_path / "editor"
    destination.symlink_to(tmp_path, target_is_directory=True)
    with pytest.raises(FileExistsError):
        linux._inventory(path, destination)
    assert not (tmp_path / "a").exists()
    destination.unlink()
    monkeypatch.setattr(linux.archive, "MAX_TOTAL_BYTES", 3)
    with pytest.raises(RuntimeError, match="Expanded editor"):
        linux._inventory(path, destination)


BUILD = "1.135.06055"
PRODUCT_COMMIT = "1a46a584725d5dd330e0bcd7f5510f24990efcf2"


def editor(root, monkeypatch, package=BUILD, product=BUILD, commit=PRODUCT_COMMIT, name="VSCodium"):
    metadata = {"applicationName": "codium", "commit": commit, "version": product}
    path = archive(root, monkeypatch, [
        (".", (tarfile.DIRTYPE, "")), ("./bin/alias", (tarfile.SYMTYPE, "../codium")),
        ("./codium", b"binary"), ("./copy", (tarfile.LNKTYPE, "./codium")),
        ("./resources/app/package.json", json.dumps({"name": name, "version": package}).encode()),
        ("./resources/app/product.json", json.dumps(metadata).encode()),
        ("./resources/app/out/cli.js", b"cli"), ("./resources/app/LICENSE.txt", b"license"),
        ("./resources/app/ThirdPartyNotices.txt", b"notices"),
    ])
    return linux._inventory(path, root / "editor")


@linux_only
@pytest.mark.parametrize("change", [
    dict(package="1.135.0"), dict(product="1.135.0"), dict(product="1.135.0", package="1.135.0"),
    dict(package="1.135.06054", product="1.135.06054"), dict(name="other"),
    dict(commit="c" * 40), dict(commit="main"),
])
def test_wrong_build_or_product_refused_even_with_matching_archive(tmp_path, monkeypatch, change):
    entries = editor(tmp_path, monkeypatch, **change)
    with pytest.raises(RuntimeError, match="Editor identity"):
        linux._editor(tmp_path / "editor", entries)


def companion(root):
    package = dict(name="project-companion", publisher="rentgen", version="1.2.3")
    vsix = root / "source.vsix"
    with ZipFile(vsix, "w") as payload:
        payload.writestr("extension/package.json", json.dumps(package))
        payload.writestr("extension/extension.cjs", b"payload")
        payload.writestr("extension.vsixmanifest", b"manifest")
    path = root / "extensions/rentgen.project-companion-1.2.3"
    path.mkdir(parents=True)
    package["__metadata"] = {"installedTimestamp": 123}
    (path / "package.json").write_text(json.dumps(package, indent=2), "utf-8")
    (path / "extension.cjs").write_bytes(b"payload")
    (path / ".vsixmanifest").write_bytes(b"manifest")
    index = [dict(identifier=dict(id=linux.COMPANION), version="1.2.3", relativeLocation=path.name,
                  location=dict(scheme="file", path=str(path)))]
    (path.parent / "extensions.json").write_text(json.dumps(index), "utf-8")
    return vsix, path


@linux_only
def test_verify_rebinds_archive_cli_and_installed_vsix_with_private_paths(tmp_path, monkeypatch):
    editor(tmp_path, monkeypatch)
    vsix, extension = companion(tmp_path)
    for name in ("home", "tmp", "user-data/User"):
        (tmp_path / name).mkdir(parents=True)
    digest = linux.inputs.digest(vsix)
    result = linux.verify(tmp_path, vsix, digest)
    assert result["binary"] == tmp_path / "editor/codium"
    assert result["user_data"] == tmp_path / "user-data"
    assert result["extensions"] == extension.parent and result["extension_path"] == extension
    assert stat.S_IMODE(result["binary"].stat().st_mode) == 0o700
    assert not (tmp_path / "editor/copy").samefile(result["binary"])
    assert (tmp_path / "editor/bin/alias").samefile(result["binary"])
    public = result["install"]
    assert public["companion_id"] == linux.COMPANION and public["companion_version"] == "1.2.3"
    assert public["version"] == BUILD and public["api_version"] == "1.135.0"
    assert public["commit"] == PRODUCT_COMMIT and public["vsix_sha256"] == digest
    assert str(tmp_path) not in json.dumps(public)
    with pytest.raises(RuntimeError, match="VSIX differs"):
        linux.verify(tmp_path, vsix, "0" * 64)
    for path in (result["binary"], tmp_path / "editor/resources/app/out/cli.js",
                 extension / "extension.cjs", extension / ".vsixmanifest", extension / "package.json"):
        saved = path.read_bytes()
        path.write_bytes(b"changed")
        with pytest.raises(RuntimeError):
            linux.verify(tmp_path, vsix, digest)
        path.write_bytes(saved)
    assert linux.verify(tmp_path, vsix, digest) == result
    (extension.parent / "other").mkdir()
    with pytest.raises(RuntimeError, match="Unexpected installed extension"):
        linux.verify(tmp_path, vsix, digest)


@linux_only
def test_prepare_refuses_another_attempt_wrong_vsix_or_used_root_before_download(monkeypatch, tmp_path):
    public = dict(scope="owned-windows-editor-bytes-under-linux-node", editor_launched=False,
                  context={"run": "42/1"}, vsix_sha256="0" * 64)
    monkeypatch.setenv("RUNNER_TEMP", str(tmp_path))
    monkeypatch.setenv("GITHUB_ACTIONS", "true")
    monkeypatch.setattr(linux.binding, "context", lambda: {"run": "42/2"})
    monkeypatch.setattr(linux, "_download", lambda path: pytest.fail("unexpected download"))
    monkeypatch.setenv("RENTGEN_EDITOR_BINDING", json.dumps(public))
    with pytest.raises(RuntimeError, match="Wrong editor handoff"):
        linux.prepare()
    (tmp_path / "owned-editor-wasm").mkdir()
    vsix, _ = companion(tmp_path / "owned-editor-wasm")
    public["context"] = {"run": "42/2"}
    monkeypatch.setenv("RENTGEN_EDITOR_BINDING", json.dumps(public))
    with pytest.raises(RuntimeError, match="VSIX differs"):
        linux.prepare()
    assert not (tmp_path / "owned-codium").exists()
    public["vsix_sha256"] = linux.inputs.digest(vsix)
    monkeypatch.setenv("RENTGEN_EDITOR_BINDING", json.dumps(public))
    (tmp_path / "owned-codium").mkdir()
    with pytest.raises(FileExistsError):
        linux.prepare()


def test_cli_only_uses_empty_private_extensions_and_an_explicit_environment(monkeypatch, tmp_path):
    vsix = tmp_path / "source.vsix"
    calls = []
    for key in ("GITHUB_TOKEN", "VSCODE_IPC_HOOK_CLI", "HOME", "NODE_OPTIONS", "DISPLAY", "XDG_CONFIG_HOME"):
        monkeypatch.setenv(key, "must-not-leak")

    def inspect(command, **kwargs):
        calls.append(command)
        assert kwargs["cwd"] == tmp_path and kwargs["check"] is True and 0 < kwargs["timeout"] <= 120
        assert kwargs["env"] == dict(PATH="/usr/bin:/bin", LANG="C.UTF-8", HOME=str(tmp_path / "home"),
                                    TMPDIR=str(tmp_path / "tmp"), ELECTRON_RUN_AS_NODE="1")
        assert all(kwargs[key] == subprocess.DEVNULL for key in ("stdin", "stdout", "stderr"))
        assert list((tmp_path / "extensions").iterdir()) == []

    monkeypatch.setattr(subprocess, "run", inspect)
    linux._install(tmp_path, vsix)
    assert calls == [["/usr/bin/python3", "-I", "-B", linux.HERE / "linux_tree.py", "100",
                      tmp_path / "editor/codium", tmp_path / "editor/resources/app/out/cli.js",
                      "--user-data-dir", tmp_path / "user-data", "--extensions-dir", tmp_path / "extensions",
                      "--install-extension", vsix]]
    with pytest.raises(FileExistsError):
        linux._install(tmp_path, vsix)
    assert len(calls) == 1
