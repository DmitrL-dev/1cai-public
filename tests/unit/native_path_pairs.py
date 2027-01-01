"""Compare private directory checks at fixed paths and identical replies."""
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
from time import perf_counter_ns
from rentgen_core import _posix_source_tree as tree
Directory = tree.Directory

# Only count checks on retained generation directories. Never record their
# paths, owners or descriptor numbers. Leave the real verification intact.
active = None
verify = Directory.verify
original_private = tree._private
original_acl_api = tree._darwin_acl_api
original_directory = Directory.__init__
in_verify = None

def acl_api():
    result = original_acl_api()
    if in_verify is not None:
        in_verify["host_acl_entries"] += 1
    return result

def directory_init(self, *args, **kwargs):
    original_directory(self, *args, **kwargs)
    expected = self._private_ancestors
    for attribute in ("_verify_private", "_verify_darwin"):
        native = getattr(self, attribute, None)
        if native is not None:
            def observed(descriptors, *params, check=native):
                result = check(descriptors, *params)
                if in_verify is not None:
                    assert descriptors == expected and result is True
                    in_verify["native_private"] += 1
                return result
            setattr(self, attribute, observed)

def private(fd, info, *, directory):
    result = original_private(fd, info, directory=directory)
    if in_verify is not None:
        assert directory
        in_verify["host_private_entries"] += 1
    return result

def counted(directory):
    global in_verify
    if active is None or not any(directory is cap for cap in active[0]._directories.values()):
        return verify(directory)
    row = active[1]
    assert in_verify is None
    in_verify = row
    try:
        start = perf_counter_ns()
        result = verify(directory)
        row["verify_ns"] += perf_counter_ns() - start
    finally:
        in_verify = None
    row["checks"] += 1
    row["chain_entries"] += len(directory._chain)
    row["private_entries"] += len(directory._private_ancestors)
    row["native_chain"] += int(directory._verify_chain is not None)
    return result

def grouped(method, copy):
    def measure(self, *args, **kwargs):
        global active
        assert active is None
        label = "copy" if copy else ("close" if self._phase == "active" else
                                     "first" if kwargs["entering"] else "second")
        row = counts.setdefault("directories", {}).setdefault(label,
            dict(calls=0, checks=0, chain_entries=0, private_entries=0,
                 native_chain=0, native_private=0, host_private_entries=0, host_acl_entries=0,
                 verify_ns=0, span_ns=0))
        active = (self, row)
        row["calls"] += 1
        start = perf_counter_ns()
        try:
            return method(self, *args, **kwargs)
        finally:
            row["span_ns"] += perf_counter_ns() - start
            active = None
    return measure

tree._private = private
tree._darwin_acl_api = acl_api
Directory.__init__ = directory_init
Directory.verify = counted
Session._copy = grouped(Session._copy, True)
Session._inventory = grouped(Session._inventory, False)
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


def _directory_counts(rows, copies, platform, variant):
    """Compare counts only. The clock belongs to an instrumented process."""
    assert platform in {"linux", "darwin"} and variant in {"before", "compat", "after"}
    assert set(rows) == {"copy", "first", "second", "close"}
    comparable = {}
    for name, item in rows.items():
        assert set(item) == {"calls", "checks", "chain_entries", "private_entries",
                             "native_chain", "native_private", "host_private_entries", "host_acl_entries",
                             "verify_ns", "span_ns"}
        assert all(type(value) is int and value >= 0 for value in item.values())
        assert item["calls"] == (copies if name == "copy" else 1)
        assert item["native_chain"] == item["checks"]
        # Count actual calls. The old Mac module needs the full Python check
        # even in the new host. Every Mac variant must reach the ACL API.
        native = platform == "linux" or variant == "after"
        expected = (item["checks"], 0) if native else (0, item["private_entries"])
        observed = item["native_private"], item["host_private_entries"]
        assert observed == expected, (name, platform, variant, observed, expected)
        assert item["host_acl_entries"] == (item["private_entries"] if platform == "darwin" else 0)
        assert item["chain_entries"] >= item["private_entries"] >= item["checks"] >= 2 * copies
        assert 0 < item["verify_ns"] < item["span_ns"]
        comparable[name] = {key: value for key, value in item.items()
                            if not key.endswith("_ns") and key not in {"native_private", "host_private_entries"}}
    return comparable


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
    samples, phases, hits, directories = [], [], {}, {}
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
                            directories[name] = hits[name].pop("directories")
                            assert hits[name]["split"] >= len(generation.contents) + 2
                            assert hits[name]["depth"] >= 3 * hits[name]["split"]
    if diagnose:
        assert set(directories) == set(builds)
        assert hits["before"] == hits["compat"] == hits["after"]
        copies = hits["after"]["split"]
        assert all(row["parts"]["copy"]["calls"] == copies for row in phases)
        controls = [_directory_counts(directories[name], copies, sys.platform, name) for name in builds]
        assert controls[0] == controls[1] == controls[2]
    assert runtime.head(generation.principal, snapshot.project_id) == head
    for _, flags in (before, after):
        _check_module(Path(flags[1]), flags[3])
    return dict(request_id=REQUEST_ID, frame_sha256=sha256(reference).hexdigest(),
                frame_bytes=len(reference), samples=samples, phases=phases, hits=hits, directories=directories)
