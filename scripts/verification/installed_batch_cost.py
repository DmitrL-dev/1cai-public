"""Compare the same ordered XML selection on isolated installed MCP servers.

Only the Linux development SDK job supplies an installed Core and a verified
extension. The server has a fresh process per arm, not per request. Setup,
index warmup and independent verification are outside the request timer.
"""
import base64
from datetime import timedelta
from hashlib import sha256
import json
import os
from pathlib import Path
import re
from tempfile import TemporaryDirectory
from time import perf_counter_ns
from uuid import uuid4


BATCH = "rentgen_source_batch"
SEMANTIC = "rentgen_semantic_query"
FILES = 1024
SELECTED = tuple(f"Templates/T{i * 32:04}.xml" for i in reversed(range(32)))
PAYLOAD = 32 * 8205
PAIRS = 6


def require(condition, message):
    if not condition:
        raise RuntimeError(message)


def canonical(value):
    return json.dumps(value, sort_keys=True, ensure_ascii=False, allow_nan=False, separators=(",", ":")).encode()


def sha(data):
    return sha256(data).hexdigest()


def xml(number):
    # Distinct bytes even for adjacent or reordered rows of equal length.
    return b"<text>" + f"{number:04}".encode() + b"x" * 8188 + b"</text>"


def selection(registry, snapshot, images):
    project, identity = snapshot["project_id"], snapshot["snapshot_id"]
    scope = sha(f"semantic-v1\0{registry}\0{project}".encode())
    rows = []
    for name in SELECTED:
        raw = images[name]
        ref = dict(layer_id="base", relative_path=name, raw_sha256=sha(raw), snapshot=snapshot)
        rows.append(dict(ref=ref, size_bytes=len(raw), raw_sha256=sha(raw), encoding="base64",
                         data=base64.b64encode(raw).decode("ascii")))
    require(len(set(row["raw_sha256"] for row in rows)) == 32 and
            sum(row["size_bytes"] for row in rows) == PAYLOAD, "Unexpected batch payload")

    def plan(width):
        requests = []
        for start in range(0, len(rows), width):
            page = rows[start:start + width]
            pin = dict(project_id=project, snapshot_id=identity, refs=[row["ref"] for row in page])
            result = dict(source_batch=dict(scope=scope, snapshot=identity,
                                            total_bytes=sum(row["size_bytes"] for row in page), sources=page))
            requests.append((pin, canonical(result)))
        return requests

    return {"split": plan(8), "single": plan(32)}, sha(canonical(rows))


def expected_order():
    for pair in range(1, PAIRS + 1):
        for name in (("split", "single") if pair % 2 else ("single", "split")):
            yield pair, name


def peak_bytes(status):
    values = re.findall(rb"^VmHWM:[ \t]+([1-9][0-9]*)[ \t]+kB$", status, re.MULTILINE)
    require(len(values) == 1, "Missing server high-water RSS")
    return int(values[0]) * 1024


def server_peak(probe, pid, started):
    high = peak_bytes((Path("/proc") / str(pid) / "status").read_bytes())
    current = probe.process_stat(pid)
    require(current and current[0] not in ("Z", "X") and current[1:] == (os.getpid(), started),
            "The installed SDK child changed")
    return high


def check_sample(row, trial, kind):
    require(type(row) is dict and set(row) == {"trial", "kind", "requests_ns", "ns", "warm_hwm", "peak_hwm"},
            "Unexpected fields in MCP batch measurement")
    calls = row["requests_ns"]
    require(type(calls) is list and len(calls) == (4 if kind == "split" else 1)
            and all(type(x) is int and x > 0 for x in [row["trial"], row["ns"], row["warm_hwm"], row["peak_hwm"], *calls])
            and row["trial"] == trial and row["kind"] == kind and row["ns"] == sum(calls)
            and row["warm_hwm"] <= row["peak_hwm"] and row["peak_hwm"] % 1024 == row["warm_hwm"] % 1024 == 0,
            "Unexpected MCP timing or peak")


async def read(session, unpack, request, *, denied=False):
    params, expected = request
    timeout = timedelta(seconds=60)
    before = perf_counter_ns()
    reply = await session.call_tool(BATCH, params, read_timeout_seconds=timeout)
    elapsed = perf_counter_ns() - before
    result = unpack(reply, BATCH, refused="PROJECT_FORBIDDEN" if denied else None)
    if denied:
        require(result == "PROJECT_FORBIDDEN", "Revoked batch was not refused")
    else:
        require(canonical(result) == expected, "Ordered installed batch differs from retained bytes")
    return elapsed


def template_numbers(files):
    # Keep the measured payload, order and paths identical for both inventories.
    require(type(files) is int and files in (64, FILES), "Unknown capture size")
    selected = set(range(0, 1024, 32))
    remaining = [i for i in range(1020) if i not in selected]
    return sorted(selected.union(remaining[:files - 4 - len(selected)]))


