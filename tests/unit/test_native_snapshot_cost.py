"""Optional process measurements on reviewed checkouts and disposable fixtures."""
import base64
from contextlib import contextmanager
from dataclasses import asdict, replace
from hashlib import sha256
import json
import os
from pathlib import Path
import shutil
import statistics
import sys
from tempfile import TemporaryDirectory
from uuid import uuid4

import pytest

from project_access_test_support import grant_membership
from rentgen_core import draft_editing
from rentgen_core.sources import SourceRef
from test_git_module_review_cost import measure
from test_posix_snapshot_session import make_generation, MODULE, PROJECT
from test_retained_git_base import draft_side
from test_retained_git_plan import read, stable_hash, triple
from test_semantic_core import native, owned_installation, private_launcher


def extra():
    return {f"Templates/T{i:04}.xml": b"<text>" + b"x" * 8192 + b"</text>" for i in range(1021)}


# Diagnostic children only. Four timestamps around the real context manager,
# no I/O until it has closed. The uninstrumented pairs remain the primary cost.
SESSION_CLOCK = """import json, runpy, sys, time
sys.path.insert(0, sys.argv[1])
from rentgen_core._posix_snapshot_session import _PosixSnapshotSession as Session
output, detail, sys.argv = sys.argv[2], sys.argv[3], sys.argv[4:]
marks = []
events = []
parts = {}
def timed(method):
    def call(*args, **kwargs):
        events.append(method.__name__)
        marks.append(time.perf_counter_ns())
        result = method(*args, **kwargs)
        marks.append(time.perf_counter_ns())
        return result
    return call
Session.__enter__ = timed(Session.__enter__)
Session.__exit__ = timed(Session.__exit__)
if detail in ("parts", "opening"):
    from rentgen_core import _posix_snapshot_session as posix
    from rentgen_core._verified_graph import _VerifiedGraph
    # The retained session is synchronous and single-owner. Subtract work
    # counted by child callbacks, e.g. a checkpoint inside a source copy.
    accounted = 0
    active = []
    def observe(owner, attribute, label, *, inside=None):
        method = getattr(owner, attribute)
        row = parts.setdefault(label, {"calls": 0, "ns": 0})
        def measured(*args, **kwargs):
            global accounted
            if len(marks) != 1 or (inside is not None and inside not in active):
                return method(*args, **kwargs)
            nested = accounted
            start = time.perf_counter_ns()
            active.append(label)
            try:
                result = method(*args, **kwargs)
            finally:
                active.pop()
            elapsed = time.perf_counter_ns() - start - (accounted - nested)
            accounted += elapsed
            row["ns"] += elapsed
            row["calls"] += 1
            return result
        setattr(owner, attribute, measured)
    observe(Session, "_checkpoint", "checkpoint")
    observe(Session, "_copy", "copy")
    observe(Session, "_inventory", "inventory")
    observe(Session, "_prepare", "prepare")
    observe(posix, "parse_manifest", "manifest")
    observe(_VerifiedGraph, "__enter__", "graph")
    if detail == "opening":
        from rentgen_core import _posix_source_tree as tree
        from rentgen_core.authorization import StateTransaction
        observe(StateTransaction, "require_all", "permissions", inside="checkpoint")
        observe(tree.Directory, "verify", "directory")
        if sys.platform == "darwin":
            # The same helper also checks files. Count only callbacks made
            # inside the Rust check of the private part of a directory chain.
            observe(tree, "_private_darwin_acl", "host_acl", inside="private")
        original_init = tree.Directory.__init__
        def register(directory, *args, **kwargs):
            original_init(directory, *args, **kwargs)
            # Wrap existing bound methods. Do not bind a second chain or
            # retain descriptors beyond the original directory lifetime.
            if directory._verify_chain is not None:
                observe(directory, "_verify_chain", "chain", inside="directory")
            for name in ("_verify_private", "_verify_darwin"):
                if getattr(directory, name) is not None:
                    observe(directory, name, "private", inside="directory")
        tree.Directory.__init__ = register
try:
    runpy.run_path(sys.argv[0], run_name="__main__")
finally:
    with open(output, "x", encoding="utf-8") as target:
        json.dump({"marks": marks, "events": events, "parts": parts}, target)
"""


