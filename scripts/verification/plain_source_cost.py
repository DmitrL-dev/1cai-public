"""Paired Linux CLI starts on the two retained, synthetic SDK captures.

A and B are fresh offline installs. The accepted environment only supplies its
previously checked fixture. Inotify runs separately from the timed requests.
"""
import base64
from contextlib import closing
import json
import os
from pathlib import Path
import platform
import re
import sqlite3
import stat
from statistics import median
import subprocess
import sys
from tempfile import TemporaryDirectory
from time import perf_counter_ns
from types import ModuleType
from uuid import UUID


ROOT = Path(__file__).resolve().parents[2]
OUTPUT = ROOT / "output"
WORK = OUTPUT / "installed-owned-linux/sdk-work/native-source-queries"
REGISTRY = WORK / "registry.sqlite3"
STATE = WORK / "state/state.sqlite3"
PROFILE = WORK / "profile/identity.json"
TIME = Path("/usr/bin/time")
VERSION = "0.1.0.dev20"
WHEEL = f"rentgen_core-{VERSION}-py3-none-any.whl"
CONTROL = "3fefeef8809b02e8a34654c4d8e2d6af9be6dcc8"
CONTROL_TREE = "99cb12dee6373ccfc090bf7b48e08868ec81f524"
# The complete wheel inputs at 3fefeef are unchanged from offline-linux-5a35f79.
CONTROL_WHEEL = "883630f3783b6768d428b644039973a5dfc5009485a5381861bc642f24d77865"
ORDER = ["AB", "BA"] * 3


def require(ok, message):
    if not ok:
        raise RuntimeError(message)


def committed(source, name):
    path = Path(__file__).resolve().with_name(name)
    raw = subprocess.check_output(
        ["git", "--no-replace-objects", "show", source + ":" + path.relative_to(ROOT).as_posix()],
        cwd=ROOT, timeout=15)
    require(not path.is_symlink() and path.read_bytes() == raw, "Verification source changed")
    return raw


def helper(source, name):
    module = ModuleType(name)
    module.__file__ = str(Path(__file__).resolve().with_name(name + ".py"))
    exec(compile(committed(source, name + ".py"), module.__file__, "exec"), module.__dict__)
    return module


def checked_wheel(check, root, source, path, expected_sha):
    require(root.resolve(strict=True) == root and path.resolve(strict=True) == path
            and path.name == WHEEL, "Unexpected source or wheel path")
    check.ROOT = root
    files, tree = check.checkout_files(source)
    raw = check.read_regular(path, 64 * 1024**2)
    require(check.sha(raw) == expected_sha, "Wheel differs from its trusted digest")
    inventory = check.wheel_product(raw, files, VERSION)
    return files, tree, raw, inventory


def install(check, directory, raw):
    directory.mkdir(mode=0o700)
    wheel = directory / WHEEL
    check.copy_owned(wheel, raw, 0o600)
    prefix = directory / "venv"
    python = prefix / "bin/python"
    code, _, error = check.run([sys.executable, "-I", "-B", "-m", "venv", prefix], cwd=directory, timeout=60)
    require(code == 0 and not error and python.samefile(sys.executable), "Isolated venv creation failed")
    arguments = check.install_arguments(python, wheel)
    arguments.insert(2, "-B")
    code, _, error = check.run([*arguments, "--no-compile"], cwd=directory, timeout=60)
    require(code == 0 and not error, "Offline wheel installation failed")
    return [python, "-I", "-B", "-X", "utf8", "-X", "pycache_prefix=" + str(directory / "bytecode")]


def audit(check, interpreter, files):
    prefix = interpreter[0].parents[1]
    site = prefix / "lib/python3.11/site-packages"
    origin = """
import importlib, importlib.metadata, json, sys
print(json.dumps([sys.prefix, importlib.metadata.version("rentgen-core"),
                  [importlib.import_module(name).__file__ for name in sys.argv[1:]]]))
"""
    code, out, error = check.run([*interpreter, "-c", origin, *check.PACKAGES], cwd=prefix)
    require(code == 0 and not error and json.loads(out) == [
        str(prefix), VERSION, [str(site / name / "__init__.py") for name in check.PACKAGES]],
        "Unexpected installed import origin")
    installed = {}
    for package in check.PACKAGES:
        for path in (site / package).rglob("*"):
            require(path.resolve(strict=True) == path, "Unexpected installed file alias")
            if not path.is_dir():
                installed[path.relative_to(site).as_posix()] = check.read_regular(path, 64 * 1024**2)
    require(installed == files, "Installed product bytes differ from the selected commit")


