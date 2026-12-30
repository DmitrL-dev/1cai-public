"""Offline controls for the Windows owned-review launcher. CI owns the real Job and window."""
from io import BytesIO
import json
import os
from pathlib import PureWindowsPath
import subprocess
from types import SimpleNamespace
from zipfile import ZipFile

import pytest

from rentgen_core import native_process
from scripts.verification.editor_workbench import owned_desktop as desktop


VERSION = "0.1.21"


def profile(root):
    folder = root / "wasm"
    folder.mkdir()
    (folder / "workbench.wasm").write_bytes(b"module")
    return dict(RENTGEN_OWNED_WINDOWS_PROFILE=str(folder),
                RENTGEN_OWNED_WINDOWS_WASM=desktop.binding.digest(b"module"),
                RENTGEN_OWNED_WINDOWS_PROJECT="22222222-2222-4222-8222-222222222222",
                RENTGEN_OWNED_WINDOWS_PIPE="1" * 64, RENTGEN_OWNED_WINDOWS_REPORT="2" * 64)


def test_install_and_empty_window_have_separate_environments(tmp_path, monkeypatch):
    base = tmp_path / "desktop"
    vsix = tmp_path / "Companion.vsix"
    owned = profile(tmp_path)
    monkeypatch.setenv("SYSTEMROOT", str(tmp_path / "System Root"))
    for key in ("GITHUB_TOKEN", "NODE_OPTIONS", "VSCODE_PORTABLE", "VSCODE_IPC_HOOK_CLI", "ELECTRON_RUN_AS_NODE",
                "RENTGEN_EDITOR_PROFILE", "RENTGEN_OWNED_REVIEW_PROFILE", "RENTGEN_OWNED_WINDOWS_PIPE", "PATH"):
        monkeypatch.setenv(key, "private")
    install, before = desktop._launch(base, vsix, VERSION)
    window, after = desktop._launch(base, vsix, VERSION, owned)
    for args, env in ((install, before), (window, after)):
        assert "private" not in env.values()
        assert args[0] == str(base / "editor/VSCodium.exe")
        assert args[args.index("--user-data-dir") + 1] == str(base / "editor-user")
        assert args[args.index("--extensions-dir") + 1] == str(base / "extensions")
        assert "--disable-workspace-trust" not in args
        assert env["HOME"] == env["USERPROFILE"] == str(base / "user-profile")
        assert env["TEMP"] == env["TMP"] == str(base / "temp")
        assert env["APPDATA"] == str(base / "app-data") and env["LOCALAPPDATA"] == str(base / "local-app-data")
    assert install[1] == str(base / "editor/resources/app/out/cli.js")
    assert install[-2:] == ["--install-extension", str(vsix)]
    assert before["ELECTRON_RUN_AS_NODE"] == "1" and "ELECTRON_RUN_AS_NODE" not in after
    assert not any(key.startswith("RENTGEN_") for key in before)
    assert "--extensionDevelopmentPath=" + str(base / "observer") in window
    assert [arg for arg in window[1:] if not arg.startswith("--")] == [str(base / "editor-user"), str(base / "extensions")]
    assert {key: value for key, value in after.items() if key.startswith("RENTGEN_")} == dict(
        owned, RENTGEN_WINDOW_RESULT=str(base / "observed.json"),
        RENTGEN_WINDOW_EXTENSION=str(base / "extensions" / (desktop.COMPANION + "-" + VERSION)))
    with pytest.raises(RuntimeError, match="OWNED_WINDOW_ENV"):
        desktop._launch(base, vsix, VERSION, dict(owned, NODE_OPTIONS="unexpected"))


def test_only_exact_single_module_profile_and_bound_endpoint(tmp_path):
    env = profile(tmp_path)
    assert desktop._profile(tmp_path, env) == env["RENTGEN_OWNED_WINDOWS_WASM"]
    for patch in (dict(RENTGEN_OWNED_WINDOWS_PROFILE=str(tmp_path)), dict(RENTGEN_OWNED_WINDOWS_WASM="a" * 64),
                  dict(RENTGEN_OWNED_WINDOWS_PROJECT="11111111-1111-4111-8111-111111111111"),
                  dict(RENTGEN_OWNED_WINDOWS_PIPE=r"\\.\pipe\foreign"), dict(RENTGEN_OWNED_WINDOWS_REPORT=""),
                  dict(RENTGEN_EDITOR_PROFILE="external")):
        with pytest.raises(RuntimeError):
            desktop._profile(tmp_path, dict(env, **patch))
    (tmp_path / "wasm/other").write_bytes(b"other")
    with pytest.raises(RuntimeError, match="OWNED_WINDOW_PROFILE"):
        desktop._profile(tmp_path, env)


