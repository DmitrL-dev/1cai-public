"""Compare checkouts with the same benchmark. POSIX fixtures, not public OS admission."""
import argparse
import hashlib
import json
from pathlib import Path
import platform
import resource
from statistics import median
import sys
from tempfile import TemporaryDirectory
from time import perf_counter_ns
from unittest.mock import patch
from uuid import uuid4

ROOT = Path.cwd()
sys.path[:0] = [str(ROOT), str(ROOT / "tests/unit")]
from test_posix_snapshot_session import make_generation, MODULE
from test_posix_snapshot_facade import sources_for, facade
from rentgen_core import draft_editing, drafts, project_navigation as nav
from rentgen_core import _posix_snapshot_session as session
from rentgen_core import capture
from rentgen_core._linux_capture import LinuxCaptureLimits
from rentgen_core.context import ProjectContext
from rentgen_core.errors import CoreError
from rentgen_core.manifests import CapturedInput
from rentgen_core.source_search import _first_match


def timed(samples, key, operation):
    start = perf_counter_ns()
    value = operation()
    samples.setdefault(key, []).append(round((perf_counter_ns() - start) / 1e6, 3))
    return value


def report(samples):
    return {k: {"ms": v, "median_ms": round(median(v), 3)} for k, v in samples.items()}


def project(root, repeats, extra_files):
    extra = {f"data/{i:04}.xml": b"x" * 4096 for i in range(extra_files)}
    xml = "<MetaDataObject><CommonModule><Properties><Name>Caller</Name></Properties></CommonModule></MetaDataObject>"
    extra["CommonModules/Caller.xml"] = xml.encode()
    g = make_generation.__wrapped__(root)(extra=extra, source_format="designer_xml")
    src = sources_for(g, _principal=g.owner)
    ctx = ProjectContext(g.snapshot.project_id, g.owner, "bench", g.state, g.root / "live",
                         g.snapshot, src, facade.PosixSnapshotGraph(g.snapshot, src))
    def read():
        src._verify()  # Resolver admission is included for both paths.
        if hasattr(src, "read_path"):
            return src.read_path("base", MODULE)
        ref = src.resolve("base", MODULE)
        return ref, src.read_source(ref)

    samples, counts = {}, []
    original = session._PosixSnapshotSession._copy
    def copy(*args, **kwargs):
        counts.append(1)
        return original(*args, **kwargs)
    with patch.object(session._PosixSnapshotSession, "_copy", copy):
        ref, raw = read()
        assert raw == g.contents[MODULE]
    for i in range(repeats + 1):
        sample = samples if i else {}
        if not extra_files:
            timed(sample, "open", src._verify)
            found = timed(sample, "search", lambda: nav.search(ctx, query="Caller"))
            assert [obj["name"] for obj in found["objects"]] == ["Caller"]
            draft = str(uuid4())
            first = timed(sample, "start", lambda: draft_editing.start_draft(
                ctx, ref, draft_id=draft, title="Bench", operation_id=str(uuid4())))
            assert first["revision"] == 1
            second = timed(sample, "edit", lambda: draft_editing.edit_draft(
                ctx, draft, expected_revision=1, operation_id=str(uuid4()),
                edits=[{"old_text": "Callee.Target();", "new_text": "Callee.Target(); // edited"}]))
            result = timed(sample, "reopen", lambda: drafts.get_draft(ctx, draft, revision=2))
            assert result["receipt"] == second
        assert timed(sample, "read_path", read) == (ref, raw)
    return dict(files=len(g.contents), copies_per_read=len(counts), samples=report(samples))


def capture_loop(n, repeats):
    raw = b"x"
    entries = tuple(CapturedInput("base", f"M/{i:05d}." + ("bsl" if i % 20 == 19 else "xml"),
                                  hashlib.sha256(raw).hexdigest(), 1, "utf-8") for i in range(n))
    def loop():
        owner = capture.CapturedSources("bench", "digest", entries, b"", ROOT, 1)
        return sum(len(owner.read_bytes(e)) for e in entries[19::20])
    samples = {}
    # Isolate membership + path and digest checks from Windows filesystem calls.
    with patch.object(capture, "read_retained", lambda *_: raw):
        for i in range(repeats + 1):
            assert timed(samples if i else {}, "captured_read_cpu", loop) == n // 20
    limits = {}
    for name, cls, options in (("linux_capture", LinuxCaptureLimits, {}),
            ("posix_read", session.PosixSnapshotLimits, dict(copied_byte_budget=1, resident_byte_budget=1))):
        try:
            cls(max_source_entries=n, max_inventory_items=100000, **options)
            limits[name] = "accepted"
        except CoreError as error:
            limits[name] = error.code
    return dict(entries=n, limits=limits, samples=report(samples))


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--repeats", type=int, default=5)
    parser.add_argument("--tmp", type=Path, required=True)
    args = parser.parse_args()
    if args.repeats < 1 or not __debug__:
        parser.error("Use positive repeats with assertions enabled")
    with TemporaryDirectory(dir=args.tmp) as folder:
        projects = [project(Path(folder), args.repeats, n) for n in (0, 32, 128)]
    sample = ("Процедура Проверка() Экспорт\r\n" * 8192).encode()[:240*1024].decode(errors="ignore")
    search = {}
    def scan():
        return [_first_match(sample, "Искомое", lambda: None) for _ in range(32)]
    for i in range(args.repeats + 1):
        assert timed(search if i else {}, "scan", scan) == [(None, None)] * 32
    cases = [capture_loop(n, args.repeats) for n in (4000, 20000, 36000)]
    print(json.dumps(dict(python=platform.python_version(), os=sys.platform, arch=platform.machine(),
        projects=projects, search=report(search), membership=cases,
        maxrss=resource.getrusage(resource.RUSAGE_SELF).ru_maxrss), indent=2))


if __name__ == "__main__":
    main()
