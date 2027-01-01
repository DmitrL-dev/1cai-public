"""Match the installed Companion's 30 ordered reads to independent Windows Jobs.

Only the timings cover the Extension Host. For peak memory we replay exactly
the same CLI requests in clean Jobs, after the editor has exited. The private
observer never supplies an executable, a file name or arguments to replay.
"""
import base64
from contextlib import contextmanager
from hashlib import sha256
import json
from pathlib import Path
import re
import runpy
import sys


HERE = Path(__file__).resolve().parent
CALLER = "CommonModules/Caller/Ext/Module.bsl"
CALLEE = "CommonModules/Callee/Ext/Module.bsl"
FILES = 1024
SELECTED = [f"Templates/T{i:04}.xml" for i in range(992, -1, -32)]
PAYLOAD = 32 * 8205


def check(test):
    if not test:
        raise RuntimeError("Unexpected installed Companion batch observation")


def sha(data):
    return sha256(data).hexdigest()


def compact(value):
    return json.dumps(value, ensure_ascii=False, allow_nan=False, separators=(",", ":"))


def load(path, limit=65536):
    check(not path.is_symlink() and path.is_file() and path.stat().st_size <= limit and path.stat().st_nlink == 1)
    return json.loads(path.read_bytes())


def save(path, value):
    with path.open("xb") as stream:
        stream.write(compact(value).encode())


def fixture():
    # Same corpus as the installed SDK experiment, generated independently.
    files = {CALLER: b"Procedure Caller() Export\nValue = Callee.Target();\nEndProcedure\n",
             CALLEE: b"Function Target() Export\nReturn 1;\nEndFunction\n",
             "fixture.bin": b"\x00\xff", "data.xml": b"<OwnedFixture/>"}
    for i in range(1020):
        files[f"Templates/T{i:04}.xml"] = f"<text>{i:04}".encode() + b"x" * 8188 + b"</text>"
    return files


def payload_hash(images):
    content = b"".join(images[name] for name in SELECTED)
    check(len(content) == PAYLOAD)
    return sha(content)


def inspect(folder, state, images, cli):
    profile = state["profile"]
    registry = folder / "registry.sqlite3"
    cache = folder / "cache"
    check(profile["registry"] == str(registry) and profile["semantic"]["cache"] == str(cache))
    head = cli(registry, profile["project_id"], "project-head")
    snapshot = head["snapshot"]
    check(head == state["head"] and not (folder / "source").exists() and
          snapshot["project_id"] == profile["project_id"] and (folder / "detached").is_dir())
    manifest, = (folder / "state/generations").glob("*/manifest.json")
    check(manifest.stat().st_size <= 4 * 1024**2)
    raw = manifest.read_bytes()
    check(sha(raw) == snapshot["snapshot_id"] == snapshot["manifest_hash"])
    entries = json.loads(raw)["source"]["entries"]
    check(len(entries) == len(images) == FILES and
          sorted((r["layer_id"], r["relative_path"], r["raw_sha256"]) for r in entries)
          == sorted(("base", name, sha(raw)) for name, raw in images.items()))
    index, = cache.glob("*.rgs")
    check(index.is_file() and not index.is_symlink() and index.stat().st_size > 0)
    return sha(index.read_bytes())


def prepare(folder, primary, scanner, cli):
    folder.mkdir()
    registry = folder / "registry.sqlite3"
    source = folder / "source"
    cache = folder / "cache"
    cache.mkdir()
    images = fixture()
    for name, raw in images.items():
        target = source / name
        target.parent.mkdir(parents=True, exist_ok=True)
        with target.open("xb") as f:
            f.write(raw)
    cli(registry, None, "registry-init")
    project = cli(registry, None, "project-register", "--source-root", source, "--state-root", folder / "state",
                  "--name", "Companion batch fixture")["project_id"]
    check(project != primary["project_id"] and Path(primary["python"]) == Path(sys.executable))
    cli(registry, project, "capture", "--scanner", scanner)
    head = cli(registry, project, "project-head")
    source.rename(folder / "detached")
    pin = primary["semantic"]
    semantic = dict(module=pin["module"], sha256=pin["sha256"], cache=str(cache), source_batch=True)
    profile = dict(schema=1, python=primary["python"], registry=str(registry), project_id=project,
                   core_version=primary["core_version"], semantic=semantic)
    cold = cli(registry, project, "semantic-query", "--snapshot", head["snapshot"]["snapshot_id"],
               "--semantic-module", pin["module"], "--semantic-sha256", pin["sha256"],
               "--semantic-cache", cache, "--query", "references", "--path", "base/" + CALLEE,
               "--name", "Target")["semantic"]
    site, = cold["rows"]
    check((cold["scanned"], cold["reused"]) == (2, 0) and site["line"] == 2 and
          site["path"] == "base/" + CALLER and site["sha256"] == sha(images[CALLER]) and
          site["binding"]["sha256"] == sha(images[CALLEE]))
    state = dict(profile=profile, head=head, caller_sha256=site["sha256"], callee_sha256=site["binding"]["sha256"])
    state["cache_sha256"] = inspect(folder, state, images, cli)
    save(folder / "inputs.json", state)


