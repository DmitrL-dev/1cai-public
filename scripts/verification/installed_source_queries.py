"""Exercise the optional Rust module against the installed offline SDK and CLI.

The development module and this result are separate from the candidate kit.
Run only after its isolated fixture, from the same job and installed venv.
"""
import asyncio
import base64
from datetime import timedelta
from hashlib import sha256
import importlib.util
import json
import os
from pathlib import Path
import sys
from uuid import uuid4


LIST = "rentgen_source_list"
READ = "rentgen_source_read"
BATCH = "rentgen_source_batch"
QUERY = "rentgen_semantic_query"
TOOLS = (LIST, READ, BATCH, QUERY)


def require(ok, message):
    if not ok:
        raise RuntimeError(message)


async def request(session, name, args, *, refused=None):
    reply = await session.call_tool(name, args, read_timeout_seconds=timedelta(seconds=60))
    wire = reply.model_dump(mode="json", by_alias=True, exclude_none=True)
    require(set(wire) == {"isError", "structuredContent", "content"} and len(wire["content"]) == 1,
            "Internal output scope escaped the SDK")
    block, body = wire["content"][0], wire["structuredContent"]
    require(set(block) == {"type", "text"} and block["type"] == "text" and json.loads(block["text"]) == body,
            "SDK output representations differ")
    if refused is not None:
        require(reply.isError and set(body) == {"error"} and body["error"]["code"] == refused
                and not body["error"]["details"], f"Expected {refused} for {name}")
        return refused
    require(not reply.isError and set(body) == {"result", "request_id"}, f"SDK request failed for {name}")
    return body["result"]


async def exercise(probe, config, module, digest, cache):
    fixture = probe.project(config, "native-source-queries")
    project = fixture["project_id"]
    base = dict(project_id=project)
    second_caller = b"// revised caller\n" + probe.IMAGES[probe.CALLER]
    async with probe.server(config, fixture) as (session, _):
        head = await probe.call(session, "rentgen_project_head", base)
        first = await probe.call(session, "rentgen_capture",
                                 dict(base, operation_id=str(uuid4()), expected_head=head))
        (fixture["source"] / probe.CALLER).write_bytes(second_caller)
        second = await probe.call(session, "rentgen_capture",
                                  dict(base, operation_id=str(uuid4()), expected_head=first["head"]))
    old, new = (item["snapshot"]["snapshot_id"] for item in (first, second))
    require(old != new and second["head"]["revision"] == 2, "Expected two independent captures")
    fixture["source"].rename(fixture["source"].with_name("relocated"))
    _, _, set_access = probe.diff_admin(config, fixture)
    selected = ["--registry", fixture["registry"], "--identity-profile", fixture["profile"], "--project", project]
    flags = ["--semantic-module", module, "--semantic-sha256", digest]
    query = dict(query="references", path="base/" + probe.CALLEE, name="Target")
    native = (module, digest, cache)
    observed = []

    def check_index(page, channel, snapshot, scanned):
        caller = probe.IMAGES[probe.CALLER] if snapshot == old else second_caller
        line = 2 if snapshot == old else 3
        require(page["snapshot"] == snapshot and page["scanned"] == scanned and page["reused"] == 2 - scanned
                and len(page["rows"]) == 1, "Unexpected index reuse")
        site = page["rows"][0]
        require(site["kind"] == "site" and site["line"] == line and site["path"] == "base/" + probe.CALLER
                and site["sha256"] == probe.sha(caller)
                and site["binding"]["sha256"] == probe.sha(probe.IMAGES[probe.CALLEE]),
                "Reference did not follow the selected generation")
        observed.append(dict(channel=channel, snapshot=snapshot, scanned=scanned, reused=2 - scanned, line=line))

    async def verify_sources(session, snapshot, images):
        pin = dict(base, snapshot_id=snapshot)
        listing = dict(pin, limit=1, kind="module")
        first = await request(session, LIST, listing)
        cursor = first["next_cursor"]
        require(cursor and len(first["entries"]) == 1, "Missing first module page")
        last = await request(session, LIST, dict(listing, cursor=cursor))
        require(last["next_cursor"] is None and len(last["entries"]) == 1, "Missing final module page")
        refs = [page["entries"][0]["ref"] for page in (last, first)]
        require([ref["relative_path"] for ref in refs] == [probe.CALLER, probe.CALLEE],
                "Module ordering changed")
        batch = await request(session, BATCH, dict(pin, refs=refs))
        rows = batch["source_batch"]["sources"]
        require(batch["source_batch"]["snapshot"] == snapshot and len(rows) == 2, "Wrong source batch")
        for ref, row in zip(refs, rows, strict=True):
            path = ref["relative_path"]
            raw = images[path]
            require(ref["snapshot"]["snapshot_id"] == snapshot and ref["snapshot"]["project_id"] == project
                    and ref["layer_id"] == "base" and ref["raw_sha256"] == probe.sha(raw),
                    "Source reference differs from the captured input")
            direct = await request(session, READ, dict(pin, layer_id="base", relative_path=path))
            cli = probe.command(config, "source-read", *selected, *flags, "--snapshot", snapshot,
                                "--layer", "base", "--path", path, "--base64")
            require(row == direct == cli == dict(ref=ref, size_bytes=len(raw), raw_sha256=probe.sha(raw),
                    encoding="base64", data=base64.b64encode(raw).decode("ascii")),
                    "Installed CLI, SDK and ordered batch differ")
        return refs, cursor

    async with probe.server(config, fixture, scanner=False, native_sources=native) as (session, _):
        require(sorted(t.name for t in (await session.list_tools()).tools) == sorted(TOOLS),
                "The read-only server exposed unexpected operations")
        previous, cursor = await verify_sources(session, old, probe.IMAGES)
        require(not list(cache.iterdir()), "Direct reads changed the index")
        result = await request(session, QUERY, dict(base, snapshot_id=old, **query))
        check_index(result["semantic"], "sdk-first", old, 2)

    def cli_index(snapshot):
        return probe.command(config, "semantic-query", *selected, *flags, "--snapshot", snapshot,
                             "--semantic-cache", cache, "--query", "references", "--path", query["path"],
                             "--name", query["name"])["semantic"]

    check_index(cli_index(old), "cli-restart", old, 0)
    async with probe.server(config, fixture, scanner=False, native_sources=native) as (session, _):
        pinned = dict(base, snapshot_id=new)
        result = await request(session, QUERY, dict(base, snapshot_id=old, **query))
        check_index(result["semantic"], "sdk-restart", old, 0)
        current, new_cursor = await verify_sources(session, new, {**probe.IMAGES, probe.CALLER: second_caller})
        await request(session, LIST, dict(pinned, limit=1, kind="module", cursor=cursor),
                      refused="INVALID_SOURCE_CURSOR")
        await request(session, BATCH, dict(pinned, refs=[previous[0], current[1]]), refused="SOURCE_REF_MISMATCH")
        result = await request(session, QUERY, dict(pinned, **query))
        check_index(result["semantic"], "sdk-update", new, 1)
        calls = {LIST: pinned, READ: dict(pinned, layer_id="base", relative_path=probe.CALLER),
                 BATCH: dict(pinned, refs=current), QUERY: dict(pinned, **query)}
        set_access(False)
        try:
            for name, args in calls.items():
                await request(session, name, args, refused="PROJECT_FORBIDDEN")
        finally:
            set_access(True)
        require(await verify_sources(session, new, {**probe.IMAGES, probe.CALLER: second_caller})
                == (current, new_cursor), "Reauthorized source page changed")
        result = await request(session, QUERY, calls[QUERY])
        check_index(result["semantic"], "sdk-regrant", new, 0)
    check_index(cli_index(new), "cli-update", new, 0)
    require(not fixture["source"].exists() and probe.command(config, "project-head", *selected) == second["head"],
            "Retained reads altered the publication")
    return dict(observations=observed, reauthorized=list(TOOLS), refused_cursor="INVALID_SOURCE_CURSOR",
                refused_pair="SOURCE_REF_MISMATCH", source_absent=True, head_unchanged=True,
                scanner_enabled_during_reads=False, output_scope_private=True, paired_modules=2)


