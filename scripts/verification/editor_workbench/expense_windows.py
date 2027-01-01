"""CI only. Exercise the installed Windows expense VSIX in a blank VSCodium window."""
from io import BytesIO
import os
from pathlib import Path
from tempfile import TemporaryDirectory
import re
import secrets
import shutil
import subprocess
import sys
import traceback

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
TARGET = "win32-x64"
OUTPUT = ROOT / "output"
PACKAGE = OUTPUT / "expense-debug-win32-x64.vsix"
CLI = ROOT / "rust/posting-core/target/release/rentgen-expense.exe"

sys.path.insert(0, str(HERE))
try:
    import archive
    import expense_window as common
    import inputs
    import supervisor
    workbench = inputs.load(HERE / "run.py", "expense_windows_workbench")
finally:
    sys.path.pop(0)
binding = inputs.load(HERE.parent / "owned_editor_binding.py", "expense_windows_binding")
PIN = inputs.PINS["editor"]
require = common.require


def read(path, limit):
    for directory in path.parents:
        archive._plain_directory(directory)
    require(path.lstat().st_nlink == 1, "FILE")
    return binding.read(path, limit)


def receipt(entries):
    return binding.digest(binding.encoded(entries).encode())


def verify_provenance(cli, dap, context, pins, notices):
    # Match typed values, including the CLI recording independently replayed by
    # the direct DAP check. Never copy arbitrary prior receipt fields to output.
    expected = dict(schema=1, **context, native_session=False, cli=pins["cli_sha256"])
    recording = cli.get("debug")
    require(isinstance(recording, str) and re.fullmatch("[0-9a-f]{64}", recording), "RECORDING")
    for actual, wanted in (
        (cli, dict(**expected, platform="windows-x64", identical=True, notices=notices)),
        (dap, dict(**expected, platform="win32", scope="expense-dap", recording=recording,
                   scenario=pins["scenario_sha256"], module=pins["source_sha256"],
                   step=6, events=25, breakpoint_lines=[89, 89, 89, 92, 92, 93],
                   conditional=dict(lines=[89, 92], event_indexes=[16, 20, 23, 22, 23, 24, 23, 20], refused=4))),
    ):
        require(binding.encoded({key: actual.get(key) for key in wanted}) == binding.encoded(wanted),
                "PROVENANCE")


def location_matches(location, extension):
    path = extension.as_posix()
    if extension.drive:
        path = "/" + path
    return (type(location) is dict and location.get("scheme") == "file" and
            not any(location.get(key) for key in ("authority", "query", "fragment")) and
            isinstance(location.get("path"), str) and location["path"].casefold() == path.casefold())


def verify_install(extensions, raw, pins, *, paired=False):
    archive._plain_directory(extensions)
    extension = extensions / common.DIRECTORY
    archive._plain_directory(extension)
    for entry in extensions.iterdir():
        if entry.name == common.DIRECTORY:
            continue
        require(entry.name in {"extensions.json", ".obsolete"}, "EXTENSIONS")
        data = read(entry, binding.MIB)
        if entry.name == ".obsolete":
            require(binding.decoded(data) == {}, "OBSOLETE")
            continue
        # The index is an array. Use the same duplicate-key rejection as the
        # other JSON inputs, including nested identifier and location objects.
        wrapped = binding.decoded(b'{"extensions":' + data + b'}')
        items = wrapped["extensions"]
        require(set(wrapped) == {"extensions"} and type(items) is list and len(items) == 1, "INDEX")
        item = items[0]
        require(item["identifier"]["id"] == common.IDENTITY and item["version"] == common.VERSION
                and item.get("relativeLocation", extension.name) == extension.name
                and ("location" not in item or location_matches(item["location"], extension)), "INDEX")
    files = workbench.companion_files(extension, BytesIO(raw))
    expected = {"cli_sha256", "source_sha256", "scenario_sha256"}
    if paired:
        expected.update(("build_inputs_id", "second_cli_sha256", "second_build_inputs_id"))
        expected.update(common.SNAPSHOT_PINS)
    require(set(pins) == expected and all(isinstance(v, str) and re.fullmatch("[a-f0-9]{64}", v)
                                          for v in pins.values()), "PINS")
    require(files["bin/rentgen-expense.exe"]["sha256"] == pins["cli_sha256"] and
            files["data/expense.json"]["sha256"] == pins["scenario_sha256"], "PAYLOAD")
    second = "bin/rentgen-expense-2.exe"
    snapshot = "bin/rentgen-expense-snapshot.exe"
    if paired:
        require(pins["second_cli_sha256"] != pins["cli_sha256"]
                and pins["second_build_inputs_id"] != pins["build_inputs_id"]
                and files.get(second, {}).get("sha256") == pins["second_cli_sha256"], "PAIR")
        require(pins["snapshot_source_sha256"] != pins["source_sha256"] and
                all(pins["snapshot_" + key] not in (pins[key], pins["second_" + key])
                    for key in ("cli_sha256", "build_inputs_id")) and
                files.get(snapshot, {}).get("sha256") == pins["snapshot_cli_sha256"], "SNAPSHOT")
    else:
        require(second not in files and snapshot not in files, "PAIR")
    installed = binding.decoded(read(extension / "inputs.json", 4096))
    wanted = dict(schema=3 if paired else 1, platform=TARGET, **pins)
    require(binding.encoded(installed) == binding.encoded(wanted), "PINS")
    return receipt(files)