def batch_pairs(tmp_path, apps, roots, generation, runtime, paths, outputs, key, *, clock=None):
    refs = [asdict(SourceRef(generation.snapshot, "base", path, sha256(generation.contents[path]).hexdigest()))
            for path in paths]
    samples = []
    original_head = runtime.head(generation.principal, PROJECT)
    for trial in range(6):
        for name in (["previous", "after"] if trial % 2 == 0 else ["after", "previous"]):
            launcher, flags = apps[name]
            marks = tmp_path / f"session-{clock}-{key}-{trial}-{name}.json"
            probe = ["-c", SESSION_CLOCK, roots[name], marks, clock] if clock else []
            cost, response = measure([sys.executable, "-I", "-B", "-X", "utf8", *probe, launcher,
                "source-batch", "--registry", runtime.registry_path, "--project", PROJECT,
                "--snapshot", generation.snapshot.snapshot_id, *flags, "--refs", json.dumps(refs)], tmp_path)
            page = response["source_batch"]
            assert page == outputs.setdefault(key, page)
            assert page["snapshot"] == generation.snapshot.snapshot_id
            assert [s["ref"] for s in page["sources"]] == refs
            assert page["total_bytes"] == sum(len(generation.contents[p]) for p in paths)
            for item in page["sources"]:
                raw = generation.contents[item["ref"]["relative_path"]]
                assert base64.b64decode(item["data"], validate=True) == raw
                assert item["raw_sha256"] == sha256(raw).hexdigest() and item["size_bytes"] == len(raw)
            if clock:
                diagnostic = json.loads(marks.read_text(encoding="utf-8"))
                assert diagnostic["events"] == ["__enter__", "__exit__"]
                start, entered, closing, closed = diagnostic["marks"]
                assert start < entered < closing < closed and closed - start < cost["ns"]
                cost.update(enter_ns=entered-start, active_ns=closing-entered, exit_ns=closed-closing)
                parts = diagnostic["parts"]
                if clock == "parts":
                    assert all(row["ns"] > 0 and row["calls"] > 0 for row in parts.values())
                    assert parts["inventory"]["calls"] == 2
                    assert parts["copy"]["calls"] >= len(generation.contents) + 2
                    assert parts["checkpoint"]["calls"] >= 2 * parts["copy"]["calls"]
                    assert all(parts[k]["calls"] == 1 for k in ("prepare", "graph", "manifest"))
                    rest = cost["enter_ns"] - sum(row["ns"] for row in parts.values())
                    assert rest > 0
                    cost.update(parts=parts, other_ns=rest)
                else:
                    assert parts == {}
            samples.append(dict(trial=trial+1, name=name, **cost))
    assert runtime.head(generation.principal, PROJECT) == original_head
    return samples


def load_cost(root, flags, tmp_path):
    # Same isolated interpreter and CLI imports, with no snapshot or database.
    probe = """import json, sys
from pathlib import Path
sys.path.insert(0, sys.argv[1])
from rentgen_core import cli, local
if len(sys.argv) > 2:
    mod = local._semantic_module(Path(sys.argv[3]), sys.argv[5])
    assert mod.ABI == 1 and hasattr(mod, 'Checkpoints')
print(json.dumps({'result': len(sys.argv) > 2}))
"""
    cost, loaded = measure([sys.executable, "-I", "-B", "-X", "utf8", "-c", probe, root, *flags], tmp_path)
    assert loaded is bool(flags)
    return cost


@contextmanager
def staged_module(root, module, checkout, flags):
    # Only the disposable directory changes. Never replace a checkout,
    # its installed library, or the original launcher.
    root.symlink_to(checkout, target_is_directory=True)
    try:
        assert root.resolve(strict=True) == checkout
        with module.open("xb") as target, Path(flags[1]).open("rb") as source:
            shutil.copyfileobj(source, target)
        try:
            assert sha256(module.read_bytes()).hexdigest() == flags[3]
            yield [flags[0], module, flags[2], flags[3]]
            assert sha256(module.read_bytes()).hexdigest() == flags[3]
        finally:
            module.unlink()
    finally:
        root.unlink()


