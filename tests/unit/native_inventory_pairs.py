"""Compare native batch inventory strategies in separate POSIX processes."""
from hashlib import sha256
from pathlib import Path
import shutil
import sys
from tempfile import TemporaryDirectory
from time import perf_counter_ns
from types import SimpleNamespace


COUNT = 100_000
PROJECT = "11111111-1111-4111-8111-111111111111"
SNAPSHOT = sha256(b"synthetic batch inventory, not a published capture").hexdigest()
REGISTRY = "/synthetic/inventory"


def _synthetic(snapshot):
    """32 out-of-order selections including both ends of a typed inventory."""
    indices = [i * (COUNT - 1) // 31 for i in reversed(range(32))]
    return SimpleNamespace(snapshot=snapshot, contents={
        f"Templates/T{i:06}.bin": i.to_bytes(3, "big") for i in indices})


def _memory_child():
    """Measure only the native boundary in memory, separately from the real CLI."""
    sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
    from rentgen_core.context import SnapshotRef
    from rentgen_core.local import _semantic_module
    from rentgen_core.sources import SourceEntry, SourceRef

    path, digest, refs, request_id = sys.argv[1:]
    module = _semantic_module(Path(path), digest)
    snapshot = SnapshotRef(PROJECT, SNAPSHOT, SNAPSHOT)
    synthetic = _synthetic(snapshot)

    def entry(i):
        key = f"Templates/T{i:06}.bin"
        value = i.to_bytes(3, "big")
        return SourceEntry(SourceRef(snapshot, "base", key, sha256(value).hexdigest()), len(value), None)

    inventory = tuple(entry(i) for i in range(COUNT))
    events = []

    def read(ref):
        index = int(ref.relative_path.removesuffix(".bin").removeprefix("Templates/T"))
        assert inventory[index].ref is ref
        events.append(ref.relative_path)
        return synthetic.contents[ref.relative_path]

    def rows():
        events.append("inventory")
        return inventory

    session = SimpleNamespace(entries=rows, read_source=read, checkpoint=lambda: events.append("checkpoint"))
    hooks = (lambda: events.append("exit"), lambda: events.append("authorize"), lambda: False)
    start = perf_counter_ns()
    raw = module.sources(REGISTRY, (PROJECT, SNAPSHOT), refs, (False, request_id), session, hooks)
    elapsed = perf_counter_ns() - start
    assert events == ["authorize", "inventory", *synthetic.contents, "checkpoint", "exit", "authorize"]
    sys.stdout.buffer.write(elapsed.to_bytes(8, "big") + raw)


def _pairs(directory, generation, registry, paths, builds, *, memory, diagnostic=False, opening_clock=None):
    from native_frame_pairs import FRAME_LIMIT, REQUEST_ID, _check_module, _launcher, _peak
    from native_frame_width import _phases, _request
    from scripts.verification.verify_linux_capture_delivery import run

    timer = ["-l"] if sys.platform == "darwin" else ["-f", "rss_kib=%M"]
    snapshot = generation.snapshot
    scope = sha256(f"semantic-v1\0{registry}\0{snapshot.project_id}".encode()).hexdigest()
    payload = b"".join(generation.contents[p] for p in paths)
    assert len(paths) == len(set(paths)) == 32
    refs, expected = _request(generation, paths, scope, payload, REQUEST_ID)
    assert len(expected) <= FRAME_LIMIT
    module = directory / "_rentgen_semantic.so"
    assert sum((memory, diagnostic, opening_clock is not None)) <= 1
    interpreter = [sys.executable, "-I", "-B", "-X", "utf8"]
    marks = directory / "inventory-phases.json"
    if opening_clock is not None:
        from native_path_pairs import _parts

        root = Path(__file__).resolve().parents[2]
        common = [*interpreter, "-c", opening_clock, root, marks, "opening"]
    elif diagnostic:
        common = [*interpreter, Path(__file__).with_name("native_frame_width.py").resolve(), marks]
    else:
        common = ["/usr/bin/time", *timer, *interpreter]
    if memory:
        common.extend([Path(__file__).resolve(), module])
        tail = [refs, REQUEST_ID]
    else:
        common.extend([_launcher(directory), "source-batch", "--registry", registry,
                       "--project", snapshot.project_id, "--snapshot", snapshot.snapshot_id,
                       "--semantic-module", module, "--semantic-sha256"])
        tail = ["--refs", refs]
    rows = []
    for trial in range(1, 7):
        order = ("before", "after") if trial % 2 else ("after", "before")
        for name in order:
            path, digest = builds[name]
            with module.open("xb") as out, path.open("rb") as source:
                shutil.copyfileobj(source, out)
            _check_module(module, digest)
            command = [*common, digest, *tail]
            start = perf_counter_ns()
            code, raw, stderr = run(command, cwd=directory, timeout=240, stdout_limit=FRAME_LIMIT + 8)
            elapsed = perf_counter_ns() - start
            _check_module(module, digest)
            module.unlink()
            if code:
                raise AssertionError(f"Batch inventory trial {trial}, {name}, memory={memory} failed ({code})")
            row = dict(name=name, trial=trial, ns=elapsed)
            if opening_clock is not None:
                assert not stderr
                row.update(_parts(marks, len(generation.contents), elapsed))
                marks.unlink()
            elif diagnostic:
                assert not stderr
                row.update(_phases(marks, len(paths), len(raw), elapsed,
                                   raw_bytes=len(payload), launched=start))
                marks.unlink()
            else:
                row["rss_bytes"] = _peak(stderr)
            if memory:
                row["native_ns"] = int.from_bytes(raw[:8], "big")
                assert 0 < row["native_ns"] < elapsed
                raw = raw[8:]
            assert raw == expected and elapsed > 0
            rows.append(dict(row, frame_sha256=sha256(raw).hexdigest()))
    return dict(snapshot=snapshot.snapshot_id, files=COUNT if memory else len(generation.contents),
                selected=len(paths), raw_bytes=len(payload), raw_sha256=sha256(payload).hexdigest(),
                frame_bytes=len(expected), frame_sha256=sha256(expected).hexdigest(), samples=rows)


def _grouped_requests(directory, generation, registry, paths, build, cli):
    """Same module, references and order. Each group starts a fresh CLI."""
    from native_frame_pairs import FRAME_LIMIT, REQUEST_ID, _check_module, _launcher, _peak
    from native_frame_width import _request
    from scripts.verification.verify_linux_capture_delivery import run

    source, digest = build
    snapshot = generation.snapshot
    scope = sha256(f"semantic-v1\0{registry}\0{snapshot.project_id}".encode()).hexdigest()
    assert len(paths) == len(set(paths)) == 32
    frames, requests = {}, {}
    for name, width in (("single", 32), ("split", 8)):
        frames[name], requests[name] = [], []
        groups = [paths[i:i + width] for i in range(0, len(paths), width)]
        assert [p for group in groups for p in group] == paths
        for group in groups:
            payload = b"".join(generation.contents[p] for p in group)
            refs, expected = _request(generation, group, scope, payload, REQUEST_ID)
            assert len(expected) <= FRAME_LIMIT
            requests[name].append((refs, expected))
            frames[name].append(dict(selected=len(group), raw_bytes=len(payload), frame_bytes=len(expected),
                                     frame_sha256=sha256(expected).hexdigest()))
    assert frames["single"][0] == {k: cli[k] for k in frames["single"][0]}
    assert sum(row["raw_bytes"] for row in frames["split"]) == cli["raw_bytes"]
    assert len({row["frame_sha256"] for row in frames["split"]}) == 4

    timer = ["-l"] if sys.platform == "darwin" else ["-f", "rss_kib=%M"]
    module = directory / "_rentgen_semantic.so"
    with module.open("xb") as out, source.open("rb") as src:
        shutil.copyfileobj(src, out)
    common = ["/usr/bin/time", *timer, sys.executable, "-I", "-B", "-X", "utf8", _launcher(directory),
              "source-batch", "--registry", registry, "--project", snapshot.project_id,
              "--snapshot", snapshot.snapshot_id, "--semantic-module", module, "--semantic-sha256", digest]
    rows = []
    for trial in range(1, 7):
        order = ("split", "single") if trial % 2 else ("single", "split")
        for name in order:
            processes = []
            for refs, expected in requests[name]:
                _check_module(module, digest)
                command = [*common, "--refs", refs]
                start = perf_counter_ns()
                code, raw, stderr = run(command, cwd=directory, timeout=240, stdout_limit=FRAME_LIMIT)
                elapsed = perf_counter_ns() - start
                _check_module(module, digest)
                assert code == 0 and raw == expected and elapsed > 0, (trial, name, len(processes), code)
                processes.append(dict(ns=elapsed, rss_bytes=_peak(stderr), frame_sha256=sha256(raw).hexdigest()))
            # Processes run sequentially. Add elapsed times, never their peaks.
            rows.append(dict(trial=trial, name=name, processes=processes,
                             ns=sum(p["ns"] for p in processes), rss_bytes=max(p["rss_bytes"] for p in processes)))
    module.unlink()
    return dict(module_sha256=digest, scope=scope, frames=frames, samples=rows)


def numbered_inputs():
    """Construct the same 1,024 inputs independently of either installed client."""
    data = {"CommonModules/Caller/Ext/Module.bsl": b"Procedure Caller() Export\nValue = Callee.Target();\nEndProcedure\n",
            "CommonModules/Callee/Ext/Module.bsl": b"Function Target() Export\nReturn 1;\nEndFunction\n",
            "fixture.bin": b"\x00\xff", "data.xml": b"<OwnedFixture/>"}
    data.update({f"Templates/T{i:04}.xml": f"<text>{i:04}".encode() + b"x" * 8188 + b"</text>"
                 for i in range(1020)})
    return data


def ordered_inventory(directory, monkeypatch, make_generation, digest):
    """Repeat the grouping comparison with the numbered payload used by the SDK and editor."""
    import json
    from native_frame_pairs import REQUEST_ID, _check_module
    from native_frame_width import _request
    from test_semantic_core import owned_installation

    directory.mkdir(mode=0o700)
    data = numbered_inputs()
    generation, runtime, (module, actual, _) = owned_installation(directory, monkeypatch, make_generation, data)
    snapshot, registry = generation.snapshot, runtime.registry_path
    assert actual == digest and len(data) == 1024 and generation.contents == data
    sources = [("base", name, sha256(raw).hexdigest()) for name, raw in sorted(data.items())]
    inputs_sha256 = sha256(json.dumps(sources, separators=(",", ":")).encode()).hexdigest()
    assert inputs_sha256 == "49a6d86a2379c4546eb813a2156c9d17edeb98bdd79b47fe06c34e43416928b9"
    _check_module(module, digest)
    head = runtime.head(generation.principal, snapshot.project_id)
    paths = [f"Templates/T{i:04}.xml" for i in range(992, -1, -32)]
    inputs = [generation.contents[p] for p in paths]
    assert len(set(inputs)) == 32
    payload = b"".join(inputs)
    fingerprint = sha256(payload).hexdigest()
    assert fingerprint == "193c1ce6bb43d5fddf3435f2b7b24106702d57f1515905e78d759bf98bdf3020"
    scope = sha256(f"semantic-v1\0{registry}\0{snapshot.project_id}".encode()).hexdigest()
    _, frame = _request(generation, paths, scope, payload, REQUEST_ID)
    result = dict(schema=1, snapshot=snapshot.snapshot_id, files=len(generation.contents), inputs_sha256=inputs_sha256,
                  selected=len(paths), raw_bytes=len(payload), raw_sha256=fingerprint,
                  frame_bytes=len(frame), frame_sha256=sha256(frame).hexdigest())
    with TemporaryDirectory(dir=directory) as scratch:
        result["grouped"] = _grouped_requests(Path(scratch).resolve(strict=True), generation, registry,
                                              paths, (module, digest), result)
    _check_module(module, digest)
    assert runtime.head(generation.principal, snapshot.project_id) == head
    return result


def inventory_pairs(tmp_path, generation, runtime, control, before, after, *, clock):
    from native_frame_pairs import _check_module
    from rentgen_core.context import SnapshotRef

    builds = dict(before=before, after=after)
    assert before[1] != after[1] and len(generation.contents) == 1024
    for path, digest in builds.values():
        _check_module(path, digest)
    head = runtime.head(generation.principal, generation.snapshot.project_id)
    paths = [f"Templates/T{i * 32:04}.xml" for i in reversed(range(32))]
    memory = _synthetic(SnapshotRef(PROJECT, SNAPSHOT, SNAPSHOT))
    with TemporaryDirectory(dir=tmp_path) as scratch:
        root = Path(scratch).resolve(strict=True)
        cli = _pairs(root, generation, runtime.registry_path, paths, builds, memory=False)
        table = _pairs(root, memory, REGISTRY, list(memory.contents), builds, memory=True)
        # Finish all untouched measurements first. A separate process reports
        # session start/end, all 32 reads, and the write of the same CLI frame.
        expected = {k: v for k, v in cli.items() if k != "samples"}
        for field, mode in (("phases", dict(diagnostic=True)), ("opening", dict(opening_clock=clock))):
            observed = _pairs(root, generation, runtime.registry_path, paths, builds, memory=False, **mode)
            details = observed.pop("samples")
            assert observed == expected
            cli[field] = details

        # A second observer measures only the synchronous entry tree. Its
        # timings must not be subtracted from the other CLI processes.
        counts = []
        assert sys.platform in ("linux", "darwin")
        labels = {"chain", "checkpoint", "copy", "directory", "graph", "inventory",
                  "manifest", "permissions", "prepare", "private"}
        if sys.platform == "darwin":
            labels.add("host_acl")
        for record in cli["opening"]:
            parts = record["parts"]
            assert set(parts) == labels
            calls = {k: v["calls"] for k, v in parts.items()}
            assert calls["copy"] == 1028
            assert 2 * calls["copy"] <= calls["private"] <= calls["chain"] <= calls["directory"]
            assert calls["permissions"] >= 3 * calls["checkpoint"]
            if sys.platform == "darwin":
                assert calls["host_acl"] >= calls["private"]
            counts.append(calls)
        assert counts == [counts[0]] * 12

        # Run after the existing measurements, without either observer.
        grouped = _grouped_requests(root, generation, runtime.registry_path, paths, after, cli)
    for path, digest in builds.values():
        _check_module(path, digest)
    assert runtime.head(generation.principal, generation.snapshot.project_id) == head
    observer = Path(__file__).with_name("native_frame_width.py")
    timer = Path(__file__).with_name("test_native_snapshot_cost.py")
    reader = Path(__file__).with_name("native_path_pairs.py")
    return dict(schema=5, grouped=grouped, opening_platform=sys.platform, control=control, before=before[1], after=after[1],
                opening_observer_sha256=sha256(timer.read_bytes()).hexdigest(),
                opening_reader_sha256=sha256(reader.read_bytes()).hexdigest(),
                observer_sha256=sha256(observer.read_bytes()).hexdigest(),
                cli=cli, synthetic_inventory=table, verifier_sha256=sha256(Path(__file__).read_bytes()).hexdigest())


if __name__ == "__main__":
    _memory_child()
