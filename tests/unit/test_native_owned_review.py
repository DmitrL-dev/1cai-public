"""Two versions in one synthetic project and the same reader in a second project."""
import base64
from dataclasses import asdict
from itertools import permutations
import json
import os
from pathlib import Path
import sys
from uuid import uuid4

import pytest

from project_access_test_support import revoke_membership
from rentgen_core import local
from rentgen_core.context import Principal
from rentgen_core.errors import CoreError
from test_posix_snapshot_session import make_generation, PROJECT
from test_semantic_core import native
import test_native_owned_component as own

PROFILE = "9c1c018516588125ae42fa8869b19bb490ae880b"
TOOLS = ("1" * 64, "2" * 64)
pytestmark = [native, pytest.mark.skipif(
    not os.getenv("RENTGEN_OWNED_DELIVERY"), reason="Hosted owned Linux fixture required")]


@pytest.fixture
def project_pair(tmp_path, monkeypatch, make_generation):
    binary = Path(os.environ["RENTGEN_OWNED_DELIVERY"]).read_bytes()
    # These synthetic pages check the reader independently of the hosted
    # two-build comparison. The second file is never executed.
    g, runtime, config, pins = own.review_installation(
        tmp_path, monkeypatch, make_generation, [binary, binary + b"revision"])
    ctx = runtime.state_context(g.principal, PROJECT)

    def page(view, suffix):
        item = {"name": "rentgen_delivery_" + suffix}
        return dict(status="partial", partial=["old_function_index_partial: private details"],
                    old=dict(binary_id=pins[0][2]), new=dict(binary_id=pins[1][2]),
                    diff_id="c" * 64, view=view, offset=0, total=1, next_offset=None,
                    rows=[dict(old=item, new=item, basis="name", **{"class": view})])

    def review(before=pins[0], after=pins[1], profile=PROFILE, changed=None, identical=None,
               cancelled=lambda: False, explain=False, tool_pins=None, expect_review_id=None, host=runtime):
        return host.owned_review(
            ctx, config, before, after, **own.review_options(), cancelled=cancelled, profile=profile, explain=explain,
            tool_pins=tool_pins, expect_review_id=expect_review_id,
            changed=changed if changed is not None else json.dumps(page("changed", "days")).encode(),
            identical=identical if identical is not None else json.dumps(page("identical", "fee")).encode())

    return g, pins, page, review


def test_owned_review_reopens_both_generations_and_projects_only_known_fields(project_pair):
    _, pins, _, review = project_pair
    result = review()
    assert result["profile"] == "owned-delivery-review-linux-x86_64" and result["schema"] == 1
    assert result["project_id"] == PROJECT and result["zword"] == PROFILE
    for key, (snapshot, archive, binary) in zip(("old", "new"), pins, strict=True):
        assert result[key]["snapshot"] == snapshot
        assert result[key]["archive_sha256"] == archive
        assert result[key]["selected"]["sha256"] == binary
    assert result["callsite"]["confirmed"] is None and len(result["callsite"]["candidates"]) == 2
    assert result["template_declaration"]["payload_verified"] is True
    assert result["archive_source"] == "base/" + own.ARCHIVE
    assert not result["runtime_observed"] and not result["analyzer_started"]
    assert not result["call_to_export_confirmed"]
    assert [r["inferred"] for r in result["comparison"]] == [["rentgen_delivery_days"], ["rentgen_delivery_fee"]]
    assert all(r["partial_codes"] == ["old_function_index_partial"] for r in result["comparison"])
    assert "private details" not in json.dumps(result)