def package_path(root, paired):
    return root / "expense-history.vsix" if paired else PACKAGE


def launch(root, pins=None, *, paired=False):
    system = Path(os.environ["SYSTEMROOT"])
    env = {key.upper(): value for key, value in os.environ.items() if key.upper() in {
        "SYSTEMROOT", "WINDIR", "SYSTEMDRIVE", "COMSPEC", "PATHEXT", "NUMBER_OF_PROCESSORS",
        "PROCESSOR_ARCHITECTURE", "SESSIONNAME",
    }}
    env.update(PATH=os.pathsep.join((str(system / "System32"), str(system))),
               TEMP=str(root / "temp"), TMP=str(root / "temp"), HOME=str(root / "user-profile"),
               USERPROFILE=str(root / "user-profile"), APPDATA=str(root / "app-data"),
               LOCALAPPDATA=str(root / "local-app-data"))
    editor = str(root / "editor/VSCodium.exe")
    if pins is None:
        env["ELECTRON_RUN_AS_NODE"] = "1"
        return supervisor.editor_command(dict(editor=editor, vsix=str(package_path(root, paired))), root, "install"), env
    env.update(RENTGEN_EXPENSE_PROFILE=str(root / "profile"),
               RENTGEN_EXPENSE_RUNNER_TEMP=str(root.parent),
               RENTGEN_EXPENSE_EXTENSION=str(root / "extensions" / common.DIRECTORY))
    env.update({"RENTGEN_EXPENSE_" + key.upper(): value for key, value in pins.items()})
    return [editor, "--user-data-dir", str(root / "editor-user"),
            "--extensions-dir", str(root / "extensions"),
            "--extensionDevelopmentPath=" + str(root / "observer"),
            "--new-window", "--skip-welcome", "--skip-release-notes", "--disable-gpu",
            "--disable-updates", "--disable-telemetry"], env


def run_owned(root, owned_process, pins=None, *, paired=False):
    command, env = launch(root, pins, paired=paired)
    # OwnedProcess attaches the child to a kill-on-close Job Object at creation.
    # Its CreateProcessW inherits this single-threaded launcher's environment.
    original = dict(os.environ)
    try:
        os.environ.clear()
        os.environ.update(env)
        with open(os.devnull, "wb") as sink:
            with owned_process(subprocess.list2cmdline(command), command[0], sink, sink, cwd=root) as child:
                status = child.wait(timeout=120)
                active = child.job.active()
        require(child.handle is None and child.job.handle is None, "TREE")
    except subprocess.TimeoutExpired:
        raise common.Rejected("INSTALL_TIMEOUT" if pins is None else "TREE_TIMEOUT") from None
    finally:
        os.environ.clear()
        os.environ.update(original)
    require(status == 0, "INSTALL" if pins is None else "WINDOW")
    return dict(exit_code=status, active_before_owned_cleanup=active, cleanup_complete=True)