def registration(watch):
    for directory in (WORK, PROFILE.parent, STATE.parent):
        info = directory.lstat()
        require(stat.S_ISDIR(info.st_mode) and directory.resolve(strict=True) == directory
                and info.st_uid == os.geteuid() and stat.S_IMODE(info.st_mode) == 0o700,
                "Expected a private SDK fixture directory")
    require(not os.path.lexists(WORK / "source"), "Live SDK source must remain absent")
    watch._stamp(PROFILE)
    watch._stamp(STATE)

    def rows(database, query):
        # The registry inherits the creating command's umask inside WORK.
        for suffix in ("", "-wal", "-shm", "-journal"):
            path = database.with_name(database.name + suffix)
            if suffix and not os.path.lexists(path):
                continue
            info = path.lstat()
            require(stat.S_ISREG(info.st_mode) and info.st_nlink == 1 and info.st_uid == os.geteuid()
                    and not info.st_mode & 0o022 and path.resolve(strict=True) == path,
                    "Unsafe SDK fixture database or sidecar")
        with closing(sqlite3.connect(database.as_uri() + "?mode=ro", uri=True)) as db:
            db.execute("PRAGMA query_only=ON")
            return db.execute(query).fetchmany(2)

    # Open only fixed fixture paths. Never follow a locator read from the registry.
    projects = rows(STATE, "SELECT project_id FROM project")
    require(len(projects) == 1, "Expected one owned SDK project")
    project = projects[0][0]
    require(rows(REGISTRY, "SELECT project_id, source_root, state_root FROM projects")
            == [(project, str(WORK / "source"), str(STATE.parent))], "Unexpected SDK project registration")
    return project


def fixture(check, probe, watch, snapshots):
    project = registration(watch)
    generations = STATE.parent / "generations"
    require(generations.resolve(strict=True) == generations, "Unexpected SDK generations alias")
    roots = list(generations.iterdir())
    require(len(roots) == 2 and all(root.resolve(strict=True) == root for root in roots),
            "Expected two owned generations")
    manifests = [check.read_regular(root / "manifest.json", 1024**2) for root in roots]
    documents = {check.sha(raw): json.loads(raw) for raw in manifests}
    first, second = snapshots
    require(first != second and set(documents) == set(snapshots), "Snapshot pins differ from the SDK run")
    require(all(doc["project_id"] == project for doc in documents.values()), "SDK project differs from snapshots")
    state = dict(project_id=project, state=STATE)
    images = {first: probe.IMAGES, second: {**probe.IMAGES, probe.CALLER: b"// revised caller\n" + probe.IMAGES[probe.CALLER]}}
    files = {pin: watch._retained_files(probe, state, pin, images[pin]) for pin in snapshots}
    require(all(len(group) == 8 for group in files.values()), "Unexpected retained file count")
    return project, images, documents, files


def queries(check, probe, project, snapshot, document, images):
    pin = dict(project_id=project, snapshot_id=snapshot, manifest_hash=snapshot)

    def ref(name):
        return dict(snapshot=pin, layer_id="base", relative_path=name, raw_sha256=check.sha(images[name]))

    layer, = document["source"]["layers"]
    first, = [e for e in document["source"]["entries"] if e["relative_path"] == probe.CALLEE]
    cursor = dict(version=2, **pin, limit=1, filters=dict(query="", kind="module", layer=None),
                  last=[layer["ordinal"], probe.CALLEE])
    entry = dict(ref=ref(probe.CALLEE), size_bytes=len(images[probe.CALLEE]),
                 encoding=first["encoding"], identity_status="unresolved")
    page = dict(entries=[entry], next_cursor=base64.urlsafe_b64encode(check.canonical(cursor)).decode("ascii"))
    raw = images[probe.CALLER]
    read = dict(ref=ref(probe.CALLER), raw_sha256=check.sha(raw), size_bytes=len(raw), encoding="base64",
                data=base64.b64encode(raw).decode("ascii"))
    yield ["source-list", "--kind", "module", "--limit", "1"], page
    yield ["source-read", "--layer", "base", "--path", probe.CALLER, "--base64"], read