def test_explanation_is_optional_and_tracks_the_observed_lists(project_pair, monkeypatch):
    _, _, page, review = project_pair
    plain = review()
    assert "explanation" not in plain
    report = review(explain=True)
    explanation = report.pop("explanation")
    assert report == plain
    assert explanation["schema"] == 1 and explanation["partial"] is True
    assert explanation["limitations"] == ["Индекс функций старой библиотеки неполный."]
    assert "строка 9" in explanation["location"] and "строке 2" in explanation["location"]
    assert "исходнику — 2" in explanation["location"]
    assert "неизвестно" in explanation["unconfirmed"]
    assert "private details" not in json.dumps(explanation)

    # The alternative comparison reverses the fixture verdicts. Neither name
    # nor completeness can be inferred from the BSL method being inspected.
    changed, identical = page("changed", "fee"), page("identical", "days")
    for listing in (changed, identical):
        listing.update(status="complete", partial=[])
    other = review(explain=True, changed=json.dumps(changed).encode(), identical=json.dumps(identical).encode())
    text = other["explanation"]
    assert text["partial"] is False and text["limitations"] == []
    assert "rentgen_delivery_fee" in text["changed"] and "rentgen_delivery_days" in text["identical"]
    assert text["unconfirmed"] == explanation["unconfirmed"] and not other["call_to_export_confirmed"]

    # A complete view may be empty. Do not silently switch to the control
    # verdict when all compared exports are identical.
    moved = changed["rows"].pop()
    moved["class"] = "identical"
    identical["rows"].append(moved)
    changed["total"], identical["total"] = 0, 2
    both = review(explain=True, changed=json.dumps(changed).encode(), identical=json.dumps(identical).encode())
    assert "нет в этой выборке" in both["explanation"]["changed"]
    assert both["explanation"]["identical"].count("rentgen_delivery_") == 2

    load = local._semantic_module

    def older(*args):
        module = load(*args)

        class Previous:
            OWNED_EXPLANATION_SCHEMA = None

            def __getattr__(self, name):
                return getattr(module, name)
        return Previous()

    monkeypatch.setattr(local, "_semantic_module", older)
    assert review() == plain
    with pytest.raises(CoreError) as error:
        review(explain=True)
    assert error.value.code == "SEMANTIC_MODULE_UNAVAILABLE"


def test_owned_review_rejects_foreign_reordered_incomplete_or_oversized_observations(project_pair):
    _, pins, page, review = project_pair
    other = page("identical", "fee")
    other["diff_id"] = "f" * 64
    mismatch = page("changed", "days")
    mismatch["new"]["binary_id"] = pins[0][2]
    for changes, code in [
        (dict(before=pins[1]), "SOURCE_REF_MISMATCH"),
        (dict(before=pins[1], after=pins[0]), "SOURCE_REF_MISMATCH"),
        (dict(before=(pins[0][0], pins[1][1], pins[1][2])), "SOURCE_REF_MISMATCH"),
        (dict(profile="d" * 40), "SEMANTIC_INVALID_SOURCE"),
        (dict(changed=json.dumps(mismatch).encode()), "SOURCE_REF_MISMATCH"),
        (dict(identical=json.dumps(other).encode()), "SOURCE_REF_MISMATCH"),
        (dict(changed=b""), "SEMANTIC_INVALID_SOURCE"),
        (dict(changed=b" " * 65537), "SEMANTIC_LIMIT_EXCEEDED"),
        (dict(identical=b" " * 65537), "SEMANTIC_LIMIT_EXCEEDED"),
    ]:
        for explain in (False, True):
            with pytest.raises(CoreError) as error:
                review(**changes, explain=explain)
            assert error.value.code == code


