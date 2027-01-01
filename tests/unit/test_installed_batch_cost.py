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