def request(check, cwd, interpreter, arguments, expected, *, timed=False):
    timer = [TIME, "-f", "rss_kib=%M"] if timed else []
    command = [*timer, *interpreter, "-m", "rentgen_core", *arguments]
    start = perf_counter_ns()
    code, raw, err = check.run(command, cwd=cwd, stdout_limit=65536, stderr_limit=1024)
    elapsed = perf_counter_ns() - start
    require(code == 0 and elapsed > 0, "Installed CLI request failed")
    reply = json.loads(raw)
    request_id = UUID(reply["request_id"])
    require(request_id.version == 4 and str(request_id) == reply["request_id"]
            and set(reply) == {"result", "request_id"}
            and raw == json.dumps(reply, allow_nan=False).encode("ascii") + b"\n"
            and check.canonical(reply["result"]) == check.canonical(expected),
            "Installed CLI result differs from the retained fixture")
    if timed:
        rss = re.fullmatch(rb"rss_kib=([1-9][0-9]{0,14})\n", err)
        require(rss, "Missing peak RSS or unexpected CLI diagnostics")
        return elapsed, int(rss[1])
    require(not err, "Unexpected CLI diagnostics")


def measure(check, watch, cwd, interpreters, files, snapshot, arguments, expected):
    # Observe full open/access/close sequences on all 16 files, then close
    # the queue before timing. Each sample starts a fresh CLI process.
    cycles = []
    with watch._watch_cycles(files) as count:
        for side, passes in (("A", 2), ("B", 1)):
            count()
            request(check, cwd, interpreters[side], arguments, expected)
            cycles.append(count(snapshot, passes))
    samples = []
    for order in ORDER:
        pair = {side: request(check, cwd, interpreters[side], arguments, expected, timed=True) for side in order}
        samples.append([*pair["A"], *pair["B"]])
    return dict(snapshot=snapshot, command=arguments[0], result_sha256=check.sha(check.canonical(expected)),
                cycles=cycles, samples=samples, medians=[median(column) for column in zip(*samples)],
                paired=dict(wall_ns=median(b - a for a, _, b, _ in samples),
                            peak_rss_kib=median(b - a for _, a, _, b in samples)))


