"""Run the real expense adapter under a pinned Linux VSCodium debug session."""
import os
from pathlib import Path
import re
import secrets
import stat
import subprocess
import sys
import traceback

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
MODULE = "integrations/expense-bsl/ExpenseDemo/Forms/Check/Ext/Form/Module.bsl"
SCENARIO = "rust/posting-core/fixtures/expense.json"
VERIFIERS = "scripts/verification/editor_workbench"
IDENTITY = "rentgen.expense-debug"
VERSION = "0.0.1"
TARGET = "linux-x64"
DIRECTORY = f"{IDENTITY}-{VERSION}"
ENTRY_STAGES = (
    "IDLE", "PENDING", "STACK", "URI", "OPEN", "MODEL", "FOCUS", "OTHER", "WAIT_TAB", "TAB_CHANGED",
    "SHOW", "SHOW_REJECTED", "SHOW_RETURNED", "ACTIVATION_TIMEOUT",
    "SHOW_THROW", "NO_PANE", "NO_PANE_AWAY", "NO_PANE_VISIBLE", "NO_PANE_BLUR",
    "LOST_EDITOR", "LOST_EDITOR_AWAY", "LOST_EDITOR_VISIBLE", "LOST_EDITOR_BLUR", "NATIVE", "REVEALED", "GONE", "FAILED",
)
STAGES = {
    "PROFILE", "ENV", "EXTENSION", "BUSY", "SESSION", "CLEAR_POINT",
    "CONDITION_ADD", "CONDITION_RUN", "CONDITION_CLEAR",
    "RESTART_SESSION", "RESTART_SOURCE", "RESTART_SCOPES", "RESTART_VARIABLES",
    "KEY_WINDOW", "KEY_FOCUS", "KEY_F10", "KEY_F9", "KEY_F5",
    "MODEL_REQUEST", "MODEL_REPLY", "MODEL_CHECK", "MODEL_READY",
    "WORKSPACE", "START", "STEP_OVER", "BREAKPOINT", "BREAKPOINT_RETURN", "CONTINUE", "BACK", "STALE",
    "ENTRY_STACK_REQUEST_67", "ENTRY_STACK_REPLY_67", "ENTRY_COLUMN_67",
    "SOURCE_REQUEST_67", "SOURCE_REPLY_67", "OPEN_67",
    "NO_EDITOR_VISIBLE_67", "NO_EDITOR_TAB_67", "NO_EDITOR_VISIBLE_TAB_67",
    *(f"NO_EDITOR_ENTRY_{value}_67" for value in ENTRY_STAGES),
    *(f"TAB_{path}_{active}_{value}_67" for path in ("EXACT", "SLASH")
      for active in ("G0T0", "G0T1", "G1T0", "G1T1") for value in ENTRY_STAGES),
    "CLOSED_71", "CLOSED_93", "CLOSED_92",
    "STALE_SCOPES", "STALE_VARIABLES", "END", "ADAPTER_NO_EXIT", "DAP_PROTOCOL",
    *(f"ADAPTER_{kind}_{phase}" for kind in ("CLOSE", "ERROR", "SIGNAL", "EXIT2", "EXIT", "ORDER")
      for phase in ("START", "MODEL_REQUEST", "MODEL_REPLY", "MODEL_CHECK", "MODEL_READY", "READY",
                    "ENTRY", "STEP", "CONDITION", "BREAK", "BACK", "TERM", "END")),
    *("DAP_" + cmd for cmd in ("SOURCE", "STACKTRACE", "LAUNCH", "STOPPED", "TERMINATED",
                               "NEXT", "CONTINUE", "STEPBACK", "STEPOUT", "SETBREAKPOINTS",
                               "SCOPES", "VARIABLES", "DISCONNECT", "RENTGENMODELREADY")),
    *(f"{kind}_{line}" for kind in ("STACK", "FOCUS", "URI", "URI_QUERY", "SELECTION", "TEXT", "LOCALS",
                                     "DIRTY", "LANGUAGE", "CONTENT", "NO_EDITOR", "OTHER_EDITOR",
                                     "HIDDEN", "ORIGIN", "CARET", "VIEWPORT")
      for line in (67, 71, 93, 92)),
}


class Rejected(Exception):
    """Only constant stage labels may reach the Actions log."""


def require(condition, stage):
    if not condition:
        raise Rejected(stage)


