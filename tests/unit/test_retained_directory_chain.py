"""Compare the Rust and compatibility checks against actual held POSIX descriptors."""
from contextlib import ExitStack
import errno
import hashlib
import json
import os
import subprocess
from pathlib import Path, PurePosixPath
import sys

import pytest

from rentgen_core.errors import CoreError

pytestmark = pytest.mark.skipif(sys.platform not in ("linux", "darwin") or
    not os.environ.get("RENTGEN_SEMANTIC_MODULE"), reason="Built POSIX reader only")


@pytest.fixture
def reader(tmp_path):
    from rentgen_core.local import _semantic_module
    file = Path(os.environ["RENTGEN_SEMANTIC_MODULE"]).resolve(strict=True)
    module = _semantic_module(file, hashlib.sha256(file.read_bytes()).hexdigest())
    return module.Checkpoints(tmp_path / "state.sqlite3")


@pytest.fixture
def factory(reader):
    return reader.bind_directory


@pytest.mark.parametrize("argument,code", [("--help", 0), ("unknown-command", 2)])
def test_path_counter_observes_exit_without_changing_the_cli(tmp_path, argument, code):
    from native_frame_pairs import _launcher
    from native_path_pairs import COUNTS

    launcher = _launcher(tmp_path)
    root = Path(__file__).resolve().parents[2]
    marks = tmp_path / "counts.json"

    def launch(*args):
        return subprocess.run([sys.executable, "-I", "-B", "-X", "utf8", *args, launcher, argument],
                              cwd=tmp_path, capture_output=True, timeout=60)

    baseline = launch()
    observed = launch("-c", COUNTS, root, marks)
    assert observed.returncode == baseline.returncode == code
    assert (observed.stdout, observed.stderr) == (baseline.stdout, baseline.stderr)
    assert json.loads(marks.read_bytes()) == dict(sessions=0, split=0, depth=0)


@pytest.mark.parametrize("platform", ["linux", "darwin"])
@pytest.mark.parametrize("variant", ["before", "compat", "after"])
def test_directory_probe_requires_each_walk_and_original_verifiers(platform, variant):
    from native_path_pairs import _directory_counts

    native = platform == "linux" or variant == "after"
    rows = {name: dict(calls=2 if name == "copy" else 1, checks=8, native_chain=8,
                       native_private=8 if native else 0, host_private_entries=0 if native else 24,
                       host_acl_entries=24 if platform == "darwin" else 0, chain_entries=48,
                       private_entries=24, verify_ns=5, span_ns=9)
            for name in ("copy", "first", "second", "close")}
    counts = _directory_counts(rows, 2, platform, variant)
    for values in rows.values():
        values.update(verify_ns=6, span_ns=10)
    assert _directory_counts(rows, 2, platform, variant) == counts
    for wrong in ("unsupported", "linux" if platform == "darwin" else "darwin"):
        with pytest.raises(AssertionError):
            _directory_counts(rows, 2, wrong, variant)
    with pytest.raises(AssertionError):
        _directory_counts(rows, 2, platform, "unknown")
    if platform == "darwin":
        with pytest.raises(AssertionError):
            _directory_counts(rows, 2, platform, "before" if native else "after")
    for bad in (dict(native_chain=7), dict(native_private=9), dict(private_entries=7),
                dict(host_private_entries=23), dict(native_private=0, host_private_entries=0),
                dict(native_private=8, host_private_entries=24), dict(host_private_entries=False),
                dict(host_acl_entries=23), dict(host_acl_entries=False), dict(chain_entries=23),
                dict(calls=True), dict(span_ns=6), dict(verify_ns=0), dict(path="unexpected")):
        with pytest.raises(AssertionError):
            _directory_counts({**rows, "close": {**rows["close"], **bad}}, 2, platform, variant)
    del rows["second"]
    with pytest.raises(AssertionError):
        _directory_counts(rows, 2, platform, variant)


def test_native_lexical_parts_match_posix_without_changing_the_inventory(reader):
    table = reader.snapshot_inventory()
    assert table.expect_file("manifest.json") and table.begin_files()
    for leaf in ("manifest.json", ".module", "…", "...", "a\\b", "é", "e\u0301", "Я", "я", "📦", "x "):
        for depth in (1, 2, 3, 127, 128, 129):
            raw = "sources/" * (depth - 1) + leaf
            expected = PurePosixPath(raw)
            assert table.path_depth(raw) == len(expected.parts) == depth
            parent = "" if depth == 1 else str(expected.parent)
            assert table.split_leaf(raw) == (parent, expected.name)
    for raw in ("", ".", "..", "/", "/a", "//a", "a//b", "a/.", "./a", "../b", "a/../b", "a/", "a\0b"):
        assert table.path_depth(raw) is None and table.split_leaf(raw) is None
    assert len(table) == 0 and table.file_count() == 1
    assert table.visit_file("manifest.json", (1,) * 10) and table.finish_files()


