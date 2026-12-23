"""End-to-end comparison on one real Linux binary. JUnit contains timings, not source."""
import hashlib
import json
import sys
import time

import pytest

from rentgen_core import source_search
from rentgen_core.errors import CoreError
from rentgen_core.rust_input import RustInputSession
from test_portable_local_workflow import portable_project
from test_rust_input_workflow import binary, context, zip_bytes

pytestmark = pytest.mark.skipif(sys.platform != "linux", reason="Requires the actual Linux input core")


def write_input(tmp_path, files):
    path = tmp_path / "literal.zip"
    data = zip_bytes(files)
    path.write_bytes(data)
    return path, hashlib.sha256(data).hexdigest()


def test_search_is_bound_to_query_file_offset_and_accepted_bytes(binary, tmp_path):
    raw = b"abc" + b"x" * 32768
    path, digest = write_input(tmp_path, {"a.BSL": raw, "b.bsl": raw, "x.xml": b"abc",
                                          "big.os": b"x" * (256 * 1024 + 1)})
    with RustInputSession(*binary, authorize=lambda: None, request_literal=True) as session:
        assert session.literal_search
        entries = session.entries(session.open_import(path, digest))
        path.unlink()
        def step(i=0, offset=0, query="abc"):
            return session.request("search_entry", entry_id=i, offset=offset, query=query)
        for i, off, term, code in [(2, 0, "abc", "INVALID_REQUEST"), (3, 0, "x", "LIMIT_EXCEEDED"),
                                   (0, 0, "\n", "INVALID_REQUEST"), (0, 1, "abc", "INVALID_STATE")]:
            with pytest.raises(CoreError) as exc:
                step(i, off, term)
            assert exc.value.code == "IMPORT_" + code
        interim = step()
        assert interim["next_offset"] == 32768 and interim["first_match"] is None
        for i, off, term in [(1, 32768, "abc"), (0, 32768, "other"), (0, 0, "abc")]:
            with pytest.raises(CoreError) as exc:
                step(i, off, term)
            assert exc.value.code == "IMPORT_INVALID_STATE"
        hit = step(offset=32768)
        assert hit["first_match"]["excerpt"] == "abc" + "x"*509
        assert hit["raw_sha256"] == entries[0]["raw_sha256"]


def test_real_utf8_boundaries_and_coverage_match_legacy(binary, tmp_path):
    files = {f"m{i}.os": ("\ufeff" + "a"*i + "\r\n😀Привет\t終" + "ж"*520).encode()
             for i in range(32744, 32772)}
    files.update({"first.bsp": b"hit"+b"x"*65536+b"\0", "empty.bsl": b"",
                  "late.bsl": b"hit\0"+b"y"*65536+b"\xf0\x9f", "exact.bsl": b"x"*262144,
                  "second.os": ("\ufeff\ufeff"+"😀"*128+"Ю"*128+"\rnext").encode()})
    path, digest = write_input(tmp_path, files)
    with RustInputSession(*binary, authorize=lambda: None, request_literal=True) as session:
        assert session.literal_search
        for entry in session.entries(session.open_import(path, digest)):
            query = ("😀Привет\t終" if entry["path"].startswith("m") else
                     "Ю"*128 if entry["path"] == "second.os" else "hit")
            native = session.search_entry(entry, query)
            assert native == source_search._legacy_entry(session, entry, query, lambda: None)


@pytest.mark.parametrize("large", [False, True], ids=["3-small", "32-240KiB"])
def test_same_search_and_measure_full_session(binary, portable_project, tmp_path, monkeypatch, request, large):
    """Alternate after warmup. Include setup, real authorization, import, all IPC and reap."""
    unit = "Процедура Проверка() Экспорт\r\n".encode()
    size, count = (240 * 1024, 32) if large else (256, 3)
    block = (unit * (size // len(unit) + 1))[:size-16].decode(errors="ignore").encode()
    files = {f"Module{i}.bsl": block + (b"needle" if i == 0 else b"absent") for i in range(count)}
    archive, digest = write_input(tmp_path, files)
    ctx = context(portable_project)
    samples = {"legacy": [], "rust": []}
    expected = None
    sessions = []

    class Measured(RustInputSession):
        def __init__(self, *args, **kwargs):
            assert kwargs["request_literal"] is True
            kwargs["request_literal"] = mode == "rust"
            super().__init__(*args, **kwargs)
            sessions.append(self)

        def read_entry(self, entry):
            assert mode == "legacy", "A native search must not transport source files"
            return super().read_entry(entry)

    monkeypatch.setattr(source_search, "RustInputSession", Measured)
    for pair in range(7):
        for mode in (("legacy", "rust") if pair % 2 else ("rust", "legacy")):
            begin = time.perf_counter_ns()
            result = source_search.search_source_files(ctx, archive=archive, archive_sha256=digest,
                input_core=binary[0], input_core_sha256=binary[1], query="needle")
            ms = (time.perf_counter_ns() - begin) / 1e6
            session = sessions.pop()
            assert session.literal_search == (mode == "rust") and session.process.returncode == 0
            assert result["matching_modules"] == 1 and result["source_coverage"]["searched"] == count
            cpu = result["scan"].pop("thread_cpu_ms")
            result["scan"].pop("wall_ms")
            if expected is None:
                expected = result
            assert result == expected
            if pair:
                samples[mode].append(dict(ms=round(ms, 3), python_cpu_ms=cpu, transport=session.transport))
    if large:
        assert max(x["transport"] for x in samples["rust"]) < min(x["transport"] for x in samples["legacy"]) // 10
    request.node.user_properties.append(("literal_session", json.dumps(samples, separators=(",", ":"))))
