"""Offline checks for the Windows launcher. Only hosted CI opens VSCodium."""
from io import BytesIO
import json
import os
from pathlib import PureWindowsPath
import subprocess
from types import SimpleNamespace
from zipfile import ZipFile

import pytest

from scripts.verification.editor_workbench import expense_windows as win


PINS = dict(cli_sha256=win.binding.digest(b"cli"), scenario_sha256=win.binding.digest(b"scenario"),
            source_sha256=win.binding.digest(b"\xef\xbb\xbfsource"))
CONTEXT = dict(source="a" * 40, run="13", attempt="2")
NOTICES = "c" * 64


def test_install_and_window_are_isolated(tmp_path, monkeypatch):
    root = tmp_path / "rg-ed-123456abcdef"
    monkeypatch.setenv("SYSTEMROOT", str(tmp_path / "System Root"))
    for name in ("GITHUB_TOKEN", "NODE_OPTIONS", "ELECTRON_RUN_AS_NODE", "RENTGEN_EDITOR_PROFILE",
                 "PATH", "PYTHONPATH", "VSCODE_PORTABLE", "VSCODE_IPC_HOOK_CLI", "APPDATA", "TEMP"):
        monkeypatch.setenv(name, "foreign")
    install, before = win.launch(root)
    window, after = win.launch(root, PINS)
    for args, env in ((install, before), (window, after)):
        assert args[0] == str(root / "editor/VSCodium.exe")
        assert args[args.index("--user-data-dir") + 1] == str(root / "editor-user")
        assert args[args.index("--extensions-dir") + 1] == str(root / "extensions")
        assert "--disable-workspace-trust" not in args
        assert "foreign" not in env.values()
        assert env["USERPROFILE"] == env["HOME"] == str(root / "user-profile")
        assert env["APPDATA"] == str(root / "app-data")
        assert env["LOCALAPPDATA"] == str(root / "local-app-data")
        assert env["TEMP"] == env["TMP"] == str(root / "temp")
    assert install[1] == str(root / "editor/resources/app/out/cli.js")
    assert install[-2:] == ["--install-extension", str(win.PACKAGE)]
    assert before["ELECTRON_RUN_AS_NODE"] == "1" and "ELECTRON_RUN_AS_NODE" not in after
    assert not any(name.startswith("RENTGEN_") for name in before)
    assert "--new-window" in window and "--install-extension" not in window
    assert "--extensionDevelopmentPath=" + str(root / "observer") in window
    assert [arg for arg in window[1:] if not arg.startswith("--")] == [
        str(root / "editor-user"), str(root / "extensions")]
    assert after["RENTGEN_EXPENSE_PROFILE"] == str(root / "profile")
    assert after["RENTGEN_EXPENSE_RUNNER_TEMP"] == str(tmp_path)
    assert after["RENTGEN_EXPENSE_EXTENSION"] == str(root / "extensions/rentgen.expense-debug-0.0.1")
    assert {key: after["RENTGEN_EXPENSE_" + key.upper()] for key in PINS} == PINS


@pytest.mark.parametrize("pins,stage", [(None, "INSTALL_TIMEOUT"), (PINS, "TREE_TIMEOUT")])
def test_deadline_unwinds_the_job_and_restores_environment(tmp_path, monkeypatch, pins, stage):
    monkeypatch.setenv("SYSTEMROOT", str(tmp_path / "Windows"))
    monkeypatch.setenv("GITHUB_TOKEN", "private")
    original = dict(os.environ)
    closed = []

    class HungProcess:
        def __init__(self, command, executable, stdout, stderr, *, cwd):
            assert cwd == tmp_path and executable == str(tmp_path / "editor/VSCodium.exe")
            assert "GITHUB_TOKEN" not in os.environ and stdout is stderr

        def __enter__(self):
            return self

        def wait(self, timeout):
            assert 0 < timeout <= 120
            raise subprocess.TimeoutExpired("private", timeout)

        def __exit__(self, *exc):
            closed.append(True)

    with pytest.raises(win.common.Rejected, match="^" + stage + "$"):
        win.run_owned(tmp_path, HungProcess, pins)
    assert closed == [True] and dict(os.environ) == original


@pytest.mark.parametrize("status,open_job", [(1, False), (0, True)])
def test_no_success_from_abnormal_exit_or_unclosed_job(tmp_path, monkeypatch, status, open_job):
    monkeypatch.setenv("SYSTEMROOT", str(tmp_path / "Windows"))

    class Child:
        def __init__(self, *args, **kwargs):
            self.job = SimpleNamespace(handle=1, active=lambda: 2)
            self.handle = 2

        def __enter__(self):
            return self

        def wait(self, timeout):
            return status

        def __exit__(self, *exc):
            self.handle = None
            if not open_job:
                self.job.handle = None

    with pytest.raises(win.common.Rejected, match="^(WINDOW|TREE)$"):
        win.run_owned(tmp_path, Child, PINS)


