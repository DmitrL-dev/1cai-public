"""Exercise the optional Rust module against the installed offline SDK and CLI.

The development module and this result are separate from the candidate kit.
Run only after its isolated fixture, from the same job and installed venv.
"""
import asyncio
import base64
from contextlib import ExitStack
from datetime import timedelta
import json
import os
from pathlib import Path
import subprocess
import sys
from types import ModuleType
from uuid import uuid4


LIST = "rentgen_source_list"
READ = "rentgen_source_read"
BATCH = "rentgen_source_batch"
QUERY = "rentgen_semantic_query"
TOOLS = (LIST, READ, BATCH, QUERY)
UNAVAILABLE = "SEMANTIC_MODULE_UNAVAILABLE"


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


def cache_state(probe, cache):
    entries = list(cache.iterdir())
    require(any(path.suffix == ".rgs" for path in entries), "Missing warm semantic index")
    directory = cache.lstat()
    state = {".": (directory.st_dev, directory.st_ino, directory.st_mtime_ns, directory.st_ctime_ns)}
    for path in entries:
        info = path.lstat()
        state[path.name] = (info.st_dev, info.st_ino, info.st_mtime_ns, info.st_ctime_ns,
                            probe.sha(probe.read(path, 1024**2)))
    return state


async def exercise(probe, config, install, digest, cache):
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
    module, damage = install("native-module-first")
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

    def cli_index(snapshot, *, refused=None):
        reply = probe.command(config, "semantic-query", *selected, *flags, "--snapshot", snapshot,
                              "--semantic-cache", cache, "--query", "references", "--path", query["path"],
                              "--name", query["name"], expected_error=refused)
        if refused is not None:
            require(set(reply) == {"error"} and reply["error"]["code"] == refused
                    and reply["error"]["details"] == {}, "Unexpected CLI refusal payload")
            return refused
        return reply["semantic"]

    # The first SDK child has exited. Damage only its private, single-link
    # installation, keeping the digest, retained snapshot and warm cache fixed.
    warm = cache_state(probe, cache)

    def unchanged():
        require(probe.command(config, "project-head", *selected) == second["head"]
                and cache_state(probe, cache) == warm, "Refusal changed the publication or index")

    unchanged()
    damage()
    cli_refused = cli_index(old, refused=UNAVAILABLE)
    unchanged()
    async with probe.server(config, fixture, scanner=False, native_sources=native) as (session, _):
        sdk_refused = await request(session, QUERY, dict(base, snapshot_id=old, **query), refused=UNAVAILABLE)
    unchanged()

    restored, _ = install("native-module-restored")
    restored_sha = probe.sha(probe.read(restored))
    require(restored.parent != module.parent and not restored.samefile(module) and restored_sha == digest,
            "Recovery must use a fresh installation of the pinned module")
    flags = ["--semantic-module", restored, "--semantic-sha256", digest]
    native = (restored, digest, cache)
    unchanged()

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
                recovery=dict(cli_refused=cli_refused, sdk_refused=sdk_refused, cache_unchanged=True,
                              head_unchanged=True, changed_bytes=1, fresh_directory=True, restored_sha256=restored_sha),
                scanner_enabled_during_reads=False, output_scope_private=True, paired_modules=2)


def main():
    output_arg, source, tree, bundle_sha = sys.argv[1:]
    output = Path(output_arg)
    kit = output / "installed-owned-linux"
    work = kit / "sdk-work"
    require(sys.flags.isolated and sys.dont_write_bytecode and Path(sys.prefix).resolve() == kit / "cli/environment"
            and Path(sys.pycache_prefix).resolve() == work / "unused-bytecode"
            and source == os.environ["GITHUB_SHA"] and len(source) == 40 and all(c in "0123456789abcdef" for c in source),
            "Installed SDK prerequisites differ")
    verifier = ModuleType("installed_semantic_bundle")
    verifier.__file__ = str(Path(__file__).absolute().with_name("installed_semantic_bundle.py"))
    raw = subprocess.check_output(["git", "--no-replace-objects", "show",
                                   source + ":scripts/verification/installed_semantic_bundle.py"],
                                  cwd=Path(__file__).absolute().parents[2], timeout=30)
    exec(compile(raw, verifier.__file__, "exec"), verifier.__dict__)
    bundle, approval, _, probe_raw = verifier.bind(output, source, tree)
    files = bundle.read(bundle_sha)
    probe = verifier.load_code("installed_sdk_probe", work / "probe.py", probe_raw)
    digest = probe.sha(files[verifier.MODULE])
    config_raw = probe.read(work / "probe-inputs.json", 8 * 1024**2)
    require(probe.sha(config_raw) == bundle.binding["probe_inputs_sha256"], "Installed probe configuration changed")
    config = bundle.kit.parse_json(config_raw)
    site = kit / "cli/environment/lib/python3.11/site-packages"
    require(config["workspace"] == str(work) and config["prefix"] == str(kit / "cli/environment")
            and config["bytecode_prefix"] == str(work / "unused-bytecode")
            and config["site"] == str(site) and site.resolve(strict=True) == site
            and config["scanner"] == str(kit / "kit/bin/bsl-scan-owned-linux")
            and config["scanner_sha256"] == approval["scanner"]["sha256"], "Unexpected installed profile")
    wrappers = {}
    for name in config["expected"]["scripts"]:
        bundle.kit.safe_name(name)
        require("/" not in name, "Unexpected installed script path")
        wrappers[name] = probe.read(work / "expected-console-scripts" / name, 65536)

    def audit():
        require(probe.audit(config["prefix"], site, config["expected"], config["baseline"], wrappers)
                == approval["sdk"]["inventory"], "Offline SDK installation changed")
        require(probe.check_imports(site, config["expected"]) == approval["sdk"]["imports"],
                "Unexpected SDK import origin")

    audit()
    cache = work / "native-query-cache"
    cache.mkdir(mode=0o700)
    with ExitStack() as installs:
        def install(name):
            return installs.enter_context(bundle.install(bundle_sha, work / name))

        evidence = asyncio.run(exercise(probe, config, install, digest, cache))
    audit()
    require(bundle.read(bundle_sha) == files, "Development bundle changed")
    with (output / "installed-source-queries.json").open("x", encoding="ascii") as report:
        json.dump(dict(schema=1, source_commit=source, source_tree=tree, module_sha256=digest,
                       bundle_sha256=bundle_sha, release_authority=False,
                       notices_sha256=probe.sha(files[verifier.NOTICES]), cargo_lock_sha256=probe.sha(files["Cargo.lock"]),
                       manifest_sha256=bundle.binding["manifest_sha256"], acceptance_sha256=bundle.binding["acceptance_sha256"],
                       wheel_sha256=bundle.binding["wheel_sha256"], archive_sha256=bundle.binding["archive_sha256"],
                       installed_inventory=bundle.binding["installed_inventory"],
                       mcp=approval["sdk"]["imports"]["mcp_version"], development_only=True, **evidence), report)


if __name__ == "__main__":
    main()