def main():
    output = Path(sys.argv[1]).resolve(strict=True)
    kit = output / "installed-owned-linux"
    work = kit / "sdk-work"
    approval = json.loads((kit / "acceptance.json").read_bytes())
    helper = work / "probe.py"
    source, tree = sys.argv[2:4]
    require(sys.flags.isolated and sys.dont_write_bytecode and Path(sys.prefix).resolve() == kit / "cli/environment"
            and Path(sys.pycache_prefix).resolve() == work / "unused-bytecode"
            and approval["source_commit"] == source == os.environ["GITHUB_SHA"] and approval["source_tree"] == tree
            and approval["sdk"]["accepted"] and approval["release_authority"] is False
            and not helper.is_symlink() and sha256(helper.read_bytes()).hexdigest() == approval["source_probe_sha256"],
            "Installed SDK prerequisites differ")
    spec = importlib.util.spec_from_file_location("installed_sdk_probe", helper)
    probe = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(probe)
    config = json.loads(probe.read(work / "probe-inputs.json", 8 * 1024**2))
    site = Path(config["site"]).resolve(strict=True)
    require(Path(config["workspace"]).resolve() == work and Path(config["prefix"]).resolve() == Path(sys.prefix).resolve()
            and site.is_relative_to(kit / "cli/environment"), "Unexpected installed profile")
    wrappers = {name: probe.read(work / "expected-console-scripts" / name, 65536)
                for name in config["expected"]["scripts"]}

    def audit():
        require(probe.audit(config["prefix"], site, config["expected"], config["baseline"], wrappers)
                == approval["sdk"]["inventory"], "Offline SDK installation changed")
        require(probe.check_imports(site, config["expected"]) == approval["sdk"]["imports"],
                "Unexpected SDK import origin")

    cli = json.loads(probe.read(kit / "cli/acceptance.json"))
    semantic = json.loads(probe.read(output / "installed-linux-capture/semantic.json"))
    module = output / "verified-linux-semantic/_rentgen_semantic.so"
    digest = semantic["module_sha256"]
    require(probe.sha(probe.canonical(cli)) == approval["cli_receipt_sha256"]
            and semantic["source_commit"] == source == cli["source_commit"] and tree == cli["source_tree"]
            and semantic["wheel_sha256"] == cli["wheel"]["sha256"] and probe.sha(probe.read(module)) == digest,
            "Development module and installed CLI do not share the same source and wheel")
    audit()
    cache = work / "native-query-cache"
    cache.mkdir(mode=0o700)
    evidence = asyncio.run(exercise(probe, config, module, digest, cache))
    audit()
    require(probe.sha(probe.read(module)) == digest, "Development module changed")
    with (output / "installed-source-queries.json").open("x", encoding="ascii") as report:
        json.dump(dict(schema=1, source_commit=source, source_tree=tree, module_sha256=digest,
                       wheel_sha256=semantic["wheel_sha256"], archive_sha256=approval["archive"]["sha256"],
                       installed_inventory=approval["sdk"]["inventory"]["verified_inventory_sha256"],
                       mcp=approval["sdk"]["imports"]["mcp_version"], development_only=True, **evidence), report)


if __name__ == "__main__":
    main()