def test_review_id_is_private_to_the_project_tools_and_exact_replies(project_pair, tmp_path):
    from contextlib import closing
    import sqlite3

    _, _, page, review = project_pair
    plain = review()
    assert "review_id" not in plain
    pinned = review(tool_pins=TOOLS)
    key = pinned.pop("review_id")
    assert pinned == plain and len(key) == 64 and bytes.fromhex(key).hex() == key
    assert all(pin not in json.dumps(pinned) for pin in TOOLS)
    assert review(tool_pins=TOOLS, expect_review_id=key, explain=True) == dict(review(explain=True), review_id=key)

    # Same registrations and catalog, different registry scope. The destination
    # is a real SQLite backup, not a simulated identity.
    other = tmp_path / "peer.sqlite3"
    with closing(sqlite3.connect(tmp_path / "registry.sqlite3")) as src, closing(sqlite3.connect(other)) as dst:
        src.backup(dst)
    peer = local.LocalRuntime(other)
    assert review(host=peer, tool_pins=TOOLS)["review_id"] != key
    for change in [
        dict(host=peer),
        dict(tool_pins=("3" * 64, TOOLS[1])),
        dict(tool_pins=(TOOLS[0], "3" * 64)),
        dict(tool_pins=TOOLS[::-1]),
        dict(expect_review_id="0" * 64),
        dict(changed=json.dumps(page("changed", "days")).encode() + b" "),
        dict(identical=json.dumps(page("identical", "fee")).encode() + b" "),
    ]:
        with pytest.raises(CoreError) as error:
            review(**(dict(tool_pins=TOOLS, expect_review_id=key) | change))
        assert error.value.code == "SOURCE_REF_MISMATCH"
    for pins in (None, (), (TOOLS[0],), ("A" * 64, TOOLS[1]), (TOOLS[0], None)):
        with pytest.raises(CoreError) as error:
            review(tool_pins=pins, expect_review_id=key)
        assert error.value.code == "INVALID_QUERY_OPTIONS"


def publish_later(g, make_generation):
    later = make_generation(source_format="designer_xml", extra={"next.xml": b"<next/>"})
    later.path.rename(g.root / later.catalog.generation_relpath)
    with g.state.transaction(g.owner, write=True) as tx:
        tx.commit_publication(expected_head=tx.get_project_head(), catalog=later.catalog,
                              layers=tx.get_snapshot_layers(g.snapshot.snapshot_id), operation_id=str(uuid4()))


def test_new_publication_blocks_return_to_the_previous_comparison(project_pair, make_generation):
    g, _, _, review = project_pair
    key = review(tool_pins=TOOLS)["review_id"]
    publish_later(g, make_generation)
    with pytest.raises(CoreError) as error:
        review(tool_pins=TOOLS, expect_review_id=key)
    assert error.value.code == "SOURCE_REF_MISMATCH"
    assert review()["comparison"]  # The original historical read keeps its contract.


@pytest.mark.parametrize("mode,reason", [
    (mode, reason) for mode in ("plain", "explain", "reopen") for reason in ("cancel", "revoked", "layers")
] + [("reopen", "publication")])
def test_owned_review_checks_authority_after_native_projection(project_pair, monkeypatch, make_generation, reason, mode):
    g, _, _, review = project_pair
    explain = mode != "plain"
    options = {}
    if mode == "reopen":
        options = dict(tool_pins=TOOLS, expect_review_id=review(tool_pins=TOOLS)["review_id"])
    original = local._semantic_module
    finished = False

    def instrument(*args):
        extension = original(*args)

        class Native:
            def __getattr__(self, key):
                return getattr(extension, key)

            def owned_review(self, *values, **kwargs):
                nonlocal finished
                result = extension.owned_review(*values, **kwargs)
                assert json.loads(result)["comparison"]
                assert ("explanation" in json.loads(result)) == explain
                finished = True
                if reason == "publication":
                    publish_later(g, make_generation)
                if reason == "revoked":
                    with g.state.transaction(g.owner, write=True) as tx:
                        revoke_membership(tx, g.principal)
                if reason == "layers":
                    with g.state.transaction(g.principal) as tx:
                        transaction = type(tx)
                    read = transaction.get_snapshot_layers
                    monkeypatch.setattr(transaction, "get_snapshot_layers", lambda tx, key:
                                        () if key == g.snapshot.snapshot_id else read(tx, key))
                return result
        return Native()

    monkeypatch.setattr(local, "_semantic_module", instrument)
    with pytest.raises(CoreError) as error:
        review(cancelled=lambda: finished and reason == "cancel", explain=explain, **options)
    assert finished and error.value.code == {
        "publication": "SOURCE_REF_MISMATCH",
        "cancel": "OPERATION_INTERRUPTED", "revoked": "PROJECT_FORBIDDEN", "layers": "SNAPSHOT_CORRUPT"}[reason]