def source_queries(tmp_path, apps, roots, generation, runtime, ref, saved_ref):
    """Count full sessions separately from the fresh, uninstrumented process pairs."""
    commands = {
        "read": ["source-read", "--layer", "base", "--path", MODULE, "--base64"],
        "reference": ["source-read", "--source-ref-json", saved_ref, "--base64"],
        "list": ["source-list", "--kind", "module", "--limit", "1"],
    }
    common = ["--registry", runtime.registry_path, "--project", PROJECT,
              "--snapshot", generation.snapshot.snapshot_id]
    answers, counts, samples, cross_read = {}, [], [], {}

    def call(launcher, flags, key, *probe):
        cost, result = measure([sys.executable, "-I", "-B", "-X", "utf8", *probe, launcher,
                                *commands[key], *common, *flags], tmp_path)
        if key == "list":
            assert len(result["entries"]) == 1 and result["next_cursor"]
            entry = result["entries"][0]["ref"]
            assert entry["snapshot"] == asdict(generation.snapshot)
            assert entry["raw_sha256"] == sha256(generation.contents[entry["relative_path"]]).hexdigest()
        else:
            assert result["ref"] == asdict(ref)
            assert base64.b64decode(result["data"], validate=True) == generation.contents[MODULE]
        assert result == answers.setdefault("list" if key == "list" else "read", result)
        return cost, result

    # Neither changing just the host nor changing just the module opts in.
    for host in ("previous", "after"):
        for plugin in ("previous", "after"):
            row = dict(host=host, plugin=plugin)
            expected = 1 if host == plugin == "after" else 2
            for key in commands:
                output = tmp_path / f"source-{host}-{plugin}-{key}.json"
                _, result = call(apps[host][0], apps[plugin][1], key, "-c", SESSION_CLOCK,
                                 roots[host], output, "session")
                if key == "read" and host != plugin:
                    cross_read[host] = stable_hash(result)
                trace = json.loads(output.read_bytes())
                assert trace["events"] == ["__enter__", "__exit__"] * expected
                marks = trace["marks"]
                assert len(marks) == 4 * expected and all(a < b for a, b in zip(marks, marks[1:]))
                row[key] = len(marks) // 4
            counts.append(row)

    # The same final library, launcher, source path and module path on both
    # sides. Alternate which host goes first and which operation is first.
    with TemporaryDirectory(dir=tmp_path) as scratch:
        folder = Path(scratch)
        root, module = folder / "src", folder / "_rentgen_semantic.so"
        launcher = private_launcher(folder, root=root)
        for trial in range(1, 7):
            keys = ("read", "list") if trial in (1, 4, 5) else ("list", "read")
            for host in (("previous", "after") if trial % 2 else ("after", "previous")):
                with staged_module(root, module, roots[host], apps["after"][1]) as flags:
                    calls = {key: call(launcher, flags, key)[0] for key in keys}
                    samples.append(dict(trial=trial, name=host, library=flags[3], calls=calls))
    return counts, samples, {key: stable_hash(value) for key, value in answers.items()}, cross_read


def read_layout_pairs(tmp_path, apps, roots, generation, runtime, expected):
    """Linux control. Both builds occupy each CLI, source and extension path."""
    samples = []
    original_head = runtime.head(generation.principal, PROJECT)
    # Each row is paired at the exact same paths. Across six trials each
    # build runs first three times in each layout, with the layouts swapped.
    with TemporaryDirectory(dir=tmp_path) as scratch:
        base = Path(scratch)
        (base / "src").mkdir()
        (base / "previous").mkdir()
        (base / "previous-module").mkdir()
        for trial in range(6):
            for layout in (["short", "long"] if trial % 2 == 0 else ["long", "short"]):
                short = layout == "short"
                root = base / "src" / ("current" if short else "previous")
                folder = base if short else base / "previous"
                launcher = private_launcher(folder, root=root)
                module = (base if short else base / "previous-module") / "_rentgen_semantic.so"
                names = ["previous", "after"]
                if (trial % 4 in (1, 2)) == short:
                    names.reverse()
                for name in names:
                    _, flags = apps[name]
                    with staged_module(root, module, roots[name], flags) as args:
                        startup = load_cost(root, args, tmp_path)
                        cost, source = measure([sys.executable, "-I", "-B", "-X", "utf8", launcher,
                            "source-read", "--registry", runtime.registry_path, "--project", PROJECT,
                            "--snapshot", generation.snapshot.snapshot_id, *args, "--layer", "base",
                            "--path", MODULE, "--base64"], tmp_path)
                        assert source == expected
                        samples.append(dict(trial=trial+1, layout=layout, name=name, library=args[3],
                                            calls=dict(startup=startup, read=cost)))
    assert runtime.head(generation.principal, PROJECT) == original_head
    return samples