def _session(doc, api_version, pins, schema):
    # The launch type determines the number of stops. A different schema
    # describes a different run, regardless of its variable request methods.
    require(type(doc) is dict and type(doc.get("schema")) is int and doc["schema"] == schema,
            "OBSERVATION")
    variables = doc.get("variables")
    stops = 5 if schema in (2, 3) else 4
    require(type(variables) is list and len(variables) == stops and
            all(method in ("ide", "custom") for method in variables) and doc.get("breakpoint") == "ide"
            and doc.get("adapter_exit_observed") is True and type(doc.get("stdout_close_observed")) is bool, "METHOD")
    return dict(schema=schema, api_version=api_version, **pins, source_reference=1,
                installed=True, command="rentgenExpense.debugDemo", second_start_refused=True, model_before_entry=True,
                language="rentgen-expense-bsl", breakpoint_command="editor.debug.action.toggleBreakpoint",
                disconnect=True, adapter_exit_observed=True, stdout_close_observed=doc["stdout_close_observed"],
                lines=[67, 71, 93, 92], callers=[48] * 4, reasons=["entry", "step", "breakpoint", "step"],
                variables=variables, breakpoint="ide", document="RN-002", expected_revision=0,
                revision=0, sku="CABLE", requested=110000, available=107500, movements=0,
                stale_frame=True, stale_variables=True, terminated=True)


SNAPSHOT_PINS = {"snapshot_cli_sha256", "snapshot_source_sha256", "snapshot_build_inputs_id"}


def _saved_sessions(doc, api_version, pins):
    fields = {"cli_sha256", "source_sha256", "scenario_sha256", "build_inputs_id",
              "second_cli_sha256", "second_build_inputs_id"}
    history = "snapshot_build_inputs_id" in pins
    if history:
        fields.update(SNAPSHOT_PINS)
    require(set(pins) == fields and
            all(isinstance(v, str) and re.fullmatch("[a-f0-9]{64}", v) for v in pins.values()) and
            pins["cli_sha256"] != pins["second_cli_sha256"] and
            pins["build_inputs_id"] != pins["second_build_inputs_id"], "PINS")
    if history:
        require(pins["snapshot_source_sha256"] != pins["source_sha256"] and
                all(pins["snapshot_" + key] not in (pins[key], pins["second_" + key])
                    for key in ("build_inputs_id", "cli_sha256")), "PINS")

    def expected(value, index):
        prefix = "" if index == 1 else "second_"
        identity = {"cli_sha256": pins[prefix + "cli_sha256"], "source_sha256": pins["source_sha256"],
                    "scenario_sha256": pins["scenario_sha256"]}
        session = _session(value, api_version, identity, (5 if history else 4) if index == 1 else 1)
        session.update(build_inputs_id=pins[prefix + "build_inputs_id"], loaded_before_model=True,
                       command="rentgenExpense.debugSave" + str(index), lines=[68, 72, 94, 93],
                       callers=[49] * 4, requested=110002, available=107498,
                       foreign_refused=["source", "setBreakpoints"])
        return session

    first = expected(doc, 1)
    second = expected(doc["restart"].get("observation"), 2)
    if history:
        snapshot = doc.get("snapshot")
        require(type(snapshot) is dict, "OBSERVATION")
        identity = dict(cli_sha256=pins["snapshot_cli_sha256"], source_sha256=pins["snapshot_source_sha256"],
                        scenario_sha256=pins["scenario_sha256"])
        original = _session(snapshot.get("observation"), api_version, identity, 1)
        original.update(build_inputs_id=pins["snapshot_build_inputs_id"], loaded_before_model=True,
                        command="rentgenExpense.debugSnapshot",
                        foreign_refused=["source", "setBreakpoints", "checksum.source", "checksum.setBreakpoints",
                                         "previous.source", "previous.setBreakpoints"])
        first["snapshot"] = _restart(original)
    return first, second


def _restart(observation):
    return dict(fresh_session=True, fresh_source_uri=True, points_cleared=True, reused_numbers=True,
                old_requests_rejected=["source", "scopes", "variables"], current_requests_verified=True,
                observation=observation)


