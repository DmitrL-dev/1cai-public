"""Observer controls only. The installed CLI/MCP replay runs in portable CI."""
import importlib.util
from pathlib import Path
import subprocess
import sys
from types import SimpleNamespace

import pytest


script = Path(__file__).resolve().parents[2] / "scripts/verification/installed_source_queries.py"
spec = importlib.util.spec_from_file_location("installed_source_queries", script)
subject = importlib.util.module_from_spec(spec)
spec.loader.exec_module(subject)
linux = pytest.mark.skipif(sys.platform != "linux", reason="Linux inotify required")


def test_linux_only_before_observation(monkeypatch):
    monkeypatch.setattr(subject, "sys", SimpleNamespace(platform="darwin"))
    with pytest.raises(RuntimeError, match="Linux"), subject._watch_cycles({"old": {}, "new": {}}):
        pytest.fail("Observer enabled outside Linux")


@pytest.mark.parametrize("raw", [
    b"short", subject.EVENT.pack(-1, 0x4000, 0, 0),  # IN_Q_OVERFLOW
    subject.EVENT.pack(1, 0x8000, 0, 0),  # IN_IGNORED
    subject.EVENT.pack(1, subject.IN_MODIFY, 0, 0),
    subject.EVENT.pack(1, subject.IN_OPEN, 1, 0),
    subject.EVENT.pack(1, subject.IN_OPEN, 0, 16),
    subject.EVENT.pack(1, subject.IN_ACCESS, 0, 0) * 4097,
], ids=["truncated", "overflow", "ignored", "write", "cookie", "directory", "excessive"])
def test_lost_or_malformed_events_fail(monkeypatch, raw):
    blocks = iter([raw])

    def read(*_):
        try:
            return next(blocks)
        except StopIteration:
            raise BlockingIOError from None

    monkeypatch.setattr(subject, "os", SimpleNamespace(read=read))
    with pytest.raises(RuntimeError):
        subject._events(0)


def test_sequential_passes_allow_coalesced_access_but_no_interleaving():
    first = [(7, subject.IN_OPEN), (7, subject.IN_ACCESS), (7, subject.IN_CLOSE_NOWRITE)]
    second = [(9, subject.IN_OPEN), (9, subject.IN_ACCESS), (9, subject.IN_ACCESS), (9, subject.IN_CLOSE_NOWRITE)]
    assert subject._count_cycles([7, 9], (first + second) * 2) == 2
    for wrong in (first, second + first, first + first, first + second[:-1],
                  first[:1] + first + second, first[:2] + second + first[2:]):
        with pytest.raises(RuntimeError):
            subject._count_cycles([7, 9], wrong)


@pytest.fixture
def captures(tmp_path):
    generations = {}
    for name in ("old", "new"):
        files = generations[name] = {}
        for index in range(8):
            path = tmp_path / f"{name}-{index}"
            path.write_bytes(b"owned file")
            path.chmod(0o600)
            files[path] = subject._stamp(path)
    return generations


@linux
def test_separate_child_reads_two_generations_and_an_empty_window(captures):
    def child(*files):
        subprocess.run([sys.executable, "-I", "-B", "-c",
                        "import pathlib, sys\nfor name in sys.argv[1:]: pathlib.Path(name).read_bytes()", *files],
                       check=True, timeout=10)

    with subject._watch_cycles(captures) as count:
        child(*captures["old"], *captures["old"])
        assert count("old", 2) == 2
        child(*captures["new"])
        assert count("new", 1) == 1
        child()
        assert count("new", 0) == 0


@linux
@pytest.mark.parametrize(("fault", "reason"), [
    ("missing", "Unexpected number"), ("extra", "Unexpected number"), ("wrong", "Unexpected retained open"),
    ("partial", "Incomplete"), ("denied", "Unexpected number"), ("idle", "outside a request"),
    ("no-access", "missing access"), ("replace", "changed during observation"),
])
def test_false_passes_rejected_on_real_watches(captures, fault, reason):
    files = list(captures["new" if fault == "wrong" else "old"])
    with pytest.raises(RuntimeError, match=reason), subject._watch_cycles(captures) as count:
        if fault == "replace":
            replacement = files[0].with_name("replacement")
            replacement.write_bytes(b"owned file")
            replacement.chmod(0o600)
            replacement.replace(files[0])
        elif fault == "no-access":
            with files[0].open("rb"):
                pass
            for path in files[1:]:
                path.read_bytes()
        elif fault != "missing":
            for path in files[:-1] if fault == "partial" else files:
                path.read_bytes()
            if fault == "extra":
                for path in files:
                    path.read_bytes()
        if fault != "idle":
            count("old", 0 if fault == "denied" else 1)


@linux
def test_duplicate_generation_cannot_share_a_watch(captures):
    with pytest.raises(RuntimeError, match="duplicate"), subject._watch_cycles(dict.fromkeys(captures, captures["old"])):
        pytest.fail("A single watched generation represented two snapshots")


@pytest.fixture
def binary(tmp_path):
    path = tmp_path / "fixture.bin"
    path.write_bytes(b"\0\xff")
    path.chmod(0o600)
    return path, subject._stamp(path)


@linux
def test_damage_restores_the_exact_fixture_after_a_failed_probe(binary):
    path, stamp = binary
    with pytest.raises(TimeoutError), subject._damaged_source(path, stamp, b"\0\xff"):
        assert path.read_bytes() == b"\1\xff"
        raise TimeoutError
    assert path.read_bytes() == b"\0\xff" and subject._stamp(path)[:3] == stamp[:3]


@linux
@pytest.mark.parametrize("fault", ["symlink", "hardlink", "replacement", "wrong-bytes"])
def test_damage_refuses_an_unbound_input(binary, fault):
    path, stamp = binary
    other = path.with_name("other")
    if fault == "hardlink":
        other.hardlink_to(path)
    elif fault == "symlink":
        path.rename(other)
        path.symlink_to(other)
    elif fault == "replacement":
        path.rename(other)
        path.write_bytes(b"\0\xff")
        path.chmod(0o600)
    expected = b"xy" if fault == "wrong-bytes" else b"\0\xff"
    with pytest.raises(RuntimeError), subject._damaged_source(path, stamp, expected):
        pytest.fail("Changed an unbound fixture")
    assert path.read_bytes() == b"\0\xff"


@linux
def test_restore_follows_the_pinned_inode_and_rejects_a_reused_name(binary):
    path, stamp = binary
    moved = path.with_name("moved")
    with pytest.raises(RuntimeError, match="Restored input"), subject._damaged_source(path, stamp, b"\0\xff"):
        path.rename(moved)
        path.write_bytes(b"xy")
        path.chmod(0o600)
    assert moved.read_bytes() == b"\0\xff" and path.read_bytes() == b"xy"