def _read_review_input(path):
    """Read exactly the pinned probe output, including in each isolated trial."""
    import hashlib
    import json
    import os
    import stat

    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    try:
        info = os.fstat(fd)
        if not stat.S_ISREG(info.st_mode) or not 0 < info.st_size <= 1024 * 1024:
            raise ValueError("INVALID_REVIEW_INPUT")
        raw = os.read(fd, info.st_size + 1)
    finally:
        os.close(fd)
    if len(raw) != info.st_size or hashlib.sha256(raw).hexdigest() != os.environ.get("RENTGEN_REVIEW_INPUT_SHA256"):
        raise ValueError("REVIEW_INPUT_MISMATCH")
    return json.loads(raw)


TRIAL = """
import json, sys
from pathlib import Path
folder = Path(sys.argv[2])
observation = _read_review_input(folder.parent / "review-input.json")
sys.path.insert(0, sys.argv[1])
from rentgen_core.local import LocalRuntime
from rentgen_core.context import Principal
spec = json.loads((folder / "review-params.json").read_bytes())
api = LocalRuntime(folder / "registry.sqlite3")
ctx = api.state_context(Principal("reader", "local_os"), spec["project"])
config = (Path(sys.argv[3]), spec["module"], folder / "private")
options = spec["options"]
options["callsite"] = tuple(options["callsite"])
options["template_pin"] = tuple(options["template_pin"])
changed, identical = [page.encode() for page in observation["observations"]]
if sys.argv[4] in ("review", "explain", "reopen"):
    if sys.argv[4] == "reopen":
        options.update(tool_pins=tuple(spec["tools"]), expect_review_id=sys.argv[5])
    data = api.owned_review(ctx, config, *spec["pins"], profile=observation["profile"],
                            changed=changed, identical=identical, explain=sys.argv[4] != "review", **options)
else:
    assert sys.argv[4] == "separate"
    data = [api.owned_archive(ctx, snap, config, archive_sha256=archive, binary_sha256=binary, **options)
            for snap, archive, binary in spec["pins"]]
print(json.dumps({"result": data}))
"""


def _batch_scope(runtime, project):
    return own.digest(f"semantic-v1\0{runtime.registry_path}\0{project}".encode())


def _project_isolation(runtime, ctx, config, original, other, withdrawn):
    """While A's two models are open, exercise B only in Core under the same reader."""
    assert other.principal == ctx.principal
    head = other.snapshot
    first = original["ref"]["snapshot"]
    assert head.project_id != ctx.project_id == first["project_id"]
    assert head.snapshot_id != first["snapshot_id"]
    second = runtime.state_context(ctx.principal, head.project_id, permissions=("project:read",))
    assert second.state.path == other.state.path and second.state.path != ctx.state.path
    assert runtime.head(second.principal, second.project_id).snapshot == head
    ref = dict(original["ref"], snapshot=asdict(head))

    def batch(candidate):
        return runtime.source_batch(second, head.snapshot_id, config, json.dumps([candidate]))["source_batch"]

    def read_other():
        page = batch(ref)
        row, = page["sources"]
        assert page["scope"] == _batch_scope(runtime, head.project_id)
        assert page["scope"] != _batch_scope(runtime, ctx.project_id)
        assert page["snapshot"] == head.snapshot_id and row == dict(original, ref=ref)
        assert base64.b64decode(row["data"], validate=True) == own.BSL
        return row["raw_sha256"]

    def refused(candidate):
        with pytest.raises(CoreError) as failure:
            batch(candidate)
        assert failure.value.code == "SOURCE_REF_MISMATCH"
        return failure.value.code

    reads = [read_other()]
    stale = refused(original["ref"])
    # Keep B's valid snapshot and content so the project check alone must reject this request.
    foreign = refused(dict(ref, snapshot=dict(ref["snapshot"], project_id=ctx.project_id)))
    denied = withdrawn()
    reads.append(read_other())
    assert reads == [own.digest(own.BSL)] * 2
    return dict(schema=1, same_reader=True, distinct_projects=True, distinct_snapshots=True, distinct_scopes=True,
                source_sha256=reads[0], other_reads=len(reads), original_ref_in_other=stale,
                project_only_in_other=foreign, withdrawn=denied)