def verify_observation(doc, api_version, pins, *, keyboard=False, paired=False):
    import json

    require(type(doc) is dict, "OBSERVATION")
    if set(doc) == {"error"}:
        label = doc["error"]
        labels = STAGES
        if paired:
            labels = labels | {"FOREIGN_BUILD", "DAP_LOADEDSOURCE"} | {
                re.sub(r"_(67|71|92|93)$", lambda m: "_" + str(int(m[1]) + 1), item) for item in STAGES
            }
        require(isinstance(label, str) and label.removeprefix("TIMEOUT_") in labels, "OBSERVER")
        raise Rejected(label)
    again = doc.get("restart")
    require(type(again) is dict and not (paired and keyboard), "OBSERVATION")
    if paired:
        expected, restart = _saved_sessions(doc, api_version, pins)
    else:
        expected = _session(doc, api_version, pins, 3 if keyboard else 2)
        expected.update(lines=[67, 71, 92, 93, 92], callers=[48] * 5,
                        reasons=["entry", "step", "breakpoint", "breakpoint", "step"],
                        conditional=dict(line=92, sku="CABLE", requested=110000, available=107500, removed=True))
        restart = _session(again.get("observation"), api_version, pins, 1)
    expected["restart"] = _restart(restart)
    if keyboard:
        expected["restart"]["shortcuts"] = [
            dict(key="F10", line=67, request="next"),
            dict(key="F9", line=93, request="setBreakpoints"),
            dict(key="F5", line=71, request="continue"),
        ]
    # Distinguish booleans from numbers, reject extra fields and all payloads
    # which could smuggle source text, paths or arbitrary variable values.
    require(json.dumps(doc, sort_keys=True) == json.dumps(expected, sort_keys=True), "OBSERVATION")
    return expected


