"""Exercise the optional Rust module against the installed offline SDK and CLI.

The development module and this result are separate from the candidate kit.
Run only after its isolated fixture, from the same job and installed venv.
"""
import asyncio
import base64
from contextlib import contextmanager, ExitStack
import ctypes
from datetime import timedelta
import json
import os
from pathlib import Path
import stat
import struct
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


# Linux inotify on regular files. Success requires a complete ordered pass
# through both inputs and outputs of capture, including the unrequested files.
# No PID is supplied. Only one request may touch this private fixture at a time.
IN_ACCESS, IN_CLOSE_NOWRITE, IN_OPEN = 0x01, 0x10, 0x20
IN_MODIFY, IN_ATTRIB, IN_CLOSE_WRITE = 0x02, 0x04, 0x08
IN_DELETE_SELF, IN_MOVE_SELF, IN_DONT_FOLLOW = 0x400, 0x800, 0x02000000
EVENT = struct.Struct("=iIII")


def _private_stamp(info):
    require(stat.S_ISREG(info.st_mode) and info.st_nlink == 1
            and info.st_uid == os.geteuid() and stat.S_IMODE(info.st_mode) == 0o600 and info.st_size > 0,
            "Expected a private, nonempty retained file")
    return info.st_dev, info.st_ino, info.st_size, info.st_mtime_ns, info.st_ctime_ns


def _stamp(path):
    info = path.lstat()
    require(path.resolve(strict=True) == path, "Unexpected retained file alias")
    return _private_stamp(info)


@contextmanager
def _damaged_source(path, stamp, original):
    """Flip one byte of a verified disposable input, then restore the pinned inode."""
    require(_stamp(path) == stamp and len(original) == stamp[2], "Unexpected damage target")
    fd = os.open(path, os.O_RDWR | os.O_NOFOLLOW | os.O_CLOEXEC | os.O_NONBLOCK | os.O_NOCTTY)
    try:
        def contents():
            return os.pread(fd, len(original) + 1, 0)

        require(_private_stamp(os.fstat(fd)) == stamp and contents() == original, "Damage target changed")
        changed = bytes([original[0] ^ 1]) + original[1:]
        try:
            require(os.pwrite(fd, changed[:1], 0) == 1, "Could not change the fixture byte")
            os.fsync(fd)
            require(contents() == changed and _stamp(path) == _private_stamp(os.fstat(fd)),
                    "Damaged input differs from the fixture")
            yield
        finally:
            # Never reopen the name for writing or overwrite an unrelated edit.
            if contents() == changed:
                require(_private_stamp(os.fstat(fd))[:3] == stamp[:3], "Unsafe fixture restoration")
                require(os.pwrite(fd, original[:1], 0) == 1, "Could not restore the fixture byte")
                os.fsync(fd)
            require(contents() == original and _stamp(path) == _private_stamp(os.fstat(fd)),
                    "Restored input differs from the fixture")
    finally:
        os.close(fd)


def _retained_files(probe, fixture, snapshot, images):
    """Bind the eight files to this capture before any watches are armed."""
    root = probe.generation(fixture, snapshot)
    require(root.resolve(strict=True) == root, "Unexpected generation alias")
    manifest = probe.read(root / "manifest.json", 1024**2)
    require(probe.sha(manifest) == snapshot, "Unexpected retained manifest digest")
    document = json.loads(manifest)
    entries = [(row["layer_id"], row["relative_path"], row["raw_sha256"]) for row in document["source"]["entries"]]
    require(document["project_id"] == fixture["project_id"] and len(images) == 4
            and entries == [("base", path, probe.sha(images[path])) for path in sorted(images)],
            "Unexpected retained source inventory")
    derived = document["derived_inputs"]
    require([row["relative_path"] for row in derived] == ["inputs/callgraph.ndjson", "inputs/scanner-coverage.json"]
            and document["graph"]["relative_path"] == "graph.sqlite3", "Unexpected retained graph inventory")
    # This is the copy order in _PosixSnapshotSession.__enter__.
    files = [("manifest.json", snapshot)]
    files.extend(("sources/base/" + path, probe.sha(images[path])) for path in sorted(images))
    files.extend((row["relative_path"], row["raw_sha256"]) for row in derived)
    files.append(("graph.sqlite3", document["graph"]["raw_sha256"]))
    bound = {}
    for relative, digest in files:
        path = root / relative
        before = _stamp(path)
        require(probe.sha(probe.read(path, 8 * 1024**2)) == digest and _stamp(path) == before, "Retained input changed")
        bound[path] = before
    return bound