@pytest.mark.parametrize("which,change", [
    ("cli", dict(run="14")), ("cli", dict(native_session=0)), ("cli", dict(identical=1)),
    ("cli", dict(notices="e" * 64)), ("cli", dict(debug="not a digest")),
    ("dap", dict(attempt="1")), ("dap", dict(source="b" * 40)), ("dap", dict(platform="linux")),
    ("dap", dict(cli="b" * 64)), ("dap", dict(scenario="c" * 64)), ("dap", dict(module="d" * 64)),
    ("dap", dict(recording="e" * 64)), ("dap", dict(events=24)), ("dap", dict(step=6.0)),
    ("dap", dict(breakpoint_lines=[93])), ("dap", dict(conditional={})),
    ("dap", dict(conditional=dict(lines=[89, 92], event_indexes=[16, 20, 22], refused=4))),
])
def test_bind_cli_and_direct_dap_to_same_run(which, change):
    base = dict(schema=1, **CONTEXT, native_session=False, cli=PINS["cli_sha256"])
    cli = dict(**base, debug="a" * 64, platform="windows-x64", identical=True, notices=NOTICES)
    dap = dict(**base, scope="expense-dap", recording=cli["debug"], platform="win32",
               scenario=PINS["scenario_sha256"], module=PINS["source_sha256"], step=6,
               events=25, breakpoint_lines=[89, 89, 89, 92, 92, 93],
               conditional=dict(lines=[89, 92], event_indexes=[16, 20, 23, 22, 23, 24, 23, 20], refused=4))
    win.verify_provenance(cli, dap, CONTEXT, PINS, NOTICES)
    (cli if which == "cli" else dap).update(change)
    with pytest.raises(win.common.Rejected):
        win.verify_provenance(cli, dap, CONTEXT, PINS, NOTICES)


def test_local_file_uri_of_the_same_windows_drive():
    directory = PureWindowsPath("D:/runner/temp/rentgen.expense-debug-0.0.1")
    location = dict(scheme="file", path="/" + directory.as_posix().lower())
    assert win.location_matches(location, directory)
    for change in (dict(scheme="https"), dict(authority="host"), dict(query="file"), dict(fragment="id"),
                   dict(path=location["path"].replace("/d:", "/e:")), dict(path=location["path"] + "/../other")):
        assert not win.location_matches(location | change, directory)


def installed(tmp_path, platform=win.TARGET, *, pair=None):
    root = tmp_path / "extensions"
    extension = root / win.common.DIRECTORY
    files = {"package.json": b'{"name":"expense-debug"}', "extension.cjs": b"observer-free",
             "bin/rentgen-expense.exe": b"cli", "data/expense.json": b"scenario",
             "inputs.json": json.dumps(dict(schema=3 if pair else 1, platform=platform, **(pair or PINS))).encode()}
    if pair:
        files["bin/rentgen-expense-2.exe"] = b"second"
        files["bin/rentgen-expense-snapshot.exe"] = b"original"
    data = BytesIO()
    with ZipFile(data, "w") as vsix:
        vsix.writestr("extension.vsixmanifest", b"manifest")
        for name, content in files.items():
            vsix.writestr("extension/" + name, content)
            (extension / name).parent.mkdir(exist_ok=True, parents=True)
            (extension / name).write_bytes(content)
    (extension / ".vsixmanifest").write_bytes(b"manifest")
    (extension / "package.json").write_bytes(b'{"name":"expense-debug","__metadata":{}}')
    uri = ("/" if extension.drive else "") + extension.as_posix()
    item = dict(identifier=dict(id=win.common.IDENTITY), version=win.common.VERSION,
                relativeLocation=extension.name, location=dict(scheme="file", path=uri))
    (root / "extensions.json").write_text(json.dumps([item]), encoding="utf-8")
    return root, extension, data.getvalue()


@pytest.mark.parametrize("change", ["binary", "directory", "index", "trailing", "authority", "relative", "stale"])
def test_install_requires_single_matching_extension_and_payload(tmp_path, change):
    root, extension, data = installed(tmp_path)
    assert len(win.verify_install(root, data, PINS)) == 64
    index = root / "extensions.json"
    item, = json.loads(index.read_bytes())
    if change == "binary":
        (extension / "bin/rentgen-expense.exe").write_bytes(b"other")
    elif change == "directory":
        (root / (extension.name + "-win32-x64")).mkdir()
    elif change == "index":
        index.write_text(json.dumps([item, item]), encoding="utf-8")
    elif change == "trailing":
        index.write_bytes(index.read_bytes() + b',"other":{}')
    elif change == "authority":
        item["location"]["authority"] = "network"
        index.write_text(json.dumps([item]), encoding="utf-8")
    elif change == "relative":
        item["relativeLocation"] = "../foreign"
        index.write_text(json.dumps([item]), encoding="utf-8")
    else:
        (root / ".obsolete").write_bytes(b'{"extension":true}')
    with pytest.raises((win.common.Rejected, RuntimeError)):
        win.verify_install(root, data, PINS)