def compare(source, control, before, after, cwd):
    check = helper(source, "verify_linux_capture_delivery")
    probe = helper(source, "owned_linux_sdk_probe")
    watch = helper(source, "installed_source_queries")
    check.host()
    capture_raw = check.read_regular(OUTPUT / "installed-linux-capture/acceptance.json", 2 * 1024**2)
    queries_raw = check.read_regular(OUTPUT / "installed-source-queries.json", 2 * 1024**2)
    capture, observed = json.loads(capture_raw), json.loads(queries_raw)
    digest = capture["wheel"]["sha256"]
    old, control_tree, a, old_inventory = checked_wheel(check, control, CONTROL, before, CONTROL_WHEEL)
    new, tree, b, new_inventory = checked_wheel(check, ROOT, source, after, digest)
    require(control_tree == CONTROL_TREE and old_inventory != new_inventory
            and capture["version"] == VERSION and capture["wheel"]["product_source_inventory_sha256"] == new_inventory
            and all(receipt["schema"] == 1 and receipt["source_commit"] == source and receipt["source_tree"] == tree
                    for receipt in (capture, observed))
            and observed["wheel_sha256"] == digest and observed["source_absent"] is True
            and observed["head_unchanged"] is True and observed["scanner_enabled_during_reads"] is False,
            "Mismatched installed delivery receipts")
    previous = observed["source_cycles"]
    snapshots = previous["plain_by_snapshot"]["snapshots"]
    require(previous["files_per_snapshot"] == 8 and previous["method"] == "linux-inotify"
            and snapshots == [observed["observations"][i]["snapshot"] for i in (0, 3)]
            and previous["plain_by_snapshot"]["allowed"]["cli"] == dict(list=[1, 1], read=[1, 1]),
            "Unverified SDK snapshot pair")
    project, images, documents, files = fixture(check, probe, watch, snapshots)
    selected = ["--registry", REGISTRY, "--identity-profile", PROFILE, "--project", project]
    head = dict(project_id=project, revision=2, source_revision=1,
                snapshot=dict(project_id=project, snapshot_id=snapshots[1], manifest_hash=snapshots[1]))
    interpreters = {"A": install(check, cwd / "A", a), "B": install(check, cwd / "B", b)}
    timer_hash = check.sha(check.read_regular(TIME, 2 * 1024**2))

    def unchanged():
        require(registration(watch) == project, "SDK registration changed")
        for side, inputs in (("A", old), ("B", new)):
            audit(check, interpreters[side], inputs)
            request(check, cwd, interpreters[side], ["project-head", *selected], head)
        require(not os.path.lexists(WORK / "source") and check.sha(check.read_regular(TIME, 2 * 1024**2)) == timer_hash,
                "Live source returned or timer changed")

    unchanged()
    cases = []
    for snapshot in snapshots:
        for command, expected in queries(check, probe, project, snapshot, documents[snapshot], images[snapshot]):
            arguments = [*command, *selected, "--snapshot", snapshot]
            cases.append(measure(check, watch, cwd, interpreters, files, snapshot, arguments, expected))
    unchanged()
    require(fixture(check, probe, watch, snapshots)[3] == files, "Retained fixture changed")
    return dict(schema="plain-source-cost-v1", scope="installed-linux-cli-no-module",
                source_commit=source, source_tree=tree, control_commit=CONTROL, control_tree=control_tree,
                run=os.environ["GITHUB_RUN_ID"] + "/" + os.environ["GITHUB_RUN_ATTEMPT"],
                platform="linux-x86_64", python=platform.python_version(), version=VERSION,
                before_sha256=check.sha(a), after_sha256=check.sha(b), before_inventory_sha256=old_inventory,
                after_inventory_sha256=new_inventory, capture_sha256=check.sha(capture_raw),
                queries_sha256=check.sha(queries_raw), verifier_sha256=check.sha(committed(source, Path(__file__).name)),
                timer_sha256=timer_hash, pairs=len(ORDER), order=ORDER, files_per_snapshot=8,
                snapshots=snapshots, cases=cases,
                method=dict(cycles="linux-inotify during one untimed warmup per side",
                            wall_ns="perf_counter_ns around GNU time, fresh isolated CLI and both output pipes",
                            peak_rss_kib="GNU time %M for the CLI process",
                            columns=["A_wall_ns", "A_peak_rss_kib", "B_wall_ns", "B_peak_rss_kib"],
                            paired="median of within-pair B minus A", bytecode_cache=False))


def main():
    source, control, before, after = sys.argv[1:]
    require(sys.flags.isolated and sys.dont_write_bytecode and platform.python_implementation() == "CPython"
            and platform.python_version() == "3.11.15" and source == os.environ["GITHUB_SHA"]
            and re.fullmatch("[0-9a-f]{40}", source) and source != CONTROL, "Unexpected CI runtime or commit")
    temporary = Path(os.environ["RUNNER_TEMP"]).resolve(strict=True)
    require(Path(control) == OUTPUT / "plain-reference" and Path(before) == temporary / "plain-control" / WHEEL
            and Path(after) == ROOT / "dist" / WHEEL, "Unexpected comparison inputs")
    os.umask(0o077)
    with TemporaryDirectory(prefix="plain-source-", dir=temporary) as directory:
        os.environ.update(HOME=directory, TMPDIR=directory, XDG_CACHE_HOME=directory, LC_ALL="C",
                          GIT_OPTIONAL_LOCKS="0", GIT_NO_REPLACE_OBJECTS="1", GIT_NO_LAZY_FETCH="1")
        receipt = compare(source, Path(control), Path(before), Path(after), Path(directory))
    print(json.dumps(receipt, separators=(",", ":"), sort_keys=True, allow_nan=False))


if __name__ == "__main__":
    main()