def _events(fd):
    result = []
    while True:
        try:
            raw = os.read(fd, 65536)
        except BlockingIOError:
            return result
        require(raw and len(raw) % EVENT.size == 0 and len(result) + len(raw) // EVENT.size <= 4096,
                "Invalid or excessive inotify data")
        for watch, mask, cookie, size in EVENT.iter_unpack(raw):
            # Reject every unrequested event, notably IN_Q_OVERFLOW and IN_IGNORED.
            require(watch > 0 and mask in (IN_OPEN, IN_ACCESS, IN_CLOSE_NOWRITE) and not cookie and not size,
                    "Lost or unexpected retained file event")
            result.append((watch, mask))


def _count_cycles(watches, events):
    """Consecutive ACCESS events can coalesce. Neither reads nor bytes are counted."""
    require(watches and len(set(watches)) == len(watches), "Invalid watched file sequence")
    stream = iter(events)
    closed = 0
    for opening in stream:
        watch = watches[closed % len(watches)]
        require(opening == (watch, IN_OPEN) and next(stream, None) == (watch, IN_ACCESS),
                "Unexpected retained open or missing access")
        closing = next(stream, None)
        while closing == (watch, IN_ACCESS):
            closing = next(stream, None)
        require(closing == (watch, IN_CLOSE_NOWRITE), "Missing or out-of-order retained close")
        closed += 1
    require(closed % len(watches) == 0, "Incomplete retained file cycle")
    return closed // len(watches)


@contextmanager
def _watch_cycles(generations):
    """One shared queue also detects reads from the other retained generation."""
    require(sys.platform == "linux" and len(generations) == 2, "Expected two private Linux generations")
    library = ctypes.CDLL(None, use_errno=True)
    init, add = library.inotify_init1, library.inotify_add_watch
    init.argtypes, init.restype = [ctypes.c_int], ctypes.c_int
    add.argtypes, add.restype = [ctypes.c_int, ctypes.c_char_p, ctypes.c_uint32], ctypes.c_int
    mask = (IN_OPEN | IN_ACCESS | IN_CLOSE_NOWRITE | IN_MODIFY | IN_ATTRIB | IN_CLOSE_WRITE
            | IN_DELETE_SELF | IN_MOVE_SELF | IN_DONT_FOLLOW)
    fd = init(os.O_NONBLOCK | os.O_CLOEXEC)
    if fd < 0:
        raise OSError(ctypes.get_errno(), "Cannot initialize retained file watches")
    try:
        watched, seen = {}, set()
        for snapshot, files in generations.items():
            watched[snapshot] = []
            for path, stamp in files.items():
                require(_stamp(path) == stamp, "Retained file changed before observation")
                watch = add(fd, os.fsencode(path), mask)
                if watch < 0:
                    raise OSError(ctypes.get_errno(), "Cannot add retained file watch")
                require(watch > 0 and watch not in seen, "Missing or duplicate retained file watch")
                seen.add(watch)
                watched[snapshot].append(watch)

        def count(snapshot=None, expected=0):
            require(all(_stamp(path) == stamp for files in generations.values() for path, stamp in files.items()),
                    "Retained file changed during observation")
            events = _events(fd)
            if snapshot is None:
                require(not events, "Retained file access outside a request")
                return
            cycles = _count_cycles(watched[snapshot], events)
            require(cycles == expected, f"Unexpected number of retained file cycles ({cycles}, expected {expected})")
            return cycles

        count()
        yield count
        count()
    finally:
        os.close(fd)