def exercise(root, raw, observer, pins, *, paired=False):
    # Only the CI controller needs the Windows process owner. Nothing from
    # the Python checkout or the runner environment goes into the editor.
    sys.path.insert(0, str(ROOT))
    try:
        from rentgen_core.native_process import OwnedProcess
    finally:
        sys.path.pop(0)
    for name in ("temp", "user-profile", "app-data", "local-app-data", "profile", "observer", "extensions"):
        (root / name).mkdir(mode=0o700)
    settings = root / "editor-user/User"
    settings.mkdir(parents=True)
    inputs.save(settings / "settings.json", {
        "update.mode": "none", "extensions.autoCheckUpdates": False, "extensions.autoUpdate": False,
        "extensions.ignoreRecommendations": True, "telemetry.telemetryLevel": "off",
        "files.autoSave": "off", "window.restoreWindows": "none", "workbench.startupEditor": "none",
        "debug.openDebug": "openOnDebugBreak", "debug.focusEditorOnBreak": True,
        "debug.confirmOnExit": "never",
    })
    inputs.save(root / "observer/package.json", common.manifest())
    with (root / "observer/expense-window.cjs").open("xb") as out:
        out.write(observer)
    bundle = workbench.tree(root / "observer")
    inputs.download("editor", root / "editor.zip")
    editor = root / "editor"
    entries = archive.extract_verified(root / "editor.zip", editor, sha256=PIN["sha256"],
                                       size_bytes=PIN["size_bytes"])
    require({"VSCodium.exe", "resources/app/out/cli.js", "resources/app/product.json"} <= entries.keys()
            and all(any(label in name.casefold() for name in entries)
                    for label in ("license", "thirdpartynotices")), "EDITOR")
    commit = binding.decoded(read(editor / "resources/app/product.json", 4 * binding.MIB))["commit"]
    require(re.fullmatch("[0-9a-f]{40}", commit), "EDITOR_COMMIT")
    package = package_path(root, paired)
    if paired:
        with package.open("xb") as out:
            out.write(raw)
    require(read(package, len(raw)) == raw, "PACKAGE")
    install_job = run_owned(root, OwnedProcess, paired=paired)
    installed = verify_install(root / "extensions", raw, pins, paired=paired)
    require(workbench.tree(editor) == entries and workbench.tree(root / "observer") == bundle, "INSTALL")
    profile = root / "profile"
    archive._plain_directory(profile)
    require(not any(profile.iterdir()), "PROFILE")
    window_job = run_owned(root, OwnedProcess, pins, paired=paired)
    archive._plain_directory(profile)
    require([entry.name for entry in profile.iterdir()] == ["observation.json"], "NO_OBSERVATION")
    observation = common.verify_closed_window(binding.decoded(read(profile / "observation.json", 8192 if paired else 4096)),
                                               PIN["api_version"], pins, root / "editor-user", paired=paired)
    require(workbench.tree(editor) == entries and workbench.tree(root / "observer") == bundle, "EDITOR")
    require(verify_install(root / "extensions", raw, pins, paired=paired) == installed
            and read(package, len(raw)) == raw, "INSTALLED")
    install = dict(version=PIN["version"], api_version=PIN["api_version"], commit=commit,
                   archive_sha256=PIN["sha256"], editor_exe_sha256=entries["VSCodium.exe"]["sha256"],
                   editor_tree_sha256=receipt(entries), extension_id=common.IDENTITY,
                   extension_version=common.VERSION, extension_tree_sha256=installed,
                   vsix_sha256=binding.digest(raw))
    return dict(install=install, observation=observation, jobs=dict(install=install_job, window=window_job),
                process_tree_closed=True, installed_bytes_rechecked=True)


def installed_window(temp, raw, observer, pins, *, paired=False):
    root = temp / ("rg-ed-" + secrets.token_hex(6))
    archive._new_destination(root)
    root.mkdir(mode=0o700)
    owned = root.lstat()
    try:
        return exercise(root, raw, observer, pins, paired=paired)
    finally:
        archive._plain_directory(root)
        require(os.path.samestat(owned, root.lstat()), "TEMP_CHANGED")
        shutil.rmtree(root)