async def _companion_readback(source, runtime, ctx, config, pins, bound, reopen, make_generation):
    """Withdraw once for the Node hosts and, when requested, the installed editor."""
    import asyncio
    from contextlib import nullcontext

    root = Path(os.environ["RENTGEN_OWNED_PAIR"]).parent / "owned-wasm"
    wasm = os.environ["RENTGEN_REVIEW_WASM_SHA256"]
    assert sys.platform == "linux" and own.digest((root / "workbench.wasm").read_bytes()) == wasm
    modules = [(root, wasm)]
    binding = json.loads(os.environ.get("RENTGEN_EDITOR_BINDING") or "null")
    assert (binding is not None) == (os.environ.get("REQUIRE_EDITOR", "0") == "1")
    if binding is not None:
        assert binding["editor_launched"] is False and binding["linux_wasm_sha256"] == wasm
        modules.append((root.parent / "owned-editor-wasm", binding["windows_wasm_sha256"]))
        other = make_generation(registry=runtime.registry, source_format="designer_xml",
                                extra={own.CALLER: own.BSL})
    head = runtime.head(ctx.principal, PROJECT).snapshot
    assert head.snapshot_id == pins[1][0]
    ref = dict(snapshot=asdict(head), layer_id="base", relative_path=own.CALLER, raw_sha256=own.digest(own.BSL))
    issued = json.dumps(bound, ensure_ascii=False, sort_keys=True, separators=(",", ":")).encode()
    expected = dict(previous_snapshot=pins[0][0], review_id=bound["review_id"], report_sha256=own.digest(issued))

    def read():
        page = runtime.source_batch(ctx, head.snapshot_id, config, json.dumps([ref]))["source_batch"]
        row, = page["sources"]
        assert page["scope"] == _batch_scope(runtime, ctx.project_id)
        assert page["snapshot"] == head.snapshot_id and row["ref"] == ref
        return row

    def compare():
        fresh = runtime.owned_review(ctx, config, *pins, **reopen)
        assert fresh == bound
        return fresh

    def withdrawn():
        errors = {}
        for key, call in (("review", compare), ("source", read)):
            with pytest.raises(CoreError) as failure:
                call()
            assert failure.value.code == "PROJECT_FORBIDDEN"
            errors[key] = failure.value.code
        return errors

    async def send(host, value):
        frame = json.dumps(value, ensure_ascii=False, separators=(",", ":")).encode()
        assert len(frame) <= 65536
        host.stdin.write(frame + b"\n")
        await host.stdin.drain()

    async def respond(host, operation, make_frame):
        assert await host.stdout.readline() == (operation + "\n").encode()
        await send(host, make_frame())

    def back():
        row = read()
        compare()  # Recheck both inputs and the head before releasing the source.
        return dict(source=row)

    hosts, replies, projections = [], [], []
    try:
        async with asyncio.timeout(240 if binding else 60):
            for folder, sha in modules:
                host = await asyncio.create_subprocess_exec(
                    "node", source / "scripts/verification/owned_review_host.cjs", folder, sha,
                    stdin=asyncio.subprocess.PIPE, stdout=asyncio.subprocess.PIPE, limit=4096)
                hosts.append(host)
                await respond(host, "source", lambda: dict(ref=ref, source=read(), pins=expected))
                await respond(host, "compare", lambda: dict(source=read(), report=compare()))
                await respond(host, "return", back)
                assert await host.stdout.readline() == b"reopen\n"
            window_session = nullcontext()
            if binding is not None:
                from scripts.verification.editor_workbench.owned_window import open_window
                window_session = open_window(root.parent, binding)
            async with window_session as window:
                if window is not None:
                    await window.receive("source")
                    original = read()
                    await window.answer(dict(ref=ref, source=original, pins=expected))
                    await window.receive("compare")
                    await window.answer(dict(source=read(), report=compare()))
                    await window.receive("return")
                    await window.answer(back())
                    await window.receive("reopen")
                with ctx.state.transaction(Principal("owner", "local_os"), write=True) as tx:
                    revoke_membership(tx, ctx.principal)
                if window is not None:
                    isolation = _project_isolation(runtime, ctx, config, original, other, withdrawn)
                    await window.answer(isolation["withdrawn"])
                for host, (_, sha) in zip(hosts, modules, strict=True):
                    await send(host, withdrawn())
                    host.stdin.close()
                    result = json.loads(await host.stdout.readline())
                    assert await host.stdout.read(1) == b"" and await host.wait() == 0
                    assert result["wasm_sha256"] == sha
                    projections.append(result.pop("projection_sha256"))
                    replies.append(result)
                if window is not None:
                    await window.finish(bound["explanation"], ref["raw_sha256"])
            if binding is None:
                return dict(companion=replies[0])
            assert replies[1] == {**replies[0], "wasm_sha256": binding["windows_wasm_sha256"]}
            assert projections[0] == projections[1]
            return dict(companion=replies[0], project_isolation=isolation, editor=dict(
                binding=binding, companion=replies[1], linux_projection_sha256=projections[0],
                windows_projection_sha256=projections[1], window=window.receipt))
    finally:
        for host in hosts:
            if host.returncode is None:
                host.kill()
                await host.wait()