async def request(session, name, args, *, refused=None):
    reply = await session.call_tool(name, args, read_timeout_seconds=timedelta(seconds=60))
    return checked_reply(reply, name, refused=refused)


def checked_reply(reply, name, *, refused=None):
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


async def unrequested_source(probe, config, fixture, selected, native, snapshot, images):
    """Both readers must reject a changed binary even when returning only the caller."""
    files = _retained_files(probe, fixture, snapshot, images)
    target = probe.generation(fixture, snapshot) / "sources/base/fixture.bin"
    private = Path(config["workspace"]) / "native-source-queries/state/generations"
    require(target.is_relative_to(private) and target in files and probe.CALLER != "fixture.bin",
            "Expected the isolated, unrequested source")
    args = dict(project_id=fixture["project_id"], snapshot_id=snapshot, layer_id="base", relative_path=probe.CALLER)
    report = {}
    module, digest, cache = native
    before = cache_state(probe, cache)
    code = "SNAPSHOT_CORRUPT"
    with _damaged_source(target, files[target], images["fixture.bin"]):
        for mode, settings in (("plain", None), ("native", native)):
            flags = [] if settings is None else ["--semantic-module", module, "--semantic-sha256", digest]
            async with probe.server(config, fixture, scanner=False, native_sources=settings) as (session, _):
                mcp = await request(session, READ, args, refused=code)
                cli = probe.command(config, "source-read", *selected, *flags, "--snapshot", snapshot,
                                    "--layer", "base", "--path", probe.CALLER, "--base64", expected_error=code)
                require(set(cli) == {"error"} and cli["error"]["code"] == code and not cli["error"]["details"],
                        "Unexpected CLI corruption refusal")
                report[mode] = dict(cli=cli["error"]["code"], mcp=mcp)
    require(cache_state(probe, cache) == before, "Corruption refusal changed the semantic index")
    # The following measured replay rebinds every file and checks both answers.
    return dict(changed_bytes=1, restored=True, **report)