def test_first_stamp_is_exact_for_all_ten_fields_and_never_replaced(reader):
    stamps = reader.snapshot_inventory()
    initial = (-1, 2**64 - 2, 0o100600, 101, 200, 1, 123, -2**65, 2**65, 4)
    assert stamps.observe("Модуль", initial)
    for index in range(len(initial)):
        different = list(initial)
        different[index] += 1
        assert not stamps.observe("Модуль", tuple(different))
        assert stamps.observe("Модуль", initial)
    assert stamps.observe("модуль", tuple(different))
    assert stamps.observe("", initial)
    assert len(stamps) == 3
    stamps.clear()
    assert not stamps
    assert stamps.observe("Модуль", tuple(different))
    assert not reader.snapshot_inventory()


def test_manifest_and_stamp_share_the_exact_path_across_unordered_walks(reader):
    table = reader.snapshot_inventory()
    first = (-1, 2**64 - 2, 0o100600, 101, 200, 1, 123, -2**65, 2**65, 4)
    paths = ["manifest.json", "sources/Модуль", "sources/модуль", "sources/é", "sources/e\u0301"]
    assert table.observe("manifest.json", first) and table.observe("sources", first)
    assert all(table.expect_file(p) for p in paths)
    assert table.expect_file(paths[0]) and table.file_count() == len(paths)
    assert len(table) == 2
    for n in range(5):
        assert table.begin_files()
        assert not table.expect_file("extra")
        assert table.visit_file("sources", first) is None
        assert table.visit_file("unknown", first) is None
        for name in paths[n:] + paths[:n]:
            assert table.visit_file(name, first) is True
            assert table.observe(name, first)
        assert table.finish_files()
        assert len(table) == len(paths) + 1
    table.clear()
    assert not table and not table.file_count()
    assert not table.begin_files()


@pytest.mark.parametrize("change", ["missing", "duplicate", "early", "last"])
def test_manifest_walk_requires_all_files_once_with_first_metadata(reader, change):
    table = reader.snapshot_inventory()
    first = (1, 2, 0o100600, 10, 20, 1, 123, -2**65, 2**65, 4)
    other = (*first[:-1], 5)
    assert table.observe("manifest.json", first)
    assert table.expect_file("manifest.json") and table.expect_file("module")
    assert table.begin_files()
    if change == "early":
        assert table.visit_file("manifest.json", other) is False
    else:
        assert table.visit_file("manifest.json", first)
        if change == "duplicate":
            # The raw number of visits would match, but one file is missing.
            assert table.visit_file("manifest.json", first) is False
        elif change == "last":
            assert table.visit_file("module", first) and table.finish_files()
            assert table.begin_files() and table.visit_file("manifest.json", first)
            assert table.visit_file("module", other) is False
        else:
            # A successful ordinary copy is not an inventory observation.
            assert table.observe("module", first)
    assert not table.finish_files()
    assert not table.begin_files()
    assert table.observe("manifest.json", first)


@pytest.mark.skipif(sys.platform != "linux", reason="Linux descriptor ACLs")
@pytest.mark.parametrize("attribute", ["system.posix_acl_access", "system.posix_acl_default"])
@pytest.mark.parametrize("depth", [0, 1, 2])
def test_snapshot_chain_rechecks_actual_acl_at_every_depth(tmp_path, reader, attribute, depth):
    import stat
    import struct
    from rentgen_core._posix_source_tree import open_directory
    # As in test_posix_retained_io, keep access bits 0700 even with an extra
    # entry. An unchanged uid and mode cannot substitute for either ACL read.
    undefined = 0xFFFFFFFF
    entries = [(0x01, 7, undefined), (0x02, 4, os.geteuid()), (0x04, 0, undefined),
               (0x10, 0, undefined), (0x20, 0, undefined)]
    acl = struct.pack("<I", 2) + b"".join(struct.pack("<HHI", *entry) for entry in entries)
    root = tmp_path / "private"
    root.mkdir(mode=0o700)
    (root / "first").mkdir(mode=0o700)
    (root / "first" / "last").mkdir(mode=0o700)
    for bind in (None, reader.bind_directory, reader.bind_snapshot_directory):
        with ExitStack() as stack:
            parent = stack.enter_context(open_directory(root, private=True, bind_directory=bind))
            first = stack.enter_context(parent.child("first", private=True))
            last = stack.enter_context(first.child("last", private=True))
            authority = [parent, first, last][depth]._fd
            last.verify()
            if last._verify_private is not None:
                assert last._verify_private(last._private_ancestors) is True
                assert last._verify_private(tuple(reversed(last._private_ancestors))) is False
                assert last._verify_private(()) is False
            os.setxattr(authority, attribute, acl)
            try:
                assert os.getxattr(authority, attribute) == acl
                assert stat.S_IMODE(os.fstat(authority).st_mode) == 0o700
                for _ in range(2):
                    with pytest.raises(CoreError, match="ACL") as refused:
                        last.verify()
                    assert refused.value.code == "SNAPSHOT_CORRUPT"
            finally:
                os.removexattr(authority, attribute)
            last.verify()
    assert last._verify_private is not None
    with pytest.raises(OSError) as failure:
        last._verify_private(last._private_ancestors)
    assert failure.value.errno == errno.EBADF


