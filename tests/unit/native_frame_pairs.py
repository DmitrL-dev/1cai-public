"""Compare complete source-batch CLI frames with only the pinned module changing."""
from dataclasses import asdict
from hashlib import file_digest, sha256
import json
from pathlib import Path
import re
import shutil
import sys
from tempfile import TemporaryDirectory
from time import perf_counter_ns

from rentgen_core.sources import SourceRef
from scripts.verification.verify_linux_capture_delivery import run
from test_semantic_core import private_launcher


REQUEST_ID = "00000000-0000-4000-8000-000000000001"
FRAME_LIMIT = 2 * 1024**2


def _launcher(directory, *, root=None):
    launcher = private_launcher(directory, root=root)
    setup, _, invoke = launcher.read_text(encoding="utf-8").rstrip().rpartition("\n")
    if invoke != "raise SystemExit(entry.main(sys.argv[1:]))":
        raise AssertionError("Unexpected fixture CLI entry point")
    launcher.write_text(f"{setup}\nfrom uuid import UUID\n"
                        f"entry.uuid4 = lambda: UUID({REQUEST_ID!r})\n{invoke}\n", encoding="utf-8")
    return launcher


def _check_module(path, digest):
    if path.is_symlink() or not path.is_file() or not 0 < path.stat().st_size <= 32 * 1024**2:
        raise AssertionError("Invalid native module")
    with path.open("rb") as stream:
        if file_digest(stream, "sha256").hexdigest() != digest:
            raise AssertionError("Native module digest differs")


def _peak(stderr):
    if sys.platform == "darwin":
        # BSD time reports bytes. Extra timing fields vary by macOS release.
        lines = [line for line in stderr.splitlines() if b"maximum resident set size" in line]
        if len(lines) == 1:
            match = re.fullmatch(rb"\s*([1-9][0-9]*)\s+maximum resident set size\s*", lines[0])
            if match:
                return int(match[1])
    else:
        match = re.fullmatch(rb"rss_kib=([1-9][0-9]*)\n", stderr)
        if match:
            return int(match[1]) * 1024
    raise AssertionError("Missing or invalid peak RSS")


def _check_frame(raw, expected):
    if (len(raw) > FRAME_LIMIT or raw.count(b"\n") != 1 or b"\r" in raw
            or not raw.startswith(b'{"result":{"source_batch":{')
            or not raw.endswith(b'},"request_id":"' + REQUEST_ID.encode("ascii") + b'"}\n')):
        raise AssertionError("Invalid source-batch framing")
    try:
        reply = json.loads(raw)
    except (ValueError, RecursionError):
        raise AssertionError("Invalid source-batch JSON") from None
    if reply != {"result": {"source_batch": expected}, "request_id": REQUEST_ID}:
        raise AssertionError("Source-batch result differs from the verified page")


def frame_pairs(tmp_path, generation, runtime, paths, expected, *, before, buffered, after) -> dict:
    """Time fresh processes through EOF, excluding staging and frame verification."""
    builds = {"before": before, "buffered": buffered, "after": after}
    if sys.platform not in {"linux", "darwin"} or len({digest for _, digest in builds.values()}) != 3:
        raise AssertionError("Expected three different POSIX modules")
    for path, digest in builds.values():
        _check_module(path, digest)
    snapshot = generation.snapshot
    head = runtime.head(generation.principal, snapshot.project_id)
    refs = json.dumps([asdict(SourceRef(snapshot, "base", path, sha256(generation.contents[path]).hexdigest()))
                       for path in paths])
    timer = ["-l"] if sys.platform == "darwin" else ["-f", "rss_kib=%M"]
    samples = []
    reference = None
    with TemporaryDirectory(dir=tmp_path) as scratch:
        directory = Path(scratch).resolve(strict=True)
        module = directory / "_rentgen_semantic.so"
        common = ["/usr/bin/time", *timer, sys.executable, "-I", "-B", "-X", "utf8", _launcher(directory),
                  "source-batch", "--registry", runtime.registry_path, "--project", snapshot.project_id,
                  "--snapshot", snapshot.snapshot_id, "--semantic-module", module, "--semantic-sha256"]
        # Rotate the first build and reverse every other trial. Each pair is
        # observed in both orders three times, with two runs in each position.
        names = list(builds)
        for trial in range(1, 7):
            offset = (trial - 1) // 2
            order = names[offset:] + names[:offset]
            for name in (order if trial % 2 else reversed(order)):
                path, digest = builds[name]
                with module.open("xb") as target, path.open("rb") as source:
                    shutil.copyfileobj(source, target)
                _check_module(module, digest)
                command = [*common, digest, "--refs", refs]
                start = perf_counter_ns()
                code, raw, stderr = run(command, cwd=directory, timeout=240, stdout_limit=FRAME_LIMIT)
                elapsed = perf_counter_ns() - start
                _check_module(module, digest)
                module.unlink()
                if code or elapsed <= 0:
                    raise AssertionError(f"Source-batch measurement failed for {name}, trial {trial}")
                if reference is None:
                    _check_frame(raw, expected)
                    reference = raw
                elif raw != reference:
                    raise AssertionError(f"Source-batch bytes differ for {name}, trial {trial}")
                samples.append(dict(name=name, trial=trial, ns=elapsed, rss_bytes=_peak(stderr)))
    for path, digest in builds.values():
        _check_module(path, digest)
    if runtime.head(generation.principal, snapshot.project_id) != head:
        raise AssertionError("Project HEAD changed during source-batch comparison")
    return dict(request_id=REQUEST_ID, frame_sha256=sha256(reference).hexdigest(),
                frame_bytes=len(reference), samples=samples)