async def source_cycles(probe, config, fixture, selected, native, images, answers, query, set_access):
    """Replay the verified answers in ordinary installed processes with a fresh index."""
    generations = {pin: _retained_files(probe, fixture, pin, files) for pin, files in images.items()}
    old, new = generations
    width = len(generations[old])
    require(width == len(generations[new]) == 8, "Unexpected cycle inventory size")
    module, digest, original_cache = native
    cache = original_cache.with_name("native-cycle-cache")
    cache.mkdir(mode=0o700)

    async def compare(session, mode, snapshot, *, denied=False):
        expected = 0 if denied else {"plain": 1, "native": 1}[mode]
        refused = "PROJECT_FORBIDDEN" if denied else None
        flags = [] if mode == "plain" else ["--semantic-module", module, "--semantic-sha256", digest]
        refs = [row["ref"] for row in answers[snapshot][BATCH]["source_batch"]["sources"]]
        commands = [
            ("list", LIST, dict(kind="module", limit=1), ["source-list", "--kind", "module", "--limit", "1"]),
            ("read", READ, dict(layer_id="base", relative_path=probe.CALLER),
             ["source-read", "--layer", "base", "--path", probe.CALLER, "--base64"]),
        ]
        if mode != "plain":
            commands.extend([
                ("batch", BATCH, dict(refs=refs), ["source-batch", "--refs", json.dumps(refs)]),
                ("semantic", QUERY, query, ["semantic-query", "--semantic-cache", cache, "--query", query["query"],
                                           "--path", query["path"], "--name", query["name"]]),
            ])
        pin = dict(project_id=fixture["project_id"], snapshot_id=snapshot)
        observed = dict(cli={}, mcp={})
        for key, tool, args, command in commands:
            count()
            mcp = await request(session, tool, dict(pin, **args), refused=refused)
            sdk_cycles = count(snapshot, expected)
            count()
            cli = probe.command(config, *command, *selected, *flags, "--snapshot", snapshot, expected_error=refused)
            cli_cycles = count(snapshot, expected)
            if refused:
                require(mcp == refused and set(cli) == {"error"} and cli["error"]["code"] == refused
                        and not cli["error"]["details"], "Unexpected cycle refusal")
            elif tool == QUERY:
                # The SDK builds/updates the index first. The CLI then uses the warm cache.
                require(mcp == answers[snapshot]["mcp"] and cli == answers[snapshot]["cli"],
                        "Semantic replay differs from the checked generation")
            else:
                require(mcp == cli == answers[snapshot][tool], "Retained replay differs from the checked generation")
            observed["cli"][key] = cli_cycles
            observed["mcp"][key] = sdk_cycles
        return observed

    async def both(session, mode, *, denied=False):
        results = dict(cli={}, mcp={})
        for snapshot in (old, new):
            row = await compare(session, mode, snapshot, denied=denied)
            for channel, calls in row.items():
                for name, cycles in calls.items():
                    results[channel].setdefault(name, []).append(cycles)
        return results

    with _watch_cycles(generations) as count:
        async with probe.server(config, fixture, scanner=False) as (session, _):
            allowed = await both(session, "plain")
            set_access(False)
            try:
                forbidden = await both(session, "plain", denied=True)
            finally:
                set_access(True)
            regranted = await both(session, "plain")
        async with probe.server(config, fixture, scanner=False,
                                native_sources=(module, digest, cache)) as (session, _):
            accelerated = await both(session, "native")
            set_access(False)
            try:
                denied = await compare(session, "native", new, denied=True)
            finally:
                set_access(True)
    # Keep the original plain result for the older snapshot as a scalar.
    plain = {channel: {name: values[0] for name, values in calls.items()} for channel, calls in allowed.items()}
    return dict(method="linux-inotify", files_per_snapshot=width, native=accelerated, plain=plain, denied=denied,
                plain_by_snapshot=dict(snapshots=[old, new], allowed=allowed, denied=forbidden, regranted=regranted))


