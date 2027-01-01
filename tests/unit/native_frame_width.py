"""One retained snapshot and one current CLI, varying only the source-batch selection."""
from base64 import b64encode
from dataclasses import asdict
from hashlib import sha256
import json
from pathlib import Path
import runpy
import sys
from time import perf_counter_ns


WIDTHS = (2, 8, 32)
RAW_BYTES = 1024**2


def _diagnostic_child():
    """Observe real calls in separate processes, writing marks only after CLI output."""
    sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
    from rentgen_core import cli
    from rentgen_core._posix_snapshot_session import _PosixSnapshotSession as Session

    marks, sys.argv = Path(sys.argv[1]), sys.argv[2:]
    events = []

    def observe(owner, name):
        method = getattr(owner, name)

        def timed(*args, **kwargs):
            start = perf_counter_ns()
            result = method(*args, **kwargs)
            end = perf_counter_ns()
            size = len(result) if name == "read_source" else len(args[0]) if name == "_write_diff_output" else 0
            events.append((name, start, end, size))
            return result

        setattr(owner, name, timed)

    for name in ("__enter__", "read_source", "__exit__"):
        observe(Session, name)
    observe(cli, "_write_diff_output")
    try:
        runpy.run_path(sys.argv[0], run_name="__main__")
    finally:
        with marks.open("x", encoding="ascii") as stream:
            json.dump(events, stream)


def _phases(marks, width, frame_bytes, elapsed, *, raw_bytes=RAW_BYTES, launched=None):
    events = json.loads(marks.read_bytes())
    assert [row[0] for row in events] == ["__enter__", *(["read_source"] * width), "__exit__", "_write_diff_output"]
    assert all(start < end for _, start, end, _ in events)
    assert all(left[2] <= right[1] for left, right in zip(events, events[1:]))
    (_, start, entered, _), *reads, (_, closing, closed, _), (_, writing, written, size) = events
    assert written - start < elapsed and size == frame_bytes
    read_bytes = sum(row[3] for row in reads)
    read_ns = sum(row[2] - row[1] for row in reads)
    assert read_bytes == raw_bytes and 0 < read_ns < closing - entered
    outside = {}
    if launched is not None:
        # Parent and child use the same system-wide perf_counter_ns clock.
        # Include process creation/imports before the session and teardown after output.
        assert launched < start and written < launched + elapsed
        outside = dict(launch_ns=start-launched, finish_ns=launched+elapsed-written)
    # read_source returns retained buffers. Its time is included in active_ns.
    # Rust closes the session during frame construction, before the final access checks.
    return dict(enter_ns=entered-start, active_ns=closing-entered, read_ns=read_ns,
                read_calls=len(reads), read_bytes=read_bytes, exit_ns=closed-closing,
                post_close_ns=writing-closed, stdout_ns=written-writing, written_bytes=size, **outside)