@native
@pytest.mark.skipif(not os.getenv("RENTGEN_BUILD_REPLAY"), reason="Four Linux builds on one runner required")
def test_linux_module_rebuild(tmp_path, monkeypatch, make_generation):
    """Match both launch layouts using the same Python tree and authenticated snapshot."""
    base = Path(os.environ["RENTGEN_BUILD_REPLAY"]).resolve(strict=True)
    root = Path(__file__).resolve().parents[2]
    assert sys.platform == "linux" and not list((root / "rentgen_core").rglob("*.pyc"))
    g, runtime, (lib, digest, _) = owned_installation(tmp_path, monkeypatch, make_generation, extra())
    assert len(g.contents) == 1024 and lib == base / "mapped-root" / "_rentgen_semantic.so"
    original = g.contents[MODULE]
    ref = SourceRef(g.snapshot, "base", MODULE, sha256(original).hexdigest())
    launcher = private_launcher(tmp_path, root=root)
    _, expected = measure([sys.executable, "-I", "-B", "-X", "utf8", launcher, "source-read",
                           "--registry", runtime.registry_path, "--project", PROJECT,
                           "--snapshot", g.snapshot.snapshot_id, "--semantic-module", lib,
                           "--semantic-sha256", digest, "--layer", "base", "--path", MODULE, "--base64"], tmp_path)
    assert expected["ref"] == asdict(ref) and base64.b64decode(expected["data"], validate=True) == original
    samples, builds = [], {}
    for checkout in ("root", "nested"):
        apps = {}
        for side, mode in (("previous", "raw"), ("after", "mapped")):
            key = f"{mode}-{checkout}"
            module = base / key / "_rentgen_semantic.so"
            identity = sha256(module.read_bytes()).hexdigest()
            assert (identity == digest) == (mode == "mapped")
            builds[key] = identity
            apps[side] = (launcher, ["--semantic-module", module, "--semantic-sha256", identity])
        rows = read_layout_pairs(tmp_path, apps, {k: root for k in apps}, g, runtime, expected)
        assert len(rows) == 24
        samples.extend(dict(checkout=checkout, **row) for row in rows)
    assert builds["raw-root"] != builds["raw-nested"]
    assert not list((root / "rentgen_core").rglob("*.pyc"))
    with (base / "runtime.json").open("x") as out:
        json.dump(dict(builds=builds, files=len(g.contents), snapshot=g.snapshot.snapshot_id,
                       read=stable_hash(expected), layout_samples=samples), out)


TEMPLATE_COST = """import json, sys
from pathlib import Path
sys.path.insert(0, sys.argv[1])
from rentgen_core.context import Principal
from rentgen_core.errors import CoreError
from rentgen_core.local import LocalRuntime
runtime = LocalRuntime(Path(sys.argv[2]))
ctx = runtime.state_context(Principal("reader", "local_os"), sys.argv[3])
config = (Path(sys.argv[4]), sys.argv[5], None)
manifest, archive, callsite, declaration = json.loads(sys.argv[6])
options = {"template_pin": tuple(declaration), "callsite": tuple(callsite)}
try:
    if sys.argv[7] in {"duplicate_review", "unsupported_reopen"}:
        # An unsupported operation must be refused before interpreting the pair.
        pin = (sys.argv[8], archive[1], archive[3])
        if sys.argv[7] == "unsupported_reopen":
            options.update(tool_pins=("1" * 64, "2" * 64), expect_review_id="3" * 64)
        reply = runtime.owned_review(ctx, config, pin, pin, archive=archive[0], manifest_sha256=archive[2],
                                     profile="", changed=b"", identical=b"", **options)
    elif sys.argv[7] in {"archive", "prior_archive"}:
        reply = runtime.owned_archive(ctx, sys.argv[8], config, *archive, **options)
    else:
        reply = runtime.owned_component(ctx, sys.argv[8], config, *manifest, **options)
except CoreError as error:
    if sys.argv[7] not in {"duplicate_review", "unsupported_reopen"}:
        raise
    reply = {"refused": error.code}
print(json.dumps({"result": reply}))
"""