@pytest.mark.skipif(sys.platform != "darwin", reason="Darwin extended ACLs on held descriptors")
@pytest.mark.parametrize("depth", [0, 1, 2])
def test_darwin_private_suffix_observes_acl_changes_at_each_depth(tmp_path, reader, depth):
    import pwd
    import stat
    from rentgen_core._posix_source_tree import _private_darwin_acl, open_directory

    account = pwd.getpwuid(os.getuid()).pw_name
    root = tmp_path / "retained"
    folders = [root, root / "first", root / "first" / "last"]
    for folder in folders:
        folder.mkdir(mode=0o700)
    value = folders[-1] / "value"
    value.write_bytes(b"retained")
    value.chmod(0o600)
    for index, bind in enumerate((None, reader.bind_directory, reader.bind_snapshot_directory)):
        with open_directory(root, private=True, bind_directory=bind) as parent, \
                parent.child("first", private=True) as middle, middle.child("last", private=True) as last:
            assert last._verify_private is None
            assert callable(last._verify_darwin) == (index == 2)
            descriptors = last._private_ancestors
            assert len(descriptors) == 3
            assert last.read("value", 32) == b"retained"
            subprocess.run(["/bin/chmod", "+a", f"user:{account} allow read", folders[depth]], check=True)
            try:
                assert stat.S_IMODE(os.fstat(descriptors[depth]).st_mode) == 0o700
                for _ in range(2):
                    with pytest.raises(CoreError, match="ACL") as refused:
                        last.read("value", 32)
                    assert refused.value.code == "SNAPSHOT_CORRUPT"
            finally:
                subprocess.run(["/bin/chmod", "-N", folders[depth]], check=True)
            assert last.read("value", 32) == b"retained"
    with pytest.raises(OSError) as failure:
        last._verify_darwin(descriptors, _private_darwin_acl)
    assert failure.value.errno == errno.EBADF


@pytest.mark.skipif(sys.platform != "darwin", reason="Darwin ACL callback")
def test_darwin_chain_needs_one_explicit_approval_per_held_fd(tmp_path, reader):
    from rentgen_core._posix_source_tree import _private_darwin_acl, open_directory

    tmp_path.chmod(0o700)
    with open_directory(tmp_path, private=True, bind_directory=reader.bind_snapshot_directory) as parent, \
            parent.child("child", private=True, create=True) as child:
        check = child._verify_darwin
        expected = child._private_ancestors
        seen = []

        def observed(fd):
            seen.append(fd)
            return _private_darwin_acl(fd)

        for bad in ((), expected[::-1], expected * 2, (expected[0],) * 2):
            assert check(bad, observed) is False
        seen.clear()
        for _ in range(2):
            assert check(expected, observed) is True
        assert tuple(seen) == expected * 2
        for ambiguous in (False, None, 1, "true"):
            assert check(expected, lambda fd: ambiguous) is False
        child.verify()


@pytest.mark.parametrize("mode", [0o750, 0o1700, 0o755])
def test_snapshot_chain_refuses_initial_non_private_mode(tmp_path, reader, mode):
    from rentgen_core._posix_source_tree import open_directory
    tmp_path.chmod(mode)
    for bind in (None, reader.bind_directory, reader.bind_snapshot_directory):
        with pytest.raises(CoreError) as error:
            with open_directory(tmp_path, private=True, bind_directory=bind):
                pytest.fail("Expected a private directory refusal")
        assert error.value.code == "SNAPSHOT_CORRUPT"