async def project_isolation(probe, config, module, digest):
    """Keep the one-project registry used for later cost measurements untouched."""
    from rentgen_core.access import principal_value
    from rentgen_core.local_identity import current_local_principal
    from rentgen_core.state import ProjectState

    a = probe.project(config, "source-isolation")
    work = a["registry"].parent
    reader, _, set_access = probe.diff_admin(config, a)
    # The administrator created by diff_admin owns B and grants read-only access.
    profile = work / "administrator/identity.json"
    admin = current_local_principal(identity_profile=profile)
    source, state = work / "source-b", work / "state-b"
    source.mkdir(mode=0o700)
    images = {"a": probe.IMAGES[probe.CALLEE], "b": b"Function Target() Export\nReturn 2;\nEndFunction\n"}
    require(images["a"] != images["b"], "Expected distinct modules at the same path")
    for relative, raw in {**probe.IMAGES, probe.CALLEE: images["b"]}.items():
        path = source / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(raw)
    other = probe.command(config, "project-register", "--registry", a["registry"], "--identity-profile", profile,
                          "--source-root", source, "--state-root", state, "--name", "Second SDK fixture")["project_id"]
    require(other != a["project_id"], "Expected separate registered projects")
    b = dict(registry=a["registry"], profile=profile, project_id=other, source=source, state=state / "state.sqlite3")
    projects = {"a": a, "b": b}
    heads, pins, selected, expected, references = {}, {}, {}, {}, {}
    for key, fixture in projects.items():
        base = dict(project_id=fixture["project_id"])
        async with probe.server(config, fixture) as (session, _):
            head = await probe.call(session, "rentgen_project_head", base)
            receipt = await probe.call(session, "rentgen_capture",
                                       dict(base, operation_id=str(uuid4()), expected_head=head))
        heads[key] = receipt["head"]
        snapshot = receipt["snapshot"]["snapshot_id"]
        pins[key] = dict(base, snapshot_id=snapshot)
        fixture["source"].rename(work / ("relocated-" + key))
        selected[key] = ["--registry", a["registry"], "--identity-profile", a["profile"],
                         "--project", fixture["project_id"]]
        raw = images[key]
        ref = dict(snapshot=dict(pins[key], manifest_hash=snapshot), layer_id="base",
                   relative_path=probe.CALLEE, raw_sha256=probe.sha(raw))
        expected[key] = dict(ref=ref, size_bytes=len(raw), raw_sha256=probe.sha(raw),
                             encoding="base64", data=base64.b64encode(raw).decode("ascii"))
        references[key] = work / (key + ".json")
    require(pins["a"]["snapshot_id"] != pins["b"]["snapshot_id"], "Expected different retained snapshots")
    b["profile"] = a["profile"]
    b_state = ProjectState(b["state"], other)
    with b_state.transaction(admin, write=True) as tx:
        tx.set_membership(reader, {"project:read"}, operation_id=str(uuid4()), expected_revision=tx.membership_revision())

    def membership():
        with b_state.transaction(admin) as tx:
            return tx.list_memberships()

    rights = membership()
    require([row["permissions"] for row in rights["memberships"] if row["principal"] == principal_value(reader)]
            == [["project:read"]], "Expected read-only access to the second project")
    cache = work / "cache"
    cache.mkdir(mode=0o700)
    listing = dict(kind="module", limit=1)
    list_args = ["--kind", "module", "--limit", "1"]
    location = dict(layer_id="base", relative_path=probe.CALLEE)
    cursors = {}
    foreign = expected["a"]["ref"]
    rebound = dict(foreign, snapshot=expected["b"]["ref"]["snapshot"])
    with (work / "rebound.json").open("xb") as stream:
        stream.write(probe.canonical(rebound))

    async def observe(native):
        flags = ["--semantic-module", module, "--semantic-sha256", digest] if native else []

        def cli(key, command, *args, refused=None):
            reply = probe.command(config, command, *selected[key], *flags, "--snapshot", pins[key]["snapshot_id"],
                                  *args, expected_error=refused)
            if refused is None:
                return reply
            require(set(reply) == {"error"} and not reply["error"]["details"], "Unexpected project refusal")
            return reply["error"]["code"]

        async def incompatible(session):
            # B is still readable. None of A's selectors can stand in for B's.
            target = pins["b"]
            cursor = await request(session, LIST, dict(target, **listing, cursor=cursors["a"]),
                                   refused="INVALID_SOURCE_CURSOR")
            cli("b", "source-list", *list_args, "--cursor", cursors["a"], refused=cursor)
            snapshot = await request(session, READ, dict(pins["a"], project_id=other, **location),
                                     refused="SNAPSHOT_NOT_FOUND")
            ref = cli("b", "source-read", "--source-ref-json", references["a"], "--base64",
                      refused="SOURCE_REF_MISMATCH")
            cli("b", "source-read", "--source-ref-json", work / "rebound.json", "--base64", refused=ref)
            controls = dict(cursor=cursor, mcp_snapshot=snapshot, cli_ref=ref)
            if native:
                controls["mcp_project"] = await request(session, READ, dict(pins["a"], **location),
                                                        refused="MCP_PROJECT_FORBIDDEN")
                controls["mcp_ref"] = await request(session, BATCH, dict(target, refs=[foreign]),
                                                    refused="MCP_PROJECT_FORBIDDEN")
                # Only B's selectors pass the MCP startup guard. The engine must
                # independently reject A's hash for the very same relative path.
                controls["batch_hash"] = await request(session, BATCH, dict(target, refs=[rebound]),
                                                       refused="SOURCE_REF_MISMATCH")
                cli("b", "source-batch", "--refs", json.dumps([rebound]), refused=controls["batch_hash"])
            return controls

        # Plain MCP changes selection per request. Native MCP is always pinned
        # to one project. Keep that session open while both CLIs cross the revocation.
        scopes = (("a",), ("b",)) if native else (("a", "b"),)
        result = dict(sessions=len(scopes), mcp={})
        last = {}
        for keys in scopes:
            settings = (module, digest, cache) if native else None
            async with probe.server(config, projects[keys[0]], scanner=False, native_sources=settings,
                                    shared_sources=not native) as (session, _):
                tools = TOOLS if native else (LIST, READ)
                require(sorted(t.name for t in (await session.list_tools()).tools) == sorted(tools),
                        "Unexpected project isolation tool inventory")
                for key in keys:
                    page = await request(session, LIST, dict(pins[key], **listing))
                    require(page == cli(key, "source-list", *list_args) and page["next_cursor"]
                            and len(page["entries"]) == 1 and page["entries"][0]["ref"] == expected[key]["ref"],
                            "Source page differs from the selected project")
                    require(cursors.setdefault(key, page["next_cursor"]) == page["next_cursor"],
                            "Project cursor changed across readers")
                    last[key] = cli(key, "source-list", *list_args, "--cursor", cursors[key])
                    caller = dict(expected[key]["ref"], relative_path=probe.CALLER,
                                  raw_sha256=probe.sha(probe.IMAGES[probe.CALLER]))
                    require(last[key]["next_cursor"] is None and len(last[key]["entries"]) == 1
                            and last[key]["entries"][0]["ref"] == caller, "Wrong final source page")
                    if native:
                        refs = [page["entries"][0]["ref"]]
                        batch = await request(session, BATCH, dict(pins[key], refs=refs))
                        require(batch == cli(key, "source-batch", "--refs", json.dumps(refs))
                                and batch["source_batch"]["sources"] == [expected[key]],
                                "Source batch differs from the selected project")
                    else:
                        with references[key].open("xb") as stream:
                            stream.write(probe.canonical(page["entries"][0]["ref"]))
                    result["mcp"][key] = []
                calls = dict(a=[], b=[])
                for revoked in (False, True, False):
                    if revoked:
                        set_access(False)
                    try:
                        for key in projects:
                            deny = "PROJECT_FORBIDDEN" if revoked and key == "a" else None
                            wanted = deny or expected[key]
                            if key in keys:
                                page = await request(session, LIST, dict(pins[key], **listing, cursor=cursors[key]),
                                                     refused=deny)
                                require(page == (deny or last[key]), "Source cursor crossed project boundaries")
                                read = await request(session, READ, dict(pins[key], **location), refused=deny)
                                require(read == wanted, "MCP returned the wrong project source")
                                result["mcp"][key].append(deny or "OK")
                            read = cli(key, "source-read", "--source-ref-json", references[key], "--base64", refused=deny)
                            require(read == wanted, "CLI returned the wrong project source")
                            calls[key].append(deny or "OK")
                        if revoked and "b" in keys:
                            result.update(await incompatible(session))
                    finally:
                        if revoked:
                            set_access(True)
                require(result.setdefault("cli", calls) == calls and membership() == rights,
                        "Project permissions or CLI responses changed across sessions")
        return result

    plain = await observe(False)
    native = await observe(True)
    require(not any(cache.iterdir()), "Source reads populated the semantic cache")
    for key, fixture in projects.items():
        require(not os.path.lexists(fixture["source"])
                and probe.command(config, "project-head", *selected[key]) == heads[key],
                "Project isolation changed a publication")
    return dict(plain=plain, native=native, same_path_distinct_bytes=True, read_only_b=True,
                heads_unchanged=True, sources_absent=True)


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
    answers = {old: {}, new: {}}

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
        answers[snapshot].setdefault("mcp" if channel.startswith("sdk-") else "cli", {"semantic": page})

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
        answers[snapshot].update({LIST: first, READ: rows[0], BATCH: batch})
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
    images = {old: probe.IMAGES, new: {**probe.IMAGES, probe.CALLER: second_caller}}
    corruption = await unrequested_source(probe, config, fixture, selected, native, new, images[new])
    cycles = await source_cycles(probe, config, fixture, selected, native, images, answers, query, set_access)
    require(not fixture["source"].exists() and probe.command(config, "project-head", *selected) == second["head"],
            "Retained reads altered the publication")
    isolation = await project_isolation(probe, config, restored, digest)
    return dict(observations=observed, source_cycles=cycles, unrequested_source=corruption, project_isolation=isolation,
                reauthorized=list(TOOLS),
                refused_cursor="INVALID_SOURCE_CURSOR", refused_pair="SOURCE_REF_MISMATCH",
                source_absent=True, head_unchanged=True,
                recovery=dict(cli_refused=cli_refused, sdk_refused=sdk_refused, cache_unchanged=True,
                              head_unchanged=True, changed_bytes=1, fresh_directory=True, restored_sha256=restored_sha),
                scanner_enabled_during_reads=False, output_scope_private=True, paired_modules=2)