def template_pairs(tmp_path, apps, roots, monkeypatch, make_generation):
    from test_native_owned_component import (
        ARCHIVE, BSL, CALLER, LIBRARY, MANIFEST, SCHEMA_XML, SINGLE, TEMPLATE_ID, TEMPLATE_XML, digest, owned_zip,
    )
    binary = Path(os.environ["RENTGEN_OWNED_DELIVERY"]).read_bytes()
    data = extra()
    payload = owned_zip(binary, compressed=True)
    for _ in range(5):
        data.popitem()
    data.update({CALLER: BSL, MANIFEST: SINGLE, LIBRARY: binary, TEMPLATE_XML: SCHEMA_XML, ARCHIVE: payload})
    folder = tmp_path / "component"
    folder.mkdir()
    g, runtime, _ = owned_installation(folder, monkeypatch, make_generation, ("designer_xml", data))
    assert len(g.contents) == 1024
    head = runtime.head(g.principal, PROJECT)
    snapshot = g.snapshot.snapshot_id
    params = json.dumps([["base/" + MANIFEST, digest(SINGLE), digest(binary)],
                         ["base/" + ARCHIVE, digest(payload), digest(SINGLE), digest(binary)],
                         ["base/" + CALLER, digest(BSL), 9, 14], [digest(SCHEMA_XML), TEMPLATE_ID]])
    rows, outputs = [], {}
    # Three rotations and their reversals balance the order of each pair.
    order = ["previous", "after", "prior_archive", "archive"]
    with TemporaryDirectory(dir=folder) as scratch:
        root, module = Path(scratch) / "src", Path(scratch) / "_rentgen_semantic.so"
        def invoke(flags, mode):
            return measure([sys.executable, "-I", "-B", "-X", "utf8", "-c", TEMPLATE_COST,
                root, runtime.registry_path, PROJECT, module, flags[3], params, mode, snapshot], folder)

        for trial in range(6):
            shift = trial // 2
            sequence = order[shift:] + order[:shift]
            for name in (sequence if trial % 2 == 0 else reversed(sequence)):
                packed = name in {"prior_archive", "archive"}
                build = "previous" if name in {"previous", "prior_archive"} else "after"
                with staged_module(root, module, roots[build], apps[build][1]) as flags:
                    cost, reply = invoke(flags, name)
                    assert reply["snapshot_id"] == snapshot and reply["project_id"] == PROJECT
                    assert not reply["runtime_observed"] and not reply["analyzer_started"]
                    assert reply["callsite"]["confirmed"] is None and reply["selected"]["sha256"] == digest(binary)
                    assert reply["template_declaration"] == {"source": "base/" + TEMPLATE_XML, "name": "Delivery",
                        "uuid": TEMPLATE_ID, "raw_sha256": digest(SCHEMA_XML),
                        "source_format": "designer_xml", "payload_verified": packed}
                    if packed:
                        assert reply["archive"] == {"source": "base/" + ARCHIVE, "raw_sha256": digest(payload),
                            "bytes": len(payload), "manifest_member": "MANIFEST.XML", "component_member": "delivery.so"}
                    else:
                        assert "archive" not in reply and reply["manifest"] == "base/" + MANIFEST
                    assert reply == outputs.setdefault("archive" if packed else "unpacked", reply)
                    rows.append(dict(trial=trial+1, name=name, library=flags[3], **cost))
        # The timing baseline supports review. An identical pair must reach
        # reference validation. A pre-review module must fail earlier.
        with staged_module(root, module, roots["after"], apps["previous"][1]) as flags:
            assert invoke(flags, "after")[1] == outputs["unpacked"]
            assert invoke(flags, "archive")[1] == outputs["archive"]
            previous = invoke(flags, "duplicate_review")[1]
            assert previous == {"refused": "SOURCE_REF_MISMATCH"}
            reopen = invoke(flags, "unsupported_reopen")[1]
            assert reopen == {"refused": "SEMANTIC_MODULE_UNAVAILABLE"}
        old_path = Path(os.environ["RENTGEN_CHECKPOINT_LEGACY_MODULE"]).resolve(strict=True)
        old_digest = sha256(old_path.read_bytes()).hexdigest()
        assert old_digest not in {apps[name][1][3] for name in ("previous", "after")}
        old_flags = ["--semantic-module", old_path, "--semantic-sha256", old_digest]
        with staged_module(root, module, roots["after"], old_flags) as flags:
            assert invoke(flags, "after")[1] == outputs["unpacked"]
            assert invoke(flags, "archive")[1] == outputs["archive"]
            legacy = invoke(flags, "duplicate_review")[1]
            assert legacy == {"refused": "SEMANTIC_MODULE_UNAVAILABLE"}
    assert runtime.head(g.principal, PROJECT) == head
    for field in ("selected", "callsite"):
        assert outputs["archive"][field] == outputs["unpacked"][field]
    assert outputs["archive"]["selected"]["manifest_sha256"] == digest(SINGLE)
    return dict(files=len(g.contents), snapshot=snapshot, binary=digest(binary), samples=rows,
                payload=digest(payload), manifest=digest(SINGLE), archive_bytes=len(payload),
                legacy_source=os.environ["LEGACY"], legacy_library=old_digest, previous_review=previous["refused"],
                previous_reopen=reopen["refused"],
                old_module=dict(declaration_unchanged=True, archive_unchanged=True, review=legacy["refused"]),
                outputs={k: stable_hash(v) for k, v in outputs.items()})