def saved_pins(replay, original, scenario):
    require(replay["scope"] == "replayed-saves-windows-owned-dap"
            and replay["scenario_sha256"] == scenario, "SAVED_REPLAY")
    baseline, first, second = replay["builds"]
    require(all(type(row["revision"]) is int and row["revision"] == i
                for i, row in enumerate((baseline, first, second))), "SAVED_ORDER")
    require(baseline["source_sha256"] == original != first["source_sha256"] == second["source_sha256"],
            "SAVED_SOURCE")
    require(first["build_inputs_id"] == second["other_build_inputs_id"]
            != second["build_inputs_id"] == first["other_build_inputs_id"]
            and first["executable_sha256"] != second["executable_sha256"], "SAVED_PAIR")
    require(all(baseline[k] not in (first[k], second[k])
                for k in ("build_inputs_id", "executable_sha256")), "SAVED_SNAPSHOT")
    return dict(cli_sha256=first["executable_sha256"], second_cli_sha256=second["executable_sha256"],
                build_inputs_id=first["build_inputs_id"], second_build_inputs_id=second["build_inputs_id"],
                snapshot_build_inputs_id=baseline["build_inputs_id"], snapshot_source_sha256=original,
                snapshot_cli_sha256=baseline["executable_sha256"],
                scenario_sha256=scenario, source_sha256=first["source_sha256"])


def saved_window(temp, context, tree, checkout, observer, support, builder, destination):
    require(__debug__ and sys.version_info[:3] == (3, 12, 10) and Path.cwd() == ROOT
            and os.environ["GITHUB_REF"] == "refs/heads/main" and os.environ["GITHUB_EVENT_NAME"] == "push",
            "SAVED_HOST")
    script = "scripts/verification/expense_saved_build.py"
    support[script] = binding.digest(checkout(script))
    driver = inputs.load(ROOT / script, "expense_saved_windows")
    original, scenario = (binding.digest(checkout(p)) for p in (common.MODULE, common.SCENARIO))
    notices = OUTPUT / "NOTICES.txt"
    notice_pin = binding.digest(read(notices, 4 * binding.MIB))
    # Nothing built on Linux is launched here. Its receipt only pins the
    # source identities and the expected direct exchanges for a clean rebuild.
    with TemporaryDirectory(dir=temp, prefix="rg-saves-") as stage:
        folder = Path(stage)
        replay = driver.replay_in(folder, context["source"], tree)
        require(replay["verifier_sha256"] == support[script], "SAVED_VERIFIER")
        pins = saved_pins(replay, original, scenario)
        programs = tuple(folder / f"program-{n}.exe" for n in range(3))
        records = replay["builds"]

        def package():
            for path, row in zip(programs, records, strict=True):
                require(binding.digest(read(path, 64 * binding.MIB)) == row["executable_sha256"], "SAVED_EXE")
            require(binding.digest(read(notices, 4 * binding.MIB)) == notice_pin, "SAVED_NOTICES")
            return builder.build_saved_bytes(*programs[1:], notices, records, platform=TARGET, snapshot=programs[0])

        raw = package()
        print("SAVED_WINDOWS_INPUTS_MATCH", flush=True)
        result = installed_window(temp, raw, observer, pins, paired=True)
        require(raw == package(), "SAVED_PACKAGE")
        print("SAVED_WINDOWS_OUTPUTS_MATCH", flush=True)
    inputs.save(destination, dict(schema=2, **context, tree=tree, native_session=False,
                                  scope="expense-saved-installed-vscodium-windows-x64",
                                  release_authority=False, database_applied=False, replay=replay,
                                  observer_sha256=binding.digest(observer), verifier_sha256=support,
                                  notices_sha256=notice_pin, **result))