def capture_code(reply):
    # Only a protocol code can leave this disposable project. Messages and
    # server diagnostics can contain path names or other private data.
    body = reply.structuredContent
    error = body.get("error") if type(body) is dict else None
    code = error.get("code") if type(error) is dict else None
    if type(code) is str and code in {
        "SOURCE_READ_DEADLINE_EXCEEDED", "SOURCE_CAPTURE_LIMIT_EXCEEDED", "SOURCE_CAPTURE_CHANGED",
        "SOURCE_CONFIGURATION_CONFLICT", "GRAPH_SCANNER_CANCELLED", "GRAPH_SCANNER_FAILED",
        "SOURCE_READ_LIMIT_EXCEEDED", "SOURCE_CAPTURE_UNAVAILABLE", "STATE_UNAVAILABLE", "STATE_BUSY",
        "SNAPSHOT_CORRUPT", "HEAD_CONFLICT", "PROJECT_FORBIDDEN", "OUTPUT_LIMIT_EXCEEDED",
        "SEMANTIC_MODULE_UNAVAILABLE", "GRAPH_SCANNER_EXECUTABLE_INVALID",
    }:
        return code
    return "OTHER_REFUSAL"


def capture_order(files):
    if files == FILES:
        # The default backend already exceeded the phase deadline at this size.
        return [(1, "reuse")]
    require(files == 64, "Unknown capture size")
    return [(trial, mode) for trial in range(1, PAIRS + 1)
            for mode in (("reuse", "open") if trial % 2 else ("open", "reuse"))]


async def capture(probe, config, fixture, files, trial, core, processes):
    project = dict(project_id=fixture["project_id"])
    async with probe.server(config, fixture, capture_only=True, capture_core=core) as (session, pid):
        child = probe.process_stat(pid)
        require(child and (pid, child[2]) not in processes, "Expected a fresh capture server")
        processes.add((pid, child[2]))
        tools = [item.name for item in (await session.list_tools()).tools]
        require(sorted(tools) == ["rentgen_capture", "rentgen_project_head"], "Unexpected capture tools")
        head = await probe.call(session, "rentgen_project_head", project)
        require(head["snapshot"] is None and head["revision"] == 0, "Expected an empty batch project")
        params = dict(project, operation_id=str(uuid4()), expected_head=head)
        warm = server_peak(probe, pid, child[2])
        start = perf_counter_ns()
        reply = await session.call_tool("rentgen_capture", params, read_timeout_seconds=timedelta(seconds=90))
        elapsed = perf_counter_ns() - start
        if reply.isError:
            code = capture_code(reply)
            current = await probe.call(session, "rentgen_project_head", project)
            raise RuntimeError(f"MCP capture files={files} code={code} elapsed_ns={elapsed} "
                               f"head_unchanged={current == head}")
        peak = server_peak(probe, pid, child[2])
        require(0 < warm <= peak and elapsed > 0, "Unexpected capture timing or peak")
        captured = reply.structuredContent["result"]
        require(captured["head"]["revision"] == 1 and captured["head"]["snapshot"] == captured["snapshot"]
                and (await probe.call(session, "rentgen_project_head", project)) == captured["head"],
                "Missing batch publication")
    return captured, dict(trial=trial, kind="reuse" if core else "open", ns=elapsed, warm_hwm=warm, peak_hwm=peak)


async def run(probe, config, module, digest, unpack, cache_state, *, files=FILES):
    # Compare at the same fixed project depth, independent of checkout depth.
    # Retain the installed environment, scanner, bundle and their exact pins.
    samples, processes = [], set()
    order = capture_order(files)
    for trial, kind in order:
        with TemporaryDirectory(dir="/tmp", prefix="rentgen-batch-") as work:
            fixture = probe.project(dict(config, workspace=work), "capture")
            images = populate(probe, fixture["source"], files)
            core = (module, digest) if kind == "reuse" else None
            captured, sample = await capture(probe, config, fixture, files, trial, core, processes)
            snapshot = captured["snapshot"]
            manifest, bound, inventory = inspect_generation(probe, fixture, files, snapshot, images)
            sample.update(snapshot=snapshot["snapshot_id"], inputs_sha256=sha(canonical(inventory)))
            samples.append(sample)
            if len(samples) == len(order):
                require(core and len(processes) == len({row["snapshot"] for row in samples}) == len(samples)
                        and len({row["inputs_sha256"] for row in samples}) == 1, "Different capture inputs or reused server")
                return await measure(probe, config, module, digest, unpack, cache_state, fixture, files,
                                     captured, images, manifest, bound, samples)


def populate(probe, folder, files):
    images = dict(probe.IMAGES)
    (folder / "Templates").mkdir()
    for i in template_numbers(files):
        name = f"Templates/T{i:04}.xml"
        images[name] = xml(i)
        with (folder / name).open("xb") as target:
            target.write(images[name])
    return images


