"""Keep both host and library paths fixed while comparing POSIX path handling."""
from hashlib import sha256
import json
from pathlib import Path
import sys
from tempfile import TemporaryDirectory
from time import perf_counter_ns

from native_frame_pairs import FRAME_LIMIT, REQUEST_ID, _check_frame, _check_module, _launcher, _peak
from scripts.verification.verify_linux_capture_delivery import run


# A separate diagnostic per combination. Never count callbacks on the timed path.
COUNTS = """import json, runpy, sys
sys.path.insert(0, sys.argv[1])
from rentgen_core._posix_snapshot_session import _PosixSnapshotSession as Session
output, sys.argv = sys.argv[2], sys.argv[3:]
original = Session.__init__
counts = dict(sessions=0, split=0, depth=0)
def counter(fn, name):
    def observed(path):
        result = fn(path)
        assert result is not None
        counts[name] += 1
        return result
    return observed
def init(self, *args, **kwargs):
    original(self, *args, **kwargs)
    counts["sessions"] += 1
    for key, name in (("_split_leaf", "split"), ("_path_depth", "depth")):
        fn = getattr(self, key, None)
        if fn is not None:
            setattr(self, key, counter(fn, name))
Session.__init__ = init
try:
    runpy.run_path(sys.argv[0], run_name="__main__")
finally:
    # The CLI launcher raises SystemExit even after a successful read.
    with open(output, "x", encoding="ascii") as stream:
        json.dump(counts, stream)
"""


def _parts(marks, size, elapsed):
    timing = json.loads(marks.read_bytes())
    assert timing["events"] == ["__enter__", "__exit__"]
    start, entered, closing, closed = timing["marks"]
    assert start < entered < closing < closed and closed - start < elapsed
    parts = timing["parts"]
    assert parts["inventory"]["calls"] == 2 and parts["copy"]["calls"] >= size + 2
    assert parts["checkpoint"]["calls"] >= 2 * parts["copy"]["calls"]
    assert all(parts[k]["calls"] == 1 for k in ("prepare", "graph", "manifest"))
    assert all(row["ns"] > 0 for row in parts.values())
    rest = entered - start - sum(row["ns"] for row in parts.values())
    assert rest > 0
    return dict(enter_ns=entered-start, active_ns=closing-entered, exit_ns=closed-closing,
                parts=parts, other_ns=rest)


def path_pairs(tmp_path, generation, runtime, expected, *, before, after, staging, clock, diagnose):
    """Separate the Python change from the native helper, with the same authenticated replies."""
    builds = {"before": before, "compat": (after[0], before[1]), "after": after}
    assert before[0] != after[0] and before[1][3] != after[1][3]
    for _, flags in (before, after):
        _check_module(Path(flags[1]), flags[3])
    snapshot = generation.snapshot
    head = runtime.head(generation.principal, snapshot.project_id)
    refs = json.dumps([s["ref"] for s in expected["sources"]], separators=(",", ":"))
    timer = ["-l"] if sys.platform == "darwin" else ["-f", "rss_kib=%M"]
    samples, phases, hits = [], [], {}
    reference = None
    with TemporaryDirectory(dir=tmp_path) as scratch:
        directory = Path(scratch).resolve(strict=True)
        root, module = directory / "root", directory / "_rentgen_semantic.so"
        cli = [_launcher(directory, root=root), "source-batch", "--registry", runtime.registry_path,
               "--project", snapshot.project_id, "--snapshot", snapshot.snapshot_id]
        names = list(builds)
        for mode in (["time", "parts", "calls"] if diagnose else ["time"]):
            for trial in range(1, 2 if mode == "calls" else 7):
                offset = (trial-1) // 2
                order = names[offset:] + names[:offset]
                for name in (order if trial % 2 else reversed(order)):
                    marks = directory / f"{name}-{mode}-{trial}.json"
                    command = [sys.executable, "-I", "-B", "-X", "utf8"]
                    if mode == "time":
                        command = ["/usr/bin/time", *timer, *command]
                    elif mode == "parts":
                        command.extend(["-c", clock, root, marks, "parts"])
                    else:
                        command.extend(["-c", COUNTS, root, marks])
                    with staging(root, module, *builds[name]) as flags:
                        command.extend([*cli, *flags, "--refs", refs])
                        start = perf_counter_ns()
                        code, raw, stderr = run(command, cwd=directory, timeout=240, stdout_limit=FRAME_LIMIT)
                        elapsed = perf_counter_ns() - start
                    if code or elapsed <= 0:
                        raise AssertionError(f"Path comparison failed at {mode}/{name}/{trial}")
                    if reference is None:
                        _check_frame(raw, expected)
                        reference = raw
                    assert raw == reference
                    row = dict(trial=trial, name=name, ns=elapsed, frame_sha256=sha256(raw).hexdigest())
                    if mode == "time":
                        samples.append(dict(row, rss_bytes=_peak(stderr)))
                    else:
                        assert not stderr
                        if mode == "parts":
                            phases.append(dict(row, **_parts(marks, len(generation.contents), elapsed)))
                        else:
                            hits[name] = json.loads(marks.read_bytes())
                            assert hits[name]["sessions"] == 1
                            if name == "after":
                                assert hits[name]["split"] >= len(generation.contents) + 2
                                assert hits[name]["depth"] >= 3 * hits[name]["split"]
                            else:
                                assert hits[name]["split"] == hits[name]["depth"] == 0
    assert runtime.head(generation.principal, snapshot.project_id) == head
    for _, flags in (before, after):
        _check_module(Path(flags[1]), flags[3])
    return dict(request_id=REQUEST_ID, frame_sha256=sha256(reference).hexdigest(),
                frame_bytes=len(reference), samples=samples, phases=phases, hits=hits)