def main():
    paired = sys.argv[1:] == ["--saved"]
    require(sys.platform == "win32" and sys.maxsize > 2**32 and (paired or not sys.argv[1:])
            and os.environ.get("GITHUB_ACTIONS") == "true" and os.environ.get("RUNNER_OS") == "Windows"
            and os.environ.get("RUNNER_ARCH") == "X64"
            and os.environ.get("RUNNER_ENVIRONMENT", "github-hosted") == "github-hosted", "HOST")
    sha = os.environ["GITHUB_SHA"]
    context = dict(source=sha, run=os.environ["GITHUB_RUN_ID"], attempt=os.environ["GITHUB_RUN_ATTEMPT"])
    require(re.fullmatch("[a-f0-9]{40}", sha) and binding.git("rev-parse", "HEAD").decode().strip() == sha
            and all(re.fullmatch("[1-9][0-9]*", context[key]) for key in ("run", "attempt")), "CONTEXT")
    tree = binding.git("rev-parse", "HEAD^{tree}").decode().strip()
    require(re.fullmatch("[a-f0-9]{40}", tree), "TREE_ID")
    temp = Path(os.environ["RUNNER_TEMP"])
    require(temp.is_absolute() and re.fullmatch("[a-zA-Z]:", temp.drive) and temp.resolve(strict=True) == temp
            and shutil.disk_usage(temp).free >= 3 * 1024**3, "TEMP")
    destination = OUTPUT / ("saved-editor-windows.json" if paired else "expense-window-windows.json")
    archive._new_destination(destination)

    def checkout(name):
        data = read(ROOT / name, 256 * 1024)
        require(binding.git("show", sha + ":" + name) == data, "CHECKOUT")
        return data

    observer = checkout(common.VERIFIERS + "/expense-window.cjs")
    support = {name: binding.digest(checkout(name)) for name in (
        *(common.VERIFIERS + "/" + name for name in ("expense_windows.py", "expense_window.py",
                                                     "archive.py", "inputs.py", "supervisor.py", "run.py")),
        "scripts/verification/owned_editor_binding.py", "scripts/verification/expense_dap.py",
        "rentgen_core/native_process.py", "rentgen_core/errors.py", "integrations/expense-debug/build.py",
        "integrations/expense-debug/package.json", "integrations/expense-debug/extension.cjs",
        "integrations/expense-debug/README.md", "rust/posting-core/Cargo.lock", "LICENSE",
    )}
    builder = inputs.load(ROOT / "integrations/expense-debug/build.py", "expense_windows_build")
    if paired:
        return saved_window(temp, context, tree, checkout, observer, support, builder, destination)
    # Cargo may hard-link the release binary to its own deps directory.
    for parent in CLI.parents:
        archive._plain_directory(parent)
    pins = dict(cli_sha256=binding.digest(binding.read(CLI, 64 * binding.MIB)),
                scenario_sha256=binding.digest(checkout(common.SCENARIO)),
                source_sha256=binding.digest(checkout(common.MODULE)))
    cli = read(OUTPUT / "windows-cli.json", 16384)
    dap = read(OUTPUT / "dap-windows.json", 16384)
    notices = OUTPUT / "NOTICES.txt"
    verify_provenance(binding.decoded(cli), binding.decoded(dap), context, pins,
                      binding.digest(read(notices, 4 * binding.MIB)))
    raw = read(PACKAGE, 70 * binding.MIB)
    require(raw == read(temp / "second.vsix", len(raw))
            and raw == builder.build_bytes(CLI, notices, TARGET, pins["cli_sha256"]), "PACKAGE")
    result = installed_window(temp, raw, observer, pins)
    inputs.save(destination, dict(schema=1, **context, tree=tree, native_session=False,
                                  scope="expense-dap-installed-vscodium-windows-x64",
                                  observer_sha256=binding.digest(observer), verifier_sha256=support,
                                  windows_cli_sha256=binding.digest(cli), dap_sha256=binding.digest(dap),
                                  **result))


if __name__ == "__main__":
    try:
        main()
    except common.Rejected as error:
        raise SystemExit("EXPENSE_WINDOWS_" + str(error)) from None
    except Exception as error:
        line = 0
        for frame, number in traceback.walk_tb(error.__traceback__):
            if frame.f_globals is globals():
                line = number
        raise SystemExit(f"EXPENSE_WINDOWS_FAILED {type(error).__name__} line {line}") from None