def test_verify_install_binds_exact_vsix_location_and_executable(tmp_path):
    base = tmp_path / "desktop"
    extension = base / "extensions" / (desktop.COMPANION + "-" + VERSION)
    extension.mkdir(parents=True)
    manifest = dict(name="project-companion", publisher="rentgen", version=VERSION, main="./extension.cjs")
    data = BytesIO()
    with ZipFile(data, "w") as archive:
        archive.writestr("extension/package.json", json.dumps(manifest))
        archive.writestr("extension/extension.cjs", b"original")
        archive.writestr("extension.vsixmanifest", b"metadata")
    raw = data.getvalue()
    vsix = tmp_path / "companion.vsix"
    vsix.write_bytes(raw)
    assert desktop._package(vsix, desktop.binding.digest(raw)) == (raw, VERSION)
    with pytest.raises(RuntimeError, match="OWNED_WINDOW_VSIX"):
        desktop._package(vsix, "0" * 64)
    (extension / "package.json").write_bytes(json.dumps(dict(manifest, __metadata={})).encode())
    (extension / ".vsixmanifest").write_bytes(b"metadata")
    (extension / "extension.cjs").write_bytes(b"original")
    index = extension.parent / "extensions.json"
    location = ("/" if extension.drive else "") + extension.as_posix()
    item = dict(identifier=dict(id=desktop.COMPANION), version=VERSION, relativeLocation=extension.name,
                location=dict(scheme="file", path=location))
    index.write_bytes(json.dumps([item]).encode())
    assert len(desktop._installed(base, raw, VERSION)) == 64
    assert desktop._location(dict(scheme="file", path="/d:/Temp/owned"), PureWindowsPath("D:/Temp/owned"))
    assert not desktop._location(dict(scheme="file", path="/d:/temp/owned"), PureWindowsPath("D:/Temp/owned"))
    for change in ([item, item], [dict(item, relativeLocation="../other")],
                   [dict(item, location=dict(item["location"], authority="host"))]):
        index.write_bytes(json.dumps(change).encode())
        with pytest.raises(RuntimeError, match="OWNED_WINDOW_INDEX"):
            desktop._installed(base, raw, VERSION)
    index.write_bytes(json.dumps([item]).encode())
    (extension / "extension.cjs").write_bytes(b"changed")
    with pytest.raises(RuntimeError, match="Installed extension bytes differ"):
        desktop._installed(base, raw, VERSION)


@pytest.mark.parametrize("mode", ["ok", "callback", "timeout", "expired", "failure"])
def test_pipe_exchange_receives_live_job_with_parent_env_restored(tmp_path, monkeypatch, mode):
    monkeypatch.setenv("GITHUB_TOKEN", "private")
    original = dict(os.environ)
    events = []

    class Process:
        def __init__(self, command, executable, stdout, stderr, *, cwd):
            assert cwd == tmp_path and stdout is stderr and dict(os.environ) == {"ONLY": "child"}
            self.pid, self.handle = 1001, 2
            self.job = SimpleNamespace(handle=3, active=lambda: 1)
            events.append("spawn")

        def __enter__(self):
            return self

        def poll(self):
            return None

        def wait(self, timeout):
            events.append("wait")
            assert 0 < timeout <= 120
            if mode == "timeout":
                raise subprocess.TimeoutExpired("private", timeout)
            return 1 if mode == "failure" else 0

        def __exit__(self, *exc):
            self.handle = self.job.handle = None
            events.append("closed")

    def exchange(child):
        assert dict(os.environ) == original and child.pid == 1001 and child.job.handle == 3 and child.poll() is None
        events.append("exchange")
        if mode == "callback":
            raise RuntimeError("PIPE_FAILURE")
        return "reply"

    monkeypatch.setattr(native_process, "OwnedProcess", Process)
    deadline = desktop.time.monotonic() + (-1 if mode == "expired" else 30)
    args = (tmp_path, (["codium"], {"ONLY": "child"}), exchange, deadline)
    if mode == "ok":
        assert desktop._job(*args) == (dict(exit_code=0, active_before_owned_cleanup=1, cleanup_complete=True), "reply")
    else:
        reason = {"callback": "PIPE_FAILURE", "timeout": "OWNED_WINDOW_PROCESS_TIMEOUT",
                  "expired": "OWNED_WINDOW_START_TIMEOUT", "failure": "OWNED_WINDOW_PROCESS"}
        with pytest.raises(RuntimeError, match="^" + reason[mode] + "$"):
            desktop._job(*args)
    expected = ["spawn"]
    if mode != "expired":
        expected.append("exchange")
    if mode not in ("expired", "callback"):
        expected.append("wait")
    assert events == expected + ["closed"] and dict(os.environ) == original


def test_invalid_failure_report_cannot_expose_input(tmp_path):
    result = tmp_path / "observed.json"
    assert desktop._failure_stage(result) is None
    for value in ({"error": "path or tokens"}, {"error": []}, {"error": "SOURCE", "extra": 0}):
        result.write_bytes(json.dumps(value).encode())
        assert desktop._failure_stage(result) is None
    result.write_bytes(b'{"error":"SOURCE"}')
    assert desktop._failure_stage(result) == "SOURCE"