@pytest.mark.parametrize("change", ["replace-parent", "chmod-parent", "unlink", "symlink", "close"])
def test_chain_errors_are_visible_before_and_after_the_leaf(tmp_path, factory, change):
    from rentgen_core._posix_source_tree import open_directory
    outcomes = []
    for index, bind in enumerate([None, factory]):
        root = tmp_path / f"root-{index}"
        root.mkdir(mode=0o700)
        parent = root / "Подкаталог"
        parent.mkdir(mode=0o700)
        child = parent / "child"
        child.mkdir(mode=0o700)
        file = child / "value"
        file.write_bytes(b"owned")
        file.chmod(0o600)
        with pytest.raises((CoreError, OSError)) as failure:
            with ExitStack() as stack:
                base = stack.enter_context(open_directory(root, private=True, bind_directory=bind))
                folder = stack.enter_context(base.child(parent.name, private=True))
                target = stack.enter_context(folder.child("child", private=True))
                assert target.read("value", 10) == b"owned"
                if change in {"replace-parent", "symlink"}:
                    moved = root / "old"
                    parent.rename(moved)
                    if change == "symlink":
                        parent.symlink_to(moved, target_is_directory=True)
                    else:
                        parent.mkdir(mode=0o700)
                elif change == "chmod-parent":
                    parent.chmod(0o755)
                elif change == "unlink":
                    child.rename(parent / "old")
                else:
                    stack.close()
                target.verify()
                pytest.fail("changed directory was still accepted")
        error = failure.value
        outcomes.append((type(error), getattr(error, "code", None),
                         getattr(error, "errno", None), getattr(error, "filename", None)))
    assert outcomes[0] == outcomes[1]


def test_original_chain_and_acl_checks_run_every_time_without_duplicate_descriptors(tmp_path, factory, monkeypatch):
    from rentgen_core import _posix_source_tree as retained
    private = retained._private
    calls = []
    def checked(fd, info, *, directory):
        calls.append(fd)
        private(fd, info, directory=directory)
    monkeypatch.setattr(retained, "_private", checked)
    tmp_path.chmod(0o700)
    (tmp_path / "data").mkdir(mode=0o700)
    with retained.open_directory(tmp_path, private=True, bind_directory=factory) as parent:
        with parent.child("data", private=True) as child:
            calls.clear()
            for _ in range(7):
                child.verify()
            assert calls == [parent._fd, child._fd] * 7
            # Even replacing the name with a symlink to the same inode must be observed.
            other = tmp_path / "moved"
            (tmp_path / "data").rename(other)
            (tmp_path / "data").symlink_to(other, target_is_directory=True)
            try:
                with pytest.raises(CoreError) as failure:
                    child.verify()
                assert failure.value.code == "SNAPSHOT_CORRUPT"
            finally:
                (tmp_path / "data").unlink()
                other.rename(tmp_path / "data")
            child.verify()


def test_binding_preserves_raw_names_and_checks_descriptor_ownership(tmp_path, factory):
    from rentgen_core._posix_source_tree import open_directory
    # APFS rejects invalid UTF-8. Linux also checks real non-UTF-8 directory entries.
    name = os.fsdecode(b"raw-\xff") if sys.platform == "linux" else "Отчёт"
    (tmp_path / name).mkdir(mode=0o700)
    with open_directory(tmp_path, bind_directory=factory) as parent:
        with parent.child(name, private=True) as cap:
            call = cap._verify_chain
            assert call()
            fd = cap._fd
            identity = cap._chain[-1][-1]
            # Preserve the same raw name on an error, even on APFS.
            missing = os.fsdecode(b"missing-\xfe")
            with pytest.raises(OSError) as expected:
                os.stat(missing, dir_fd=parent._fd, follow_symlinks=False)
            with pytest.raises(OSError) as observed:
                factory([*parent._chain, (fd, parent._fd, missing, identity)])()
            assert observed.value.filename == expected.value.filename == missing
            assert observed.value.errno == expected.value.errno
            for wrong in ("", ".", "..", "/abs", "a/b", "bad\x00name"):
                with pytest.raises(ValueError):
                    factory([*parent._chain, (fd, parent._fd, wrong, identity)])
            for chain in ([], cap._chain[1:], [*parent._chain, (fd, None, name, identity)]):
                with pytest.raises(ValueError):
                    factory(chain)
            for field in range(len(identity)):
                bad = list(identity)
                bad[field] ^= 1
                assert not factory([*parent._chain, (fd, parent._fd, name, tuple(bad))])()
            assert call()
        # The native check did not duplicate the descriptor or extend its lifetime.
        with pytest.raises(OSError) as failure:
            call()
        assert failure.value.errno == errno.EBADF
        parent.verify()