def main():
    control = sys.argv[5:] == ["--measure-control"]
    measure = control or sys.argv[5:] == ["--measure-batch"]
    require(measure or len(sys.argv) == 5, "Unexpected installed SDK mode")
    output_arg, source, tree, bundle_sha = sys.argv[1:5]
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
    target = "installed-source-queries.json"
    with ExitStack() as installs:
        def install(name):
            return installs.enter_context(bundle.install(bundle_sha, work / name))

        if measure:
            path = "scripts/verification/installed_batch_cost.py"
            raw = verifier.source_bytes(source, path)
            meter = verifier.load_code("installed_batch_cost", verifier.ROOT / path, raw)
            prior = probe.read(output / target, 1024**2)
            binding = json.loads(prior)
            require(binding["bundle_sha256"] == bundle_sha and binding["source_commit"] == source
                    and binding["source_tree"] == tree and binding["module_sha256"] == digest
                    and binding["installed_inventory"] == bundle.binding["installed_inventory"],
                    "Installed query precondition differs")
            module, _ = install("native-module-control" if control else "native-module-batch")
            measurement = asyncio.run(meter.run(probe, config, module, digest, checked_reply, cache_state,
                                                files=64 if control else 1024))
            evidence = dict(meter_sha256=probe.sha(raw), queries_sha256=probe.sha(prior), measurement=measurement)
            target = "installed-batch-control.json" if control else "installed-batch-cost.json"
        else:
            cache = work / "native-query-cache"
            cache.mkdir(mode=0o700)
            evidence = asyncio.run(exercise(probe, config, install, digest, cache))
    audit()
    require(bundle.read(bundle_sha) == files, "Development bundle changed")
    with (output / target).open("x", encoding="ascii") as report:
        json.dump(dict(schema=1, source_commit=source, source_tree=tree, module_sha256=digest,
                       bundle_sha256=bundle_sha, release_authority=False,
                       notices_sha256=probe.sha(files[verifier.NOTICES]), cargo_lock_sha256=probe.sha(files["Cargo.lock"]),
                       manifest_sha256=bundle.binding["manifest_sha256"], acceptance_sha256=bundle.binding["acceptance_sha256"],
                       wheel_sha256=bundle.binding["wheel_sha256"], archive_sha256=bundle.binding["archive_sha256"],
                       installed_inventory=bundle.binding["installed_inventory"],
                       mcp=approval["sdk"]["imports"]["mcp_version"], development_only=True, **evidence), report)


if __name__ == "__main__":
    main()