def inspect_generation(probe, fixture, files, snapshot, images):
    fixture["source"].rename(fixture["source"].with_name("detached"))
    identity = snapshot["snapshot_id"]
    manifest = probe.generation(fixture, identity) / "manifest.json"
    bound = probe.read(manifest, 4 * 1024**2)
    entries = json.loads(bound)["source"]["entries"]
    inventory = sorted((r["layer_id"], r["relative_path"], r["raw_sha256"]) for r in entries)
    require(sha(bound) == identity == snapshot["manifest_hash"] and snapshot["project_id"] == fixture["project_id"]
            and len(entries) == len(images) == files
            and inventory == sorted(("base", name, sha(raw)) for name, raw in images.items()), "Unexpected batch capture")
    return manifest, bound, inventory


async def measure(probe, config, module, digest, unpack, cache_state, fixture, files,
                  captured, images, manifest, bound, captures):
    folder = fixture["source"]
    snapshot = captured["snapshot"]
    identity = snapshot["snapshot_id"]
    project = dict(project_id=fixture["project_id"])
    plans, rows_sha = selection(fixture["registry"], snapshot, images)
    flags = ["--registry", fixture["registry"], "--identity-profile", fixture["profile"],
             "--project", project["project_id"]]
    cache = folder.parent / "batch-cache"
    cache.mkdir(mode=0o700)
    native = (module, digest, cache)
    _, _, access = probe.diff_admin(config, fixture)

    # The installed CLI validates the full answer and creates the index.
    # Every timed server must then reuse both BSL modules without scanning.
    full, expected = plans["single"][0]
    pinned = [*flags, "--snapshot", identity, "--semantic-module", module, "--semantic-sha256", digest]
    result = probe.command(config, "source-batch", *pinned, "--refs", json.dumps(full["refs"]))
    require(canonical(result) == expected and not list(cache.iterdir()), "Unexpected installed CLI result")
    query = dict(project, snapshot_id=identity, query="references", path="base/" + probe.CALLEE, name="Target")
    cold = probe.command(config, "semantic-query", *pinned, "--semantic-cache", cache, "--query", "references",
                         "--path", query["path"], "--name", query["name"])["semantic"]
    require(cold["snapshot"] == identity and cold["scanned"] == 2 and cold["reused"] == 0
            and len(cold["rows"]) == 1 and cold["rows"][0]["path"] == "base/" + probe.CALLER
            and cold["rows"][0]["line"] == 2 and cold["rows"][0]["sha256"] == sha(images[probe.CALLER])
            and cold["rows"][0]["binding"]["sha256"] == sha(images[probe.CALLEE]), "Missing caller binding")
    samples = []
    processes = set()
    for trial, kind in expected_order():
        async with probe.server(config, fixture, scanner=False, native_sources=native) as (session, pid):
            child = probe.process_stat(pid)
            require(child and (pid, child[2]) not in processes, "Expected a fresh server for each measurement")
            processes.add((pid, child[2]))
            page = (await probe.call(session, SEMANTIC, query))["semantic"]
            require(page["snapshot"] == identity and page["scanned"] == 0 and page["reused"] == 2
                    and page["rows"] == cold["rows"], "Installed SDK did not reuse the CLI index")
            before = cache_state(probe, cache)
            warm = server_peak(probe, pid, child[2])
            elapsed = [await read(session, unpack, item) for item in plans[kind]]
            peak = server_peak(probe, pid, child[2])
            require(cache_state(probe, cache) == before, "A batch changed the persistent index")
        row = dict(trial=trial, kind=kind, requests_ns=elapsed, ns=sum(elapsed), warm_hwm=warm, peak_hwm=peak)
        check_sample(row, trial, kind)
        samples.append(row)

    # Separately prove why different requests cannot be joined across grants.
    async with probe.server(config, fixture, scanner=False, native_sources=native) as (session, _):
        await read(session, unpack, plans["split"][0])
        access(False)
        try:
            await read(session, unpack, plans["split"][1], denied=True)
            await read(session, unpack, plans["single"][0], denied=True)
        finally:
            access(True)
        await read(session, unpack, plans["single"][0])
    require(not folder.exists() and probe.command(config, "project-head", *flags) == captured["head"]
            and probe.read(manifest, 4 * 1024**2) == bound and sha(probe.read(module)) == digest,
            "Batch measurement changed the inputs")
    return dict(schema=3, scope="linux-installed-mcp-batch", snapshot=identity, files=files,
                inputs_sha256=captures[-1]["inputs_sha256"], captures=captures,
                capture_ns=captures[-1]["ns"], payload_sha256=sha(b"".join(images[name] for name in SELECTED)),
                selected=len(SELECTED), payload_bytes=PAYLOAD, rows_sha256=rows_sha, cli_verified=True,
                warm_modules=2, timed_servers=len(processes), index_unchanged=True,
                head_unchanged=True, detached=True, regranted=True, denied=["next-chunk", "whole"],
                timer="sdk-call-perf-counter-ns", memory="server-VmHWM-bytes", samples=samples)
