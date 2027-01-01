"""Control the MCP measurement contract. Only Actions runs the installed SDK."""
import asyncio
from copy import deepcopy
from hashlib import sha256
import json
import os
from types import SimpleNamespace

import pytest

from scripts.verification import installed_batch_cost as cost


def plan():
    # Construct source bytes independently of the selection order and encoder.
    entries = {f"Templates/T{i:04}.xml": f"<text>{i:04}{'x' * 8188}</text>".encode() for i in range(1020)}
    pin = dict(project_id="P", snapshot_id="b" * 64, manifest_hash="b" * 64)
    return cost.selection("R", pin, entries)


def test_one_plan_and_four_partitions_cover_identical_bytes_in_order():
    plans, digest = plan()
    assert len(plans["single"]) == 1
    params, expected = plans["single"][0]
    page = json.loads(expected)["source_batch"]
    assert page["scope"] == sha256(b"semantic-v1\0R\0P").hexdigest()
    assert page["total_bytes"] == 262560
    assert [row["ref"] for row in page["sources"]] == params["refs"]
    assert [ref["relative_path"] for ref in params["refs"]] == [
        f"Templates/T{i:04}.xml" for i in range(992, -1, -32)]
    assert [len(items["refs"]) for items, _ in plans["split"]] == [8, 8, 8, 8]
    assert [ref for items, _ in plans["split"] for ref in items["refs"]] == params["refs"]
    assert [row for _, raw in plans["split"] for row in json.loads(raw)["source_batch"]["sources"]] == page["sources"]
    assert sha256(cost.canonical(page["sources"])).hexdigest() == digest
    assert [name for _, name in cost.expected_order()] == ["split", "single", "single", "split"] * 3


@pytest.mark.parametrize("bad", [b"", b"VmRSS: 8 kB", b"VmHWM: 0 kB", b"VmHWM: 2 B",
                                 b"VmHWM: 1 kB\nVmHWM: 1 kB", b"VmHWM: 1 kB extra"],
                         ids=["missing", "current-only", "zero", "unit", "duplicate", "trailing"])
def test_only_one_peak_of_the_original_server_is_accepted(bad, monkeypatch, tmp_path):
    with pytest.raises(RuntimeError, match="high-water"):
        cost.peak_bytes(bad)
    stat = b"Name:\tpython\nVmHWM:\t   180 kB\nVmRSS:\t  92 kB\n"
    (tmp_path / "48").mkdir()
    (tmp_path / "48/status").write_bytes(stat)
    monkeypatch.setattr(cost, "Path", lambda _: tmp_path)
    parent = os.getpid()
    probe = SimpleNamespace(process_stat=lambda pid: ("S", parent, 77))
    assert cost.server_peak(probe, 48, 77) == 180 * 1024
    for other in [None, ("S", parent, 78), ("R", parent + 1, 77), ("Z", parent, 77)]:
        probe.process_stat = lambda pid: other
        with pytest.raises(RuntimeError, match="child changed"):
            cost.server_peak(probe, 48, 77)


def test_measurement_requires_exact_partitions_and_monotone_memory():
    row = dict(trial=2, kind="split", requests_ns=[1, 2, 3, 4], ns=10, warm_hwm=1024, peak_hwm=2048)
    cost.check_sample(row, 2, "split")
    for change in (dict(trial=1), dict(kind="single"), dict(ns=3), dict(peak_hwm=0), dict(peak_hwm=2049),
                   dict(warm_hwm=3072), dict(requests_ns=[True, 2, 3, 4]), dict(requests_ns=[10]), dict(other=1)):
        with pytest.raises(RuntimeError):
            cost.check_sample({**row, **change}, 2, "split")


@pytest.mark.parametrize("fault", ["order", "hash", "data", "scope", "total", "missing"])
def test_source_rows_are_compared_beyond_their_combined_size(fault):
    plans, _ = plan()
    request = plans["single"][0]
    reply = json.loads(request[1])
    changed = deepcopy(reply)
    page = changed["source_batch"]
    rows = page["sources"]
    if fault == "order":
        rows.reverse()
    elif fault == "hash":
        rows[0]["ref"]["raw_sha256"] = rows[1]["raw_sha256"]
    elif fault == "data":
        rows[0]["data"] = rows[1]["data"]
    elif fault == "scope":
        page["scope"] = "c" * 64
    elif fault == "total":
        page["total_bytes"] -= 1
    else:
        rows.pop()

    async def call(name, args, **options):
        assert name == "rentgen_source_batch" and args == request[0]
        return changed

    session = SimpleNamespace(call_tool=call)
    with pytest.raises(RuntimeError, match="Ordered installed batch"):
        asyncio.run(cost.read(session, lambda value, name, **_: value, request))


def test_control_changes_only_the_unrequested_inventory():
    small = cost.template_numbers(64)
    large = cost.template_numbers(1024)
    assert large == list(range(1020))
    assert sorted(set(small)) == small and len(small) == 60 and set(small) < set(large)
    assert set(range(0, 1024, 32)) <= set(small)
    for files in (1023, 64.0, True, 128):
        with pytest.raises(RuntimeError):
            cost.template_numbers(files)
    for indices in small, large:
        images = {f"Templates/T{i:04}.xml": cost.xml(i) for i in indices}
        payload = b"".join(images[path] for path in cost.SELECTED)
        assert sha256(payload).hexdigest() == "193c1ce6bb43d5fddf3435f2b7b24106702d57f1515905e78d759bf98bdf3020"


@pytest.mark.parametrize(("code", "expected"), [
    ("SOURCE_READ_DEADLINE_EXCEEDED", "SOURCE_READ_DEADLINE_EXCEEDED"),
    ("SOURCE_CAPTURE_LIMIT_EXCEEDED", "SOURCE_CAPTURE_LIMIT_EXCEEDED"),
    ("/private/source", "OTHER_REFUSAL"), (None, "OTHER_REFUSAL"), ([], "OTHER_REFUSAL"),
])
@pytest.mark.parametrize("changed", [True, False])
def test_refused_capture_reports_only_the_bounded_code_and_head_change(code, expected, changed):
    from contextlib import asynccontextmanager

    calls = []
    fixture = {"project_id": "P"}
    base = dict(revision=0, snapshot=None)

    async def head(session, name, fields):
        assert name == "rentgen_project_head" and fields == fixture
        calls.append(name)
        return dict(revision=1, snapshot={"changed": True}) if changed and len(calls) > 1 else base

    async def call(name, params, **kwargs):
        assert name == "rentgen_capture" and params["expected_head"] == base
        calls.append(name)
        return SimpleNamespace(isError=True, structuredContent={"error": {"code": code, "message": "/private/source"}})

    @asynccontextmanager
    async def server(*_):
        yield SimpleNamespace(call_tool=call), 42

    with pytest.raises(RuntimeError, match=rf"^MCP capture files=1024 code={expected} elapsed_ns=\d+ "
                                           rf"head_unchanged={not changed}$"):
        asyncio.run(cost.capture(SimpleNamespace(call=head, server=server), {}, fixture, 1024))
    assert calls == ["rentgen_project_head", "rentgen_capture", "rentgen_project_head"]