def requests(state, images, kind):
    config = state["profile"]
    snapshot = state["head"]["snapshot"]
    project = config["project_id"]
    snap = snapshot["snapshot_id"]
    registry = config["registry"]
    scope = sha(f"semantic-v1\0{registry}\0{project}".encode())
    # Field order here follows sourceRef() in the installed client.
    normalized = dict(project_id=project, snapshot_id=snap, manifest_hash=snap)
    check(snapshot == normalized)
    width = {"single": 32, "split": 8}[kind]
    for first in range(0, len(SELECTED), width):
        refs, sources = [], []
        for name in SELECTED[first:first + width]:
            data = images[name]
            ref = dict(snapshot=normalized, layer_id="base", relative_path=name, raw_sha256=sha(data))
            refs.append(ref)
            sources.append(dict(ref=ref, raw_sha256=sha(data), size_bytes=len(data),
                                encoding="base64", data=base64.b64encode(data).decode("ascii")))
        args = [config["python"], "-I", "-m", "rentgen_core", "source-batch", "--registry", registry,
                "--project", project, "--snapshot", snap, "--semantic-module", config["semantic"]["module"],
                "--semantic-sha256", config["semantic"]["sha256"], "--refs=" + compact(refs)]
        result = dict(source_batch=dict(scope=scope, snapshot=snap, sources=sources,
                                        total_bytes=sum(r["size_bytes"] for r in sources)))
        yield args, result


def sequence():
    for trial in range(1, 7):
        for kind in (("split", "single") if trial % 2 else ("single", "split")):
            yield trial, kind


def positive(n):
    return type(n) is int and 0 < n < 2**53


def checked_samples(samples, state, images):
    check(type(samples) is list and len(samples) == 12)
    for sample, (trial, kind) in zip(samples, sequence(), strict=True):
        check(set(sample) == {"trial", "kind", "requests"} and type(sample["trial"]) is int and
              sample["trial"] == trial and sample["kind"] == kind)
        calls = sample["requests"]
        check(type(calls) is list and len(calls) == (4 if kind == "split" else 1))
        for call, (args, expected) in zip(calls, requests(state, images, kind), strict=True):
            check(set(call) == {"ns", "arguments_sha256"} and positive(call["ns"]) and
                  call["arguments_sha256"] == sha(compact(args).encode()))
            yield call, args, expected


def checked_observation(observed, state, images, pid):
    check(positive(pid) and observed.keys() == {"schema", "pid", "snapshot", "payload_sha256", "stale_last",
                                               "recovered", "warm_reads", "samples"})
    check(observed["schema"] == 1 and type(observed["schema"]) is int and
          positive(observed["pid"]) and observed["pid"] == pid and
          observed["snapshot"] == state["head"]["snapshot"]["snapshot_id"] and
          observed["payload_sha256"] == payload_hash(images) and observed["stale_last"] is True and
          observed["recovered"] is True and type(observed["warm_reads"]) is int and observed["warm_reads"] == 2)
    with stage(43):
        check(sum(1 for _ in checked_samples(observed["samples"], state, images)) == 30)


# The supervisor may log a fixed stage name. Keep all exceptions, commands,
# local paths and raw replies in its private log.
REPLAY_STAGES = {
    41: "prepared inputs",
    42: "extension observation",
    43: "reconstructed arguments",
    44: "index before replay",
    45: "Job launch and drain",
    46: "Job accounting",
    47: "CLI response",
    48: "index after replay",
    49: "save measurements",
}


class ReplayFailure(RuntimeError):
    pass


@contextmanager
def stage(number):
    try:
        yield
    except ReplayFailure:
        raise
    except Exception as error:
        raise ReplayFailure(number) from error


