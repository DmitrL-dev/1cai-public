"""Own a real editor process tree with the installed Core Windows Job owner."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import time


NAVIGATION = ("nav-owner", "nav-peer", "nav-reopen")
VISIBLE = tuple(f"visible-{i}" for i in range(12)) + ("visible-switch", "visible-late-edit")
RELOADS = tuple(f"reload-{i}" for i in range(12)) + VISIBLE
TRIALS = ("start", "resume", *NAVIGATION, *RELOADS)


def editor_command(launch, base, mode):
    if mode in TRIALS:
        if (mode in NAVIGATION or mode in RELOADS) and launch.get("durable") is not True:
            raise ValueError("Durable profile required")
        if mode in VISIBLE and launch["shell"] != "theia":
            raise ValueError("Visible startup requires Theia")
        workspace = str(base / "profile/workspace")
        private = base / mode if mode in RELOADS else base
        user = str(private / ("trial-peer" if mode == "nav-peer" else "trial-user"))
        if launch["shell"] == "theia":
            # Theia parses its first positional argument with yargs. An
            # unknown Chromium switch can consume the workspace as its value.
            return [launch["editor"], workspace, "--disable-gpu", "--user-data-dir=" + user]
        if launch["shell"] != "codium":
            raise ValueError("Unknown comparison shell")
        return [launch["editor"], "--user-data-dir=" + user, "--disable-gpu",
                "--extensions-dir=" + launch["extensions"], "--extensionDevelopmentPath=" + launch["harness"],
                "--disable-workspace-trust", "--skip-welcome", "--skip-release-notes", "--new-window", workspace]
    if mode not in {"install", "first", "peer", "restart", "project-peer"}:
        raise ValueError("Unknown editor mode")
    if mode == "project-peer" and launch.get("project_peer") is not True:
        raise ValueError("Second project was not prepared")
    profile = "profile-b" if mode == "project-peer" else "profile"
    user = {"peer": "peer-user", "project-peer": "project-user"}.get(mode, "editor-user")
    editor = Path(launch["editor"])
    common = ["--user-data-dir", str(base / user), "--extensions-dir", str(base / "extensions")]
    if mode == "install":
        return [str(editor), str(editor.parent / "resources/app/out/cli.js"), *common,
                "--install-extension", launch["vsix"]]
    # Extension test mode disables persistent storage in this pinned editor.
    return [str(editor), *common, "--extensionDevelopmentPath=" + launch["harness"],
            "--disable-workspace-trust", "--skip-welcome", "--skip-release-notes", "--disable-gpu",
            "--new-window", str(base / profile / "workspace")]


def job_peak(child):
    import ctypes
    from rentgen_core.native_process import _api, _Extended
    stats = _Extended()
    if not _api().QueryInformationJobObject(child.job.handle, 9, ctypes.byref(stats), ctypes.sizeof(stats), None):
        raise ctypes.WinError()
    return stats.peak_job


def observed_host(profile):
    """Read the private extension host marker once, before the first sample."""
    marker = profile / "sample-host.json"
    if marker.is_symlink() or not marker.is_file() or not 1 <= marker.stat().st_size <= 10:
        raise ValueError("Invalid extension host marker")
    with marker.open("rb") as stream:
        raw = stream.read(11)
    if len(raw) > 10 or not raw.isdigit() or raw.startswith(b"0") or int(raw) > 0xFFFFFFFF:
        raise ValueError("Invalid extension host identity")
    return int(raw)


def job_sampler(path, expected):
    """Bind the CI-only Rust observer before opening the editor."""
    import ctypes
    module = Path(path)
    if (not module.is_absolute() or module.name != "rentgen_job_memory.dll"
            or module.is_symlink() or not module.is_file() or not 0 < module.stat().st_size <= 8 * 1024**2
            or hashlib.sha256(module.read_bytes()).hexdigest() != expected):
        raise ValueError("Invalid job observer")
    # Only the explicitly pinned DLL and Windows system dependencies.
    dll = ctypes.WinDLL(str(module), winmode=0x800)
    output = ctypes.c_uint64 * 8
    query = dll.rentgen_job_memory_by_role
    query.argtypes = (ctypes.c_void_p, ctypes.c_uint32, ctypes.c_uint32, ctypes.POINTER(output))
    query.restype = ctypes.c_int

    def sample(child, host):
        row = output()
        if query(child.job.handle, child.pid, host, ctypes.byref(row)) != 1:
            raise RuntimeError("No stable editor job observation")
        return dict(zip(("private_bytes", "largest_private_bytes", "processes",
                         "sample_us", "sample_attempts", "editor_private_bytes",
                         "host_private_bytes", "other_max_private_bytes"), row, strict=True))

    return sample


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--launch", required=True, type=Path)
    parser.add_argument("--mode", required=True, choices=("install", "first", "peer", "restart", "project-peer", *TRIALS))
    args = parser.parse_args()
    if sys.platform != "win32":
        raise RuntimeError("Real Windows editor required")
    from rentgen_core.native_process import OwnedProcess

    launch = json.loads(args.launch.read_text("utf-8"))
    base = args.launch.resolve(strict=True).parent
    editor = Path(launch["editor"])
    with editor.open("rb") as stream:
        editor_sha = hashlib.file_digest(stream, "sha256").hexdigest()
    if not editor.resolve(strict=True).is_relative_to(base) or editor_sha != launch["editor_exe_sha256"]:
        raise RuntimeError("Editor executable binding differs")
    profile = base / ("profile-b" if args.mode == "project-peer" else "profile")
    # Pair members share the exact captured workspace and durable selection.
    # Every process has a fresh editor profile. The installed BSL runtime
    # under local-app-data stays fixed, as in the primary navigation trial.
    private = base / args.mode if args.mode in RELOADS else base
    if args.mode == "project-peer":
        private = profile
    original = {key.upper(): value for key, value in os.environ.items()}
    system = Path(original["SYSTEMROOT"])
    # Editor, extension and Java receive no GitHub/Azure/SSH/model credentials.
    env = {k: v for k, v in original.items() if k.upper() in {
        "SYSTEMROOT", "WINDIR", "SYSTEMDRIVE", "COMSPEC", "PATHEXT",
        "NUMBER_OF_PROCESSORS", "PROCESSOR_ARCHITECTURE", "SESSIONNAME",
    }}
    env.update(PATH=os.pathsep.join((str(Path(sys.executable).parent), str(system / "System32"), str(system))),
               TEMP=str(private / "temp"), TMP=str(private / "temp"),
               USERPROFILE=str(private / "user-profile"), APPDATA=str(private / "app-data"),
               LOCALAPPDATA=str(profile / "local-app-data"), PYTHONUTF8="1",
               RENTGEN_EDITOR_PROFILE=str(profile))
    for name in ("temp", "user-profile", "app-data"):
        (private / name).mkdir(exist_ok=True)
    command = editor_command(launch, base, args.mode)
    trial = args.mode in TRIALS
    extended = args.mode == "nav-reopen" and original.get("RENTGEN_LONG_RELOAD") == "1"
    if extended:
        sampler_pin = original["RENTGEN_JOB_MEMORY_SHA256"]
        sample = job_sampler(original["RENTGEN_JOB_MEMORY"], sampler_pin)
        env["RENTGEN_LONG_RELOAD"] = "1"
    if trial:
        env.update(RENTGEN_SHELL_TRIAL=args.mode, RENTGEN_START_MS=str(time.time_ns() // 1_000_000))
        if launch["shell"] == "theia":
            env.update(THEIA_CONFIG_DIR=str(private / ("peer-config" if args.mode == "nav-peer" else "config")),
                       THEIA_PLUGINS=(private / "plugins").as_uri().replace("file:", "local-dir:", 1))
    elif args.mode == "install":
        env["ELECTRON_RUN_AS_NODE"] = "1"
    else:
        env.update(RENTGEN_WORKBENCH_PHASE=args.mode, RENTGEN_WORKBENCH_LAUNCH=str(args.launch.resolve(strict=True)))
    os.environ.clear()
    os.environ.update(env)
    report = {"schema": 1, "mode": args.mode, "accepted": False, "cleanup_complete": False,
              "credential_environment": "explicit_allowlist", "runtime": "actual_windows_process_tree"}
    try:
        with (base / "evidence" / ("editor-" + args.mode + ".log")).open("xb") as log:
            child = None
            try:
                with OwnedProcess(subprocess.list2cmdline(command), editor, log, log, cwd=base) as child:
                    report["editor_process_id"] = child.pid
                    if trial:
                        end = time.monotonic() + (360 if extended else 155)
                        points = (0, 6, 38, 70, 102, 130) if extended else ()
                        peaks = []
                        while not (profile / ("result-" + args.mode + ".json")).exists():
                            if child.poll() is not None or time.monotonic() >= end:
                                with Path(log.name).open("rb") as reader:
                                    output = reader.read(1024 * 1024).lower()
                                # Publish only fixed labels. Exceptions and paths
                                # from a third-party editor stay in the private log.
                                labels = ["unknown argument", "backend", "workspace", "enoent",
                                          "eacces", "plugin", "extension host", "uncaught", "error"]
                                print("No probe", child.poll(), [s for s in labels if s.encode() in output])
                                raise RuntimeError("Missing editor comparison receipt")
                            if len(peaks) < len(points):
                                completed = points[len(peaks)]
                                if (profile / f"sample-{completed}").is_dir():
                                    if completed == 0:
                                        report["job_host_pid"] = observed_host(profile)
                                    memory = sample(child, report["job_host_pid"])
                                    peaks.append({"completed": completed, "peak_job_bytes": job_peak(child), **memory})
                                    (profile / f"sampled-{completed}").mkdir()
                            time.sleep(0.25)
                        # A shell without workbench.action.quit is still closed
                        # by the job owner after allowing workspace state to flush.
                        try:
                            report["exit_code"] = child.wait(timeout=10)
                        except subprocess.TimeoutExpired:
                            report["exit_code"] = None
                        report["peak_job_bytes"] = job_peak(child)
                        if extended:
                            report["job_memory_sha256"] = sampler_pin
                            report["reload_peaks"] = peaks
                    else:
                        report["exit_code"] = child.wait(timeout=360 if args.mode != "install" else 120)
                    report["active_before_owned_cleanup"] = child.job.active()
                report["cleanup_complete"] = True
            finally:
                if child is not None and child.job.handle is not None:
                    child.close()
                    report["cleanup_complete"] = True
        if report["exit_code"] != 0 and not (trial and report["exit_code"] is None):
            raise RuntimeError("Editor process returned nonzero")
        report["accepted"] = True
    except Exception as error:
        report["error"] = type(error).__name__
        raise
    finally:
        (base / "evidence" / ("supervisor-" + args.mode + ".json")).write_text(json.dumps(report, indent=2) + "\n", "utf-8")


if __name__ == "__main__":
    main()