@pytest.mark.skipif(not os.getenv("RENTGEN_OWNED_PAIR"), reason="Private isolated Zword replies required")
def test_readback_from_isolated_comparison(tmp_path, make_generation):
    import asyncio
    import inspect
    import subprocess
    from test_git_module_review_cost import measure

    root = Path(os.environ["RENTGEN_OWNED_PAIR"]).parent
    folder = root / "review-runtime"
    proof = json.loads((root / "archive-proof.json").read_bytes())
    data = _read_review_input(root / "review-input.json")
    assert data["mode"] == "observe" and data["profile"] == PROFILE
    changed, identical = [page.encode() for page in data["observations"]]
    assert all(0 < len(page) <= 65536 for page in (changed, identical))
    pins = []
    for side in ("old", "new"):
        value = proof["sides"][side]
        pins.append((value["snapshot"], value["archive_sha256"], value["selected"]["sha256"]))
    lib = Path(os.environ["RENTGEN_SEMANTIC_MODULE"])
    assert own.digest(lib.read_bytes()) == proof["semantic_sha256"]
    tools = (own.digest((root / "engine/zword").read_bytes()), own.digest((root / "case/probe").read_bytes()))
    spec = dict(module=proof["semantic_sha256"], project=PROJECT, pins=pins, options=own.review_options(), tools=tools)
    with (folder / "review-params.json").open("x") as stream:
        json.dump(spec, stream)
    source = Path(__file__).resolve().parents[2]
    # Share the reader without importing pytest in any of the measured children.
    script = inspect.getsource(_read_review_input) + TRIAL
    command = [sys.executable, "-I", "-B", "-X", "utf8", "-c", script, source, folder, lib]
    rejected = subprocess.run([*command, "review"], cwd=tmp_path, capture_output=True, timeout=30,
                              env={**os.environ, "RENTGEN_REVIEW_INPUT_SHA256": "0" * 64})
    assert rejected.returncode == 1 and not rejected.stdout
    assert rejected.stderr.rstrip().endswith(b"ValueError: REVIEW_INPUT_MISMATCH")
    rows, outputs = [], {}
    for index, order in enumerate(permutations(("separate", "review", "explain"))):
        for mode in order:
            cost, result = measure([*command, mode], tmp_path)
            assert outputs.setdefault(mode, result) == result
            rows.append(dict(trial=index + 1, mode=mode, **cost))
    review = outputs["review"]
    annotated = outputs["explain"].copy()
    note = annotated.pop("explanation")
    assert annotated == review and note["partial"] is True
    assert note["limitations"] == [
        "Индекс функций старой библиотеки неполный.", "Индекс функций новой библиотеки неполный."]
    assert note["changed"] == "Изменения по данным Zword — rentgen_delivery_days."
    assert note["identical"] == "Совпадения по данным Zword — rentgen_delivery_fee."
    assert "строка 9" in note["location"] and "строке 2" in note["location"]
    assert "неизвестно" in note["unconfirmed"]
    for side, item in zip(("old", "new"), outputs["separate"], strict=True):
        assert review[side] == proof["sides"][side]
        assert review[side]["snapshot"] == item["snapshot_id"]
        assert review[side]["archive_sha256"] == item["archive"]["raw_sha256"]
        assert review[side]["selected"] == item["selected"]
        assert review["callsite"] == item["callsite"] and review["template_declaration"] == item["template_declaration"]
    assert review["zword"] == PROFILE and review["callsite"]["confirmed"] is None
    assert not any(review[k] for k in ("runtime_observed", "analyzer_started", "call_to_export_confirmed"))

    # Replay the same two replies under the same reader after withdrawal.
    runtime = local.LocalRuntime(folder / "registry.sqlite3")
    ctx = runtime.state_context(Principal("reader", "local_os"), PROJECT)
    assert runtime.head(ctx.principal, PROJECT).snapshot.snapshot_id == pins[1][0]
    config = lib, proof["semantic_sha256"], folder / "private"
    options = dict(**own.review_options(), profile=PROFILE, changed=changed, identical=identical)
    assert runtime.owned_review(ctx, config, *pins, **options) == review
    assert runtime.owned_review(ctx, config, *pins, **options, explain=True) == outputs["explain"]
    bound = runtime.owned_review(ctx, config, *pins, **options, tool_pins=tools, explain=True)
    review_id = bound["review_id"]
    assert bound == dict(outputs["explain"], review_id=review_id)
    assert len(review_id) == 64 and bytes.fromhex(review_id).hex() == review_id
    # Fresh Core processes recompute the ID from the retained inputs.
    # Initial issuance, analyzer startup and tool file I/O are outside these pairs.
    paired = []
    for trial in range(1, 7):
        for mode in (("explain", "reopen") if trial % 2 else ("reopen", "explain")):
            cost, result = measure([*command, mode, review_id], tmp_path)
            assert result == (bound if mode == "reopen" else outputs["explain"])
            paired.append(dict(trial=trial, mode=mode, **cost))
    reopen = dict(tool_pins=tools, expect_review_id=review_id, explain=True)
    for swapped in (tools[::-1], (tools[0], proof["semantic_sha256"])):
        with pytest.raises(CoreError) as stale:
            runtime.owned_review(ctx, config, *pins, **options, tool_pins=swapped, expect_review_id=review_id)
        assert stale.value.code == "SOURCE_REF_MISMATCH"
    variants = [{}, dict(explain=True), reopen]
    for extra in variants:
        with pytest.raises(CoreError) as cancelled:
            runtime.owned_review(ctx, config, *pins, **options, cancelled=lambda: True, **extra)
        assert cancelled.value.code == "OPERATION_INTERRUPTED"
    # Keep the host, fresh reads and withdrawal outside every measured pair.
    readback = asyncio.run(_companion_readback(source, runtime, ctx, config, pins, bound,
                                             {**options, **reopen}, make_generation))
    for extra in variants:
        with pytest.raises(CoreError) as revoked:
            runtime.owned_review(ctx, config, *pins, **options, **extra)
        assert revoked.value.code == "PROJECT_FORBIDDEN"
    with (root / "review-result.json").open("x", encoding="ascii") as stream:
        json.dump(dict(schema=1, sides=proof["sides"], comparison=review["comparison"], explanation=note,
                       engine_sha256=tools[0], probe_sha256=tools[1], review_id=review_id, **readback,
                       tool_mismatch=stale.value.code, reopen_samples=paired,
                       semantic_sha256=proof["semantic_sha256"], zword=PROFILE,
                       cancelled=cancelled.value.code, revoked=revoked.value.code,
                       runtime_observed=review["runtime_observed"], analyzer_started=review["analyzer_started"],
                       call_to_export_confirmed=review["call_to_export_confirmed"], samples=rows), stream)