@native
@pytest.mark.skipif(os.getenv("RENTGEN_CHECKPOINT_STRESS") != "1", reason="Large retained draft with explicit host policy")
def test_large_draft_under_repeated_io_checks(tmp_path, monkeypatch, make_generation):
    data = extra()
    local = b"Procedure Caller() Export\n// local\nCallee.Target();\nEndProcedure\n"
    pair = triple(tmp_path, monkeypatch, make_generation, extra=data, local={**data, MODULE: local})
    plan = read(pair)
    pair.runtime = replace(pair.runtime, snapshot_core=(pair.params["semantic_module"], pair.params["semantic_sha256"]))
    side, saved, raw = draft_side(pair, content=local)
    assert pair.git("rev-parse", side["draft_commit"] + "^{tree}") == plan["current"]["tree"]
    assert plan["plan"]["total_paths"] == 1024 and saved["revision"] == 1 and raw == local
    assert plan["base"]["files"] == plan["current"]["files"] == plan["upstream"]["files"] == 1024
    print("same tree", plan["current"]["tree"], "inputs", saved["proposal_content_id"])


@native
@pytest.mark.skipif(not os.getenv("RENTGEN_CHECKPOINT_CONTROL_ROOT"), reason="A reviewed control checkout is required")
def test_same_cli_read_and_saved_bytes_on_a_full_snapshot(tmp_path, monkeypatch, make_generation):
    g, runtime, (lib, digest, _) = owned_installation(tmp_path, monkeypatch, make_generation, extra())
    with g.state.transaction(g.owner, write=True) as tx:
        grant_membership(tx, g.principal, {"project:read", "source:edit"})
    control = Path(os.environ["RENTGEN_CHECKPOINT_CONTROL_ROOT"]).resolve(strict=True)
    old = tmp_path / "earlier"
    old.mkdir()
    apps = {"before": (private_launcher(old, root=control), []),
            "after": (private_launcher(tmp_path), ["--semantic-module", lib, "--semantic-sha256", digest])}
    roots = {"before": control, "after": Path(__file__).resolve().parents[2]}
    previous_digest = None
    if os.getenv("RENTGEN_CHECKPOINT_PREVIOUS_ROOT"):
        previous = Path(os.environ["RENTGEN_CHECKPOINT_PREVIOUS_ROOT"]).resolve(strict=True)
        module = Path(os.environ["RENTGEN_CHECKPOINT_PREVIOUS_MODULE"]).resolve(strict=True)
        previous_digest = sha256(module.read_bytes()).hexdigest()
        assert previous_digest != digest
        directory = tmp_path / "previous"
        directory.mkdir()
        roots["previous"] = previous
        apps["previous"] = (private_launcher(directory, root=previous),
                            ["--semantic-module", module, "--semantic-sha256", previous_digest])
    original = g.contents[MODULE]
    ref = SourceRef(g.snapshot, "base", MODULE, sha256(original).hexdigest())
    saved_ref = tmp_path / "ref.json"
    saved_ref.write_text(json.dumps(asdict(ref)), encoding="utf-8")
    ctx = runtime.state_context(g.principal, PROJECT)
    original_head = runtime.head(g.principal, PROJECT)
    assert len(g.contents) == 1024
    cross_read, query_outputs, session_counts, shared_samples = {}, {}, [], []
    if previous_digest:
        session_counts, shared_samples, query_outputs, cross_read = source_queries(
            tmp_path, apps, roots, g, runtime, ref, saved_ref)
        assert runtime.head(g.principal, PROJECT) == original_head
    samples, outputs, drafts = [], {}, set()
    order = ["before", "previous", "after"] if previous_digest else ["before", "after"]
    for trial in range(6):
        # Each of the three builds occupies each position twice, in both directions.
        offset = (trial // 2) % len(order) if previous_digest else 0
        sequence = order[offset:] + order[:offset]
        for name in (sequence if trial % 2 == 0 else reversed(sequence)):
            launcher, flags = apps[name]
            startup = load_cost(roots[name], flags, tmp_path)
            def call(command, *options):
                return measure([sys.executable, "-I", "-B", "-X", "utf8", launcher, command,
                                "--registry", runtime.registry_path, "--project", PROJECT,
                                "--snapshot", g.snapshot.snapshot_id, *flags, *options], tmp_path)
            read_cost, source = call("source-read", "--layer", "base", "--path", MODULE, "--base64")
            assert source == outputs.setdefault("read", source)
            assert source["ref"] == asdict(ref) and base64.b64decode(source["data"], validate=True) == original
            draft, operation = str(uuid4()), str(uuid4())
            save_cost, saved = call("draft-start", "--source-ref-json", saved_ref, "--draft-id", draft,
                                    "--operation-id", operation, "--title", "Paired full snapshot")
            assert saved["draft_id"] == draft and saved["operation_id"] == operation and saved["revision"] == 1
            assert saved["source_ref"] == asdict(ref) and saved["outcome"] == "committed"
            comparable = {k: v for k, v in saved.items() if k not in {"draft_id", "operation_id", "recorded_at"}}
            assert comparable == outputs.setdefault("save", comparable)
            stored, proposal = draft_editing._stored(ctx, draft, 1)
            assert stored["receipt"] == saved and proposal.source_ref == ref
            assert proposal.content_id == saved["proposal_content_id"] and proposal.replacement_bytes == original
            drafts.add(draft)
            samples.append(dict(trial=trial+1, name=name, calls=dict(startup=startup, read=read_cost, save=save_cost)))
    assert len(drafts) == len(samples) == 6 * len(order) and runtime.head(g.principal, PROJECT) == original_head
    # The original control has no pinned library. Only compare two builds
    # supporting the same Rust source-batch command and reference format.
    batches, phases, details, large_batches, large_snapshot = [], [], [], [], None
    if previous_digest:
        paths = ("Templates/T1020.xml", MODULE)
        batches = batch_pairs(tmp_path, apps, roots, g, runtime, paths, outputs, "batch")
        phases = batch_pairs(tmp_path, apps, roots, g, runtime, paths, outputs, "batch", clock="session")
        details = batch_pairs(tmp_path, apps, roots, g, runtime, paths, outputs, "batch", clock="parts")
        assert runtime.head(g.principal, PROJECT) == original_head
        # Leave the original 1024 inputs intact. A separate snapshot exercises
        # the exact CLI byte limit without measuring the diagnostic wrapper.
        large_dir = tmp_path / "limit"
        large_dir.mkdir()
        data = extra()
        data[paths[0]] = b"<text>" + b"x" * (1024**2 - len(original) - len(b"<text></text>")) + b"</text>"
        large, other, _ = owned_installation(large_dir, monkeypatch, make_generation, data)
        large_snapshot = large.snapshot.snapshot_id
        assert len(large.contents) == len(g.contents) and large_snapshot != g.snapshot.snapshot_id
        large_batches = batch_pairs(large_dir, apps, roots, large, other, paths, outputs, "limit")
        assert outputs["limit"]["total_bytes"] == 1024**2
        for name in ["previous", "after"]:
            rows = [r for r in batches if r["name"] == name]
            print("batch", name, statistics.median(r["ns"] for r in rows)/1e6,
                  statistics.median(r["rss_bytes"] for r in rows)/1048576)
    layouts = []
    template = None
    if previous_digest and sys.platform == "linux":
        layouts = read_layout_pairs(tmp_path, apps, roots, g, runtime, outputs["read"])
        if os.getenv("RENTGEN_OWNED_DELIVERY"):
            template = template_pairs(tmp_path, apps, roots, monkeypatch, make_generation)
    result = dict(files=len(g.contents), library=digest, previous_library=previous_digest, snapshot=g.snapshot.snapshot_id,
                  library_bytes=lib.stat().st_size, previous_library_bytes=module.stat().st_size if previous_digest else None,
                  layout_samples=layouts, template=template, cross_read=cross_read,
                  session_counts=session_counts, shared_samples=shared_samples, query_outputs=query_outputs,
                  batch_samples=batches, session_samples=phases, opening_samples=details, limit_samples=large_batches,
                  limit_snapshot=large_snapshot, batch_bytes={k: outputs[k]["total_bytes"]
                                                               for k in ("batch", "limit") if k in outputs},
                  outputs={key: stable_hash(value) for key, value in outputs.items()}, samples=samples)
    if os.getenv("RENTGEN_FRAME_MODULE"):
        from native_frame_pairs import frame_pairs

        assert previous_digest and large_snapshot
        baseline = Path(os.environ["RENTGEN_FRAME_MODULE"]).resolve(strict=True)
        before = (baseline, sha256(baseline.read_bytes()).hexdigest())
        middle = Path(os.environ["RENTGEN_BUFFERED_MODULE"]).resolve(strict=True)
        buffered = (middle, sha256(middle.read_bytes()).hexdigest())
        after = (lib, digest)
        assert len({before[1], buffered[1], digest, previous_digest}) == 4
        builds = dict(before=before, buffered=buffered, after=after)
        result["frame_pairs"] = dict(
            control=os.environ["FRAME_CONTROL"], before=before[1], buffered=buffered[1], after=digest,
            batch=frame_pairs(tmp_path, g, runtime, paths, outputs["batch"], **builds),
            limit=frame_pairs(large_dir, large, other, paths, outputs["limit"], **builds),
        )
    if os.getenv("MEASURE_PATHS") == "true":
        from native_path_pairs import path_pairs

        assert previous_digest and large_snapshot
        baseline = Path(os.environ["RENTGEN_PATH_MODULE"]).resolve(strict=True)
        earlier = Path(os.environ["RENTGEN_PATH_ROOT"]).resolve(strict=True)
        candidate = Path(os.environ["RENTGEN_PATH_CANDIDATE_MODULE"]).resolve(strict=True)
        later = Path(os.environ["RENTGEN_PATH_CANDIDATE_ROOT"]).resolve(strict=True)
        path_digest = sha256(baseline.read_bytes()).hexdigest()
        candidate_digest = sha256(candidate.read_bytes()).hexdigest()
        assert len({candidate_digest, path_digest, previous_digest}) == 3
        assert len({earlier, later, roots["after"]}) == 3
        options = dict(before=(earlier, ["--semantic-module", baseline, "--semantic-sha256", path_digest]),
                       after=(later, ["--semantic-module", candidate, "--semantic-sha256", candidate_digest]),
                       staging=staged_module, clock=SESSION_CLOCK)
        session = "rentgen_core/_posix_source_tree.py"
        result["path_pairs"] = dict(
            control=os.environ["PATH_CONTROL"], candidate=os.environ["PATH_CANDIDATE"],
            before=path_digest, after=candidate_digest,
            hosts=[sha256((folder / session).read_bytes()).hexdigest() for folder in (earlier, later)],
            batch=path_pairs(tmp_path, g, runtime, outputs["batch"], diagnose=True, **options),
            limit=path_pairs(large_dir, large, other, outputs["limit"], diagnose=False, **options),
        )
    if os.getenv("MEASURE_INVENTORY") == "true":
        from native_inventory_pairs import inventory_pairs, ordered_inventory

        baseline = Path(os.environ["RENTGEN_INVENTORY_MODULE"]).resolve(strict=True)
        before = baseline, sha256(baseline.read_bytes()).hexdigest()
        result["inventory_pairs"] = inventory_pairs(
            tmp_path, g, runtime, os.environ["INVENTORY_CONTROL"], before, (lib, digest), clock=SESSION_CLOCK
        )
        ordered = ordered_inventory(tmp_path / "ordered", monkeypatch, make_generation, digest)
        assert ordered["snapshot"] not in {g.snapshot.snapshot_id, large_snapshot}
        result["ordered_inventory"] = ordered
    if os.getenv("MEASURE_WIDTH") == "true":
        from native_frame_width import frame_width

        result["frame_width"] = frame_width(tmp_path / "width", monkeypatch, make_generation, extra(), digest)
    (tmp_path / "snapshot-facade-pairs.json").write_text(json.dumps(result), encoding="utf-8")
    for operation in ["startup", "read", "save"]:
        for name in apps:
            trials = [s["calls"][operation] for s in samples if s["name"] == name]
            print(operation, name, statistics.median(row["ns"] for row in trials)/1e6,
                  statistics.median(row["rss_bytes"] for row in trials)/1048576)