def renderer_hints(user_data):
    """Inspect only the first window of this ephemeral, already stopped CI editor."""
    def plain(info):
        return not getattr(info, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT

    def directory(path):
        info = path.lstat()
        return stat.S_ISDIR(info.st_mode) and plain(info)

    markers = (
        ("NO_SESSION", b"Unable to resolve the resource without a debug session"),
        ("RESOLVE_CONTENT", b"Unable to resolve text model content for resource"),
        ("RESOLVE_MODEL", b"Unable to resolve resource"),
        ("MODEL_TYPE", b"Unexpected model for TextResourceEditorInput"),
        ("OPEN_TEXT", b"Unable to open file as text"),
        ("DUPLICATE", b"ModelService: Cannot add model because it already exists"),
        ("URI", b"[UriError]"),
        ("ASSERT", b"Assertion Failed"),
        ("DISPOSED", b"Model is disposed"),
        ("TYPE", b"TypeError:"),
        ("RANGE", b"RangeError:"),
        ("REFERENCE", b"ReferenceError:"),
        ("MODULE", b"Module.bsl"),
    )
    logs = user_data / "logs"
    try:
        if not directory(user_data) or not directory(logs):
            return "UNAVAILABLE"
        sessions = []
        for n, item in enumerate(logs.iterdir()):
            if n >= 32:
                return "LIMIT"
            if re.fullmatch("[0-9]{8}T[0-9]{6}", item.name) and directory(item):
                sessions.append(item)
        if not sessions:
            return "UNAVAILABLE"
        first = max(sessions, key=lambda p: p.name) / "window1"
        if not directory(first):
            return "UNAVAILABLE"
        path = first / "renderer.log"
        info = path.lstat()
        if not plain(info) or not stat.S_ISREG(info.st_mode) or info.st_nlink != 1 or info.st_size > 2**20:
            return "UNAVAILABLE"
        with path.open("rb") as stream:
            if not os.path.samestat(info, os.fstat(stream.fileno())):
                return "UNAVAILABLE"
            raw = stream.read(2**20 + 1)
        if len(raw) != info.st_size:
            return "UNAVAILABLE"
    except OSError:
        return "UNAVAILABLE"
    # A diagnostic hint is not proof of a specific editor failure. Nothing
    # parsed from a renderer line can become an exception label or receipt.
    errors = b"\n".join(line for line in raw.splitlines() if b"[error]" in line)
    if not errors:
        return "NO_ERRORS"
    return ",".join(name for name, marker in markers if marker in errors) or "UNCLASSIFIED"


def verify_closed_window(doc, api_version, pins, user_data, *, keyboard=False, paired=False):
    try:
        return verify_observation(doc, api_version, pins, keyboard=keyboard, paired=paired)
    except Rejected as error:
        if str(error).removeprefix("TIMEOUT_").startswith(("TAB_", "NO_EDITOR_", "MODEL_", "ADAPTER_")):
            print("EXPENSE_RENDERER_HINTS=" + renderer_hints(user_data), file=sys.stderr if paired else sys.stdout, flush=True)
        raise


def manifest():
    return dict(name="expense-window-observer", publisher="rentgen", version="0.0.1",
                main="./expense-window.cjs", engines=dict(vscode="^1.101.0"),
                activationEvents=["onStartupFinished"])


def private(path, data, mode):
    with path.open("xb") as out:
        out.write(data)
        os.fchmod(out.fileno(), mode)


def checked(binding, path, mode, limit):
    info = path.lstat()
    require(stat.S_ISREG(info.st_mode) and info.st_nlink == 1 and info.st_uid == os.getuid()
            and stat.S_IMODE(info.st_mode) == mode, "PRIVATE_FILE")
    return binding.read(path, limit)


def install_editor(editor, root, package, title=None):
    try:
        editor._install(root, package, settings={
            "debug.openDebug": "openOnDebugBreak", "debug.focusEditorOnBreak": True,
            "debug.confirmOnExit": "never", "window.title": title,
        })
    except subprocess.TimeoutExpired:
        raise Rejected("INSTALL_TIMEOUT") from None
    except subprocess.CalledProcessError as error:
        raise Rejected("INSTALL_TIMEOUT" if error.returncode == 124 else "INSTALL") from None


def private_display(temp):
    # The workflow creates this screen for this one observer. No existing
    # desktop or default authority is an acceptable target for function keys.
    home = temp / "expense-screen"
    authority = home / "Xauthority"
    require(os.environ.get("RENTGEN_EXPENSE_SCREEN") == "github-hosted" and
            re.fullmatch(r":[1-9][0-9]{1,4}", os.environ.get("DISPLAY", "")) and
            os.environ.get("XAUTHORITY") == str(authority), "DISPLAY")
    for path, kind, mode in ((home, stat.S_ISDIR, 0o700), (authority, stat.S_ISREG, 0o600)):
        info = path.lstat()
        require(kind(info.st_mode) and info.st_uid == os.getuid() and stat.S_IMODE(info.st_mode) == mode,
                "DISPLAY")
    require(info.st_size > 0 and info.st_nlink == 1, "DISPLAY")


def run_editor(root, profile, pins, title):
    private_display(root.parent)
    env = dict(PATH="/usr/bin:/bin", HOME=str(root / "home"), TMPDIR=str(root / "tmp"),
               LANG="C.UTF-8", DISPLAY=os.environ["DISPLAY"], XAUTHORITY=os.environ["XAUTHORITY"],
               RENTGEN_EXPENSE_KEY_TITLE=title,
               XDG_RUNTIME_DIR=str(root / "xdg"), GDK_BACKEND="x11", RENTGEN_EXPENSE_PROFILE=str(profile))
    env["RENTGEN_EXPENSE_EXTENSION"] = str(root / "extensions" / DIRECTORY)
    env.update({"RENTGEN_EXPENSE_" + key.upper(): digest for key, digest in pins.items()})
    args = ["/usr/bin/python3", "-I", "-B", HERE / "linux_tree.py", "100", root / "editor/codium",
            "--user-data-dir", root / "user-data", "--extensions-dir", root / "extensions",
            "--extensionDevelopmentPath=" + str(root / "observer"), "--new-window", "--skip-welcome",
            "--skip-release-notes", "--disable-gpu", "--disable-updates", "--disable-telemetry"]
    with subprocess.Popen(args, env=env, cwd=root, start_new_session=True, stdin=subprocess.DEVNULL,
                          stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL) as proc:
        try:
            return proc.wait(timeout=120)
        except subprocess.TimeoutExpired:
            # Let the private subreaper drain helpers, including detached children.
            proc.terminate()
            try:
                proc.wait(timeout=12)
            except subprocess.TimeoutExpired:
                proc.kill()
            raise Rejected("TREE_TIMEOUT") from None


def observation_path(profile, original, status):
    # linux_tree reports its own deadline as 124. A missing result must not
    # hide a failed process tree, nor can a leftover file override that failure.
    if status and type(status) is int:
        print(f"EXPENSE_WINDOW_TREE_EXIT={status}", file=sys.stderr, flush=True)
    require(status != 124, "TREE_TIMEOUT")
    require(status == 0, "TREE")
    info = profile.lstat()
    require(os.path.samestat(info, original) and stat.S_ISDIR(info.st_mode)
            and info.st_uid == os.getuid() and stat.S_IMODE(info.st_mode) == 0o700, "PROFILE")
    require([path.name for path in profile.iterdir()] == ["observation.json"], "NO_OBSERVATION")
    return profile / "observation.json"


def main(*, saved=None):
    paired = saved is not None
    require(sys.platform == "linux" and os.uname().machine == "x86_64" and os.getuid() != 0
            and os.environ.get("GITHUB_ACTIONS") == "true" and
            sys.argv[1:] == (["--compare-editor"] if paired else []), "HOST")
    sys.path.insert(0, str(HERE))
    try:
        import linux_install as editor
    finally:
        sys.path.pop(0)
    binding, inputs = editor.binding, editor.inputs
    sha = os.environ["GITHUB_SHA"]
    run, attempt = os.environ["GITHUB_RUN_ID"], os.environ["GITHUB_RUN_ATTEMPT"]
    require(re.fullmatch("[a-f0-9]{40}", sha) and binding.git("rev-parse", "HEAD").decode().strip() == sha
            and all(re.fullmatch("[1-9][0-9]*", value) for value in (run, attempt)), "CONTEXT")
    tree = binding.git("rev-parse", "HEAD^{tree}").decode().strip()

    def checkout(name):
        raw = binding.read(ROOT / name, 256 * 1024)
        require(binding.git("show", sha + ":" + name) == raw, "CHECKOUT")
        return raw

    module = checkout(MODULE)
    scenario = checkout(SCENARIO)
    observer = checkout(VERIFIERS + "/expense-window.cjs")
    support = {name: binding.digest(checkout(VERIFIERS + "/" + name)) for name in
               ("expense_window.py", "linux_install.py", "linux_tree.py", "archive.py", "inputs.py")}
    temp = Path(os.environ["RUNNER_TEMP"])
    editor._plain(temp)
    root = temp / "expense-codium"
    root.mkdir(mode=0o700)
    for name in ("xdg", "profile", "observer"):
        (root / name).mkdir(mode=0o700)
    profile = root / "profile"
    original = profile.lstat()
    bundle = {
        # Only the installed VSIX supplies the CLI and the scenario.
        root / "observer/expense-window.cjs": (observer, 0o400),
        root / "observer/package.json": (binding.encoded(manifest()).encode(), 0o400),
    }
    for path, (raw, mode) in bundle.items():
        private(path, raw, mode)
    builder = inputs.load(ROOT / "integrations/expense-debug/build.py", "expense_build")
    if paired:
        folder, records = saved
        editor._plain(folder)
        baseline, first, second = records
        package = folder / "expense-history.vsix"
        pins = dict(cli_sha256=first["executable_sha256"], second_cli_sha256=second["executable_sha256"],
                    build_inputs_id=first["build_inputs_id"], second_build_inputs_id=second["build_inputs_id"],
                    scenario_sha256=binding.digest(scenario), source_sha256=first["source_sha256"],
                    snapshot_source_sha256=baseline["source_sha256"], snapshot_cli_sha256=baseline["executable_sha256"],
                    snapshot_build_inputs_id=baseline["build_inputs_id"])
        require(pins["source_sha256"] != binding.digest(module) == pins["snapshot_source_sha256"], "SOURCE")
        parts = (folder / "program-1", folder / "program-2", folder / "NOTICES.txt", records)
        snapshot = folder / "program-0"
        private(package, builder.build_saved_bytes(*parts, snapshot=snapshot), 0o400)
        raw = binding.read(package, 134 * binding.MIB)
        require(raw == builder.build_saved_bytes(*parts, snapshot=snapshot), "PACKAGE")
    else:
        cli = ROOT / "output/expense/rentgen-expense"
        editor._plain(cli.parent)
        editor._regular(cli)
        binary = binding.read(cli, 64 * binding.MIB)
        require(binding.digest(binary) == os.environ["RENTGEN_CLI_SHA256"], "CLI")
        pins = dict(cli_sha256=binding.digest(binary), scenario_sha256=binding.digest(scenario),
                    source_sha256=binding.digest(module))
        package = ROOT / "output/expense-debug-linux-x64.vsix"
        editor._regular(package)
        raw = binding.read(package, 70 * binding.MIB)
        rebuilt = builder.build_bytes(cli, cli.with_name("NOTICES.txt"), TARGET, pins["cli_sha256"])
        require(raw == rebuilt, "PACKAGE")
    archive = root / "editor.tar.gz"
    editor._download(archive)
    entries = editor._inventory(archive, root / "editor")
    commit = editor._editor(root / "editor", entries)
    title = "Rentgen-" + secrets.token_hex(16)
    install_editor(editor, root, package, title)

    def verify_install():
        files = editor.installed_extension(root / "extensions", raw, IDENTITY, VERSION)
        require(files["bin/rentgen-expense"]["sha256"] == pins["cli_sha256"] and
                files["data/expense.json"]["sha256"] == pins["scenario_sha256"], "PAYLOAD")
        extension = root / "extensions" / DIRECTORY
        require(os.access(extension / "bin/rentgen-expense", os.X_OK), "EXECUTE")
        if paired:
            require(files["bin/rentgen-expense-2"]["sha256"] == pins["second_cli_sha256"] and
                    os.access(extension / "bin/rentgen-expense-2", os.X_OK), "PAYLOAD")
            require(files["bin/rentgen-expense-snapshot"]["sha256"] == pins["snapshot_cli_sha256"] and
                    os.access(extension / "bin/rentgen-expense-snapshot", os.X_OK), "PAYLOAD")
        require(binding.decoded(binding.read(extension / "inputs.json", 4096))
                == dict(schema=3 if paired else 1, platform=TARGET, **pins), "PINS")
        return editor._receipt(files)

    installed_tree = verify_install()
    keyboard = Path("/usr/bin/xdotool")
    driver_sha256 = None if paired else binding.digest(binding.read(keyboard, 2 * binding.MIB))
    status = run_editor(root, profile, pins, title)
    if not paired:
        require(driver_sha256 == binding.digest(binding.read(keyboard, 2 * binding.MIB)), "KEY_WINDOW")
    result = observation_path(profile, original, status)
    observation = verify_closed_window(binding.decoded(checked(binding, result, 0o600, 8192 if paired else 4096)),
                                       editor.PIN["api_version"], pins, root / "user-data",
                                       keyboard=not paired, paired=paired)
    require(commit == editor._editor(root / "editor", entries), "EDITOR")
    require(installed_tree == verify_install() and raw == binding.read(package, len(raw)), "INSTALLED")
    for path, (expected, mode) in bundle.items():
        require(checked(binding, path, mode, len(expected)) == expected, "CHANGED")
    install = dict(version=editor.PIN["version"], api_version=editor.PIN["api_version"], commit=commit,
                   archive_sha256=editor.PIN["sha256"], editor_exe_sha256=entries["codium"][3],
                   editor_tree_sha256=editor._receipt(entries), extension_id=IDENTITY,
                   extension_version=VERSION, extension_tree_sha256=installed_tree,
                   vsix_sha256=binding.digest(raw))
    receipt = dict(schema=1, source=sha, tree=tree, run=run, attempt=attempt, install=install,
                   observer_sha256=binding.digest(observer), verifier_sha256=support,
                   observation=observation, process_tree_closed=True, installed_bytes_rechecked=True,
                   native_session=False)
    if paired:
        receipt.update(schema=2, scope="expense-saved-installed-vscodium-linux-x64", release_authority=False,
                       database_applied=False, builder_sha256=binding.digest(checkout("integrations/expense-debug/build.py")),
                       extension_sha256=binding.digest(checkout("integrations/expense-debug/extension.cjs")))
        inputs.save(ROOT / "output/saved-editor.json", receipt)
    else:
        receipt.update(scope="expense-dap-installed-vscodium-linux-x64", xdotool_sha256=driver_sha256)
        inputs.save(ROOT / "output/expense-window.json", receipt)


def failure_site(error):
    # Expose the innermost trusted verifier line without leaking arguments,
    # local paths, exception values or third-party module names.
    site = "observer"
    for frame, line in traceback.walk_tb(error.__traceback__):
        source = Path(frame.f_code.co_filename)
        if source.parent == HERE and source.name in (
            "expense_window.py", "linux_install.py", "run.py", "archive.py",
        ):
            site = f"{source.stem} line {line}"
    return site


if __name__ == "__main__":
    try:
        main()
    except Rejected as error:
        raise SystemExit("EXPENSE_WINDOW_" + str(error)) from None
    except Exception as error:
        raise SystemExit(f"EXPENSE_WINDOW_FAILED {type(error).__name__} {failure_site(error)}") from None