def _partitions(data, payload):
    groups = {}
    for width in WIDTHS:
        paths = []
        # Only the final fragment needs Base64 padding at any width.
        step = 3 * (len(payload) // (3 * width))
        for part in range(width):
            # Disjoint, evenly spaced positions in the same 1,024-file inventory.
            index = (2 * (width - part) - 1) * (512 // width)
            stem = f"Templates/T{index:04}"
            del data[stem + ".xml"]
            path = stem + ".bin"
            end = (part + 1) * step if part + 1 < width else len(payload)
            data[path] = payload[part * step:end]
            paths.append(path)
        groups[width] = paths
    return groups


def _request(generation, paths, scope, payload, request_id):
    from rentgen_core.sources import SourceRef

    assert b"".join(generation.contents[p] for p in paths) == payload
    sources = []
    for path in paths:
        raw = generation.contents[path]
        digest = sha256(raw).hexdigest()
        ref = asdict(SourceRef(generation.snapshot, "base", path, digest))
        sources.append(dict(ref=ref, raw_sha256=digest, size_bytes=len(raw),
                            encoding="base64", data=b64encode(raw).decode("ascii")))
    assert sum(len(row["data"]) for row in sources) == len(b64encode(payload))
    refs = json.dumps([row["ref"] for row in sources], separators=(",", ":"))
    assert len(refs.encode("ascii")) <= 65536
    # Independently build every byte of the compact CLI envelope, including field order and LF.
    page = dict(scope=scope, snapshot=generation.snapshot.snapshot_id, total_bytes=len(payload), sources=sources)
    reply = dict(result=dict(source_batch=page), request_id=request_id)
    return refs, json.dumps(reply, separators=(",", ":")).encode("ascii") + b"\n"


def frame_width(directory, monkeypatch, make_generation, data, digest):
    from native_frame_pairs import FRAME_LIMIT, REQUEST_ID, _check_module, _launcher, _peak
    from scripts.verification.verify_linux_capture_delivery import run
    from test_semantic_core import owned_installation

    directory.mkdir(mode=0o700)
    payload = b"".join(f"{i:015x}\n".encode("ascii") for i in range(RAW_BYTES // 16))
    groups = _partitions(data, payload)
    g, runtime, (module, actual, _) = owned_installation(directory, monkeypatch, make_generation, data)
    assert actual == digest and len(g.contents) == 1024 and len(payload) == RAW_BYTES
    _check_module(module, digest)
    snapshot = g.snapshot
    head = runtime.head(g.principal, snapshot.project_id)
    scope = sha256(f"semantic-v1\0{runtime.registry_path}\0{snapshot.project_id}".encode()).hexdigest()
    requests = {width: _request(g, paths, scope, payload, REQUEST_ID) for width, paths in groups.items()}
    frames = {width: dict(frame_bytes=len(frame), frame_sha256=sha256(frame).hexdigest(),
                          refs_bytes=len(refs.encode("ascii"))) for width, (refs, frame) in requests.items()}
    timer = ["-l"] if sys.platform == "darwin" else ["-f", "rss_kib=%M"]
    cli = [_launcher(directory), "source-batch", "--registry", runtime.registry_path,
           "--project", snapshot.project_id, "--snapshot", snapshot.snapshot_id,
           "--semantic-module", module, "--semantic-sha256", digest, "--refs"]
    # Pair each rotation with its reverse. Both series cover all six orders.
    orders = []
    for i in range(len(WIDTHS)):
        order = WIDTHS[i:] + WIDTHS[:i]
        orders.extend((order, order[::-1]))
    samples, phases = [], []
    for diagnostic in (False, True):
        for trial, order in enumerate(orders, 1):
            for width in order:
                refs, expected = requests[width]
                marks = directory / f"marks-{trial}-{width}.json"
                command = [sys.executable, "-I", "-B", "-X", "utf8"]
                if diagnostic:
                    command.extend([Path(__file__).resolve(), marks])
                else:
                    command = ["/usr/bin/time", *timer, *command]
                command.extend([*cli, refs])
                start = perf_counter_ns()
                code, raw, stderr = run(command, cwd=directory, timeout=240, stdout_limit=FRAME_LIMIT)
                elapsed = perf_counter_ns() - start
                if code or raw != expected or elapsed <= 0:
                    raise AssertionError(f"Batch width {width}, trial {trial}, diagnostic={diagnostic} failed")
                row = dict(trial=trial, width=width, ns=elapsed, frame_sha256=sha256(raw).hexdigest())
                if diagnostic:
                    assert not stderr
                    phases.append(dict(row, **_phases(marks, width, len(raw), elapsed)))
                else:
                    samples.append(dict(row, rss_bytes=_peak(stderr)))
        _check_module(module, digest)
        assert runtime.head(g.principal, snapshot.project_id) == head
    return dict(files=len(g.contents), snapshot=snapshot.snapshot_id, library=digest, request_id=REQUEST_ID,
                raw_bytes=len(payload), raw_sha256=sha256(payload).hexdigest(), base64_bytes=len(b64encode(payload)),
                frames=frames, samples=samples, phases=phases)


if __name__ == "__main__":
    _diagnostic_child()