def valid_job(item):
    # JobObjectBasicAccountingInformation.TotalProcesses is cumulative
    # (DWORD). A single CLI launch can account for several processes.
    return (type(item) is dict and set(item) == {"peak_job_bytes", "processes"} and
            positive(item["peak_job_bytes"]) and positive(item["processes"]) and item["processes"] < 2**32)


def checked_job(row, expected):
    with stage(46):
        check(set(row) == {"elapsed_us", "peak_job_bytes", "processes", "payload"} and positive(row["elapsed_us"]))
        job = dict(peak_job_bytes=row["peak_job_bytes"], processes=row["processes"])
        check(valid_job(job))
    with stage(47):
        envelope = row["payload"]
        check(envelope.keys() == {"request_id", "result"} and
              re.fullmatch("[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}", envelope["request_id"]) and
              envelope["result"] == expected)
    return job


def collect(folder, expected_sha, pid, cli, measure):
    # Never trust private process arguments from the observer. The preparation
    # hash comes from the supervisor before starting any editor.
    with stage(41):
        path = folder / "inputs.json"
        state = load(path)
        check(sha(compact(state).encode()) == expected_sha == sha(path.read_bytes()))
        images = fixture()
    with stage(42):
        observed = load(folder / "observed.json")
        checked_observation(observed, state, images, pid)
    with stage(44):
        check(inspect(folder, state, images, cli) == state["cache_sha256"])
    jobs = []
    with stage(43):
        for _, args, expected in checked_samples(observed["samples"], state, images):
            check(Path(args[0]) == Path(sys.executable))
            with stage(45):
                row = measure(args)
            jobs.append(checked_job(row, expected))
    with stage(48):
        check(inspect(folder, state, images, cli) == state["cache_sha256"])
    with stage(49):
        save(folder / "jobs.json", jobs)


def report(folder, expected_sha, pid):
    state = load(folder / "inputs.json")
    check(sha(compact(state).encode()) == expected_sha)
    images = fixture()
    observed = load(folder / "observed.json")
    checked_observation(observed, state, images, pid)
    replay = load(folder / "jobs.json")
    check(type(replay) is list and len(replay) == 30 and all(valid_job(v) for v in replay))
    offset, samples = 0, []
    for sample in observed["samples"]:
        request_ns = [v["ns"] for v in sample["requests"]]
        jobs = replay[offset:offset + len(request_ns)]
        peaks = [v["peak_job_bytes"] for v in jobs]
        processes = [v["processes"] for v in jobs]
        offset += len(jobs)
        samples.append(dict(trial=sample["trial"], kind=sample["kind"], requests_ns=request_ns,
                            ns=sum(request_ns), replay_peaks=peaks, peak_job_bytes=max(peaks),
                            replay_processes=processes, total_processes=sum(processes)))
    inventory = sorted(("base", name, sha(raw)) for name, raw in images.items())
    return dict(schema=2, scope="installed-windows-companion-batch", timer="extension-host-sourceBatch-hrtime-ns",
                inputs_sha256=sha(compact(inventory).encode()),
                memory="separate-cli-replay-peak-job-bytes", files=FILES, selected=len(SELECTED), payload_bytes=PAYLOAD,
                payload_sha256=payload_hash(images), snapshot=observed["snapshot"], warm_reads=2,
                stale_last="SOURCE_REF_MISMATCH", recovered=True, index_bytes_unchanged=True, detached=True,
                head_unchanged=True, requests=30, replayed=30, samples=samples, human_ui=False, release_authority=False)


def main():
    import rentgen_core

    action, *args = sys.argv[1:]
    runtime = Path(sys.executable).parent
    root = runtime.parent
    check(sys.platform == "win32" and sys.version_info[:2] == (3, 11) and sys.flags.isolated and
          sys.dont_write_bytecode and runtime.name == "python" and re.fullmatch("rg-editor-[0-9a-f]{12}", root.name) and
          Path(rentgen_core.__file__).resolve().is_relative_to(runtime / "Lib/site-packages"))
    folder = root / "batch-inventory"
    cli = runpy.run_path(str(HERE / "fixture.py"))["cli"]
    if action == "prepare":
        scanner, = args
        prepare(folder, load(root / "profile/profile.json"), Path(scanner).resolve(strict=True), cli)
    else:
        check(action == "collect")
        expected, pid = args
        measure = runpy.run_path(str(HERE / "semantic_probe.py"))["measure"]
        collect(folder, expected, int(pid), cli, measure)


if __name__ == "__main__":
    try:
        main()
    except ReplayFailure as failure:
        import traceback

        traceback.print_exc()
        raise SystemExit(failure.args[0]) from None