def paired_replay():
    a, b = ("1" * 64, "2" * 64)
    same = PINS["source_sha256"]
    builds = [dict(revision=0, source_sha256="0" * 64, build_inputs_id="7" * 64,
                   executable_sha256=win.binding.digest(b"original")),
              dict(revision=1, source_sha256=same, build_inputs_id=a,
                   other_build_inputs_id=b, executable_sha256=PINS["cli_sha256"]),
              dict(revision=2, source_sha256=same, build_inputs_id=b,
                   other_build_inputs_id=a, executable_sha256=win.binding.digest(b"second"))]
    return dict(scope="replayed-saves-windows-owned-dap", scenario_sha256=PINS["scenario_sha256"], builds=builds)


def test_native_saves_and_original_use_three_pinned_files_in_a_separate_window(tmp_path, monkeypatch):
    pins = win.saved_pins(paired_replay(), "0" * 64, PINS["scenario_sha256"])
    assert pins == dict(PINS, second_cli_sha256=win.binding.digest(b"second"),
                        build_inputs_id="1" * 64, second_build_inputs_id="2" * 64,
                        snapshot_build_inputs_id="7" * 64, snapshot_source_sha256="0" * 64,
                        snapshot_cli_sha256=win.binding.digest(b"original"))
    monkeypatch.setenv("SYSTEMROOT", str(tmp_path / "system"))
    command, env = win.launch(tmp_path, paired=True)
    assert command[-1] == str(tmp_path / "expense-history.vsix")
    assert not any(k.startswith("RENTGEN_EXPENSE_") for k in env)
    command, env = win.launch(tmp_path, pins, paired=True)
    assert "--install-extension" not in command
    assert all(env["RENTGEN_EXPENSE_" + k.upper()] == v for k, v in pins.items())
    root, ext, raw = installed(tmp_path, pair=pins)
    assert len(win.verify_install(root, raw, pins, paired=True)) == 64
    for different in (dict(pins, second_cli_sha256="3" * 64),
                      dict(pins, second_build_inputs_id="3" * 64),
                      dict(pins, second_build_inputs_id=pins["build_inputs_id"]),
                      dict(pins, second_cli_sha256=pins["cli_sha256"]),
                      dict(pins, snapshot_source_sha256=pins["source_sha256"]),
                      dict(pins, snapshot_build_inputs_id=pins["second_build_inputs_id"]),
                      dict(pins, snapshot_cli_sha256=pins["cli_sha256"]),
                      dict(pins, snapshot_cli_sha256="9" * 64),
                      {**pins, "path": "other"}, PINS):
        with pytest.raises(win.common.Rejected):
            win.verify_install(root, raw, different, paired=True)
    with pytest.raises(win.common.Rejected):
        win.verify_install(root, raw, PINS)
    for exe in ("rentgen-expense-2.exe", "rentgen-expense-snapshot.exe"):
        target = ext / "bin" / exe
        original = target.read_bytes()
        target.write_bytes(b"changed")
        with pytest.raises((win.common.Rejected, RuntimeError)):
            win.verify_install(root, raw, pins, paired=True)
        target.write_bytes(original)


@pytest.mark.parametrize("change", ["host", "scenario", "order", "bool", "original", "source", "peer", "base-id", "base-file", "file"])
def test_each_save_needs_its_own_build_and_same_source(change):
    replay = paired_replay()
    original, first, second = replay["builds"]
    if change == "host":
        replay["scope"] = "replayed-saves-linux-owned-dap"
    elif change == "scenario":
        replay["scenario_sha256"] = "f" * 64
    elif change == "order":
        replay["builds"] = [original, second, first]
    elif change == "bool":
        first["revision"] = True
    elif change == "original":
        original["source_sha256"] = first["source_sha256"]
    elif change == "source":
        second["source_sha256"] = "f" * 64
    elif change == "peer":
        second["other_build_inputs_id"] = second["build_inputs_id"]
    elif change == "base-id":
        original["build_inputs_id"] = second["build_inputs_id"]
    elif change == "base-file":
        original["executable_sha256"] = first["executable_sha256"]
    else:
        second["executable_sha256"] = first["executable_sha256"]
    with pytest.raises(win.common.Rejected):
        win.saved_pins(replay, "0" * 64, PINS["scenario_sha256"])


def test_installed_platform_is_bound_even_with_identical_bytes(tmp_path):
    root, _, data = installed(tmp_path, "linux-x64")
    with pytest.raises(win.common.Rejected, match="^PINS$"):
        win.verify_install(root, data, PINS)


def test_observation_cannot_alias_another_file(tmp_path):
    source = tmp_path / "other.json"
    source.write_bytes(b"{}")
    result = tmp_path / "observation.json"
    os.link(source, result)
    with pytest.raises(win.common.Rejected, match="^FILE$"):
        win.read(result, 4096)
