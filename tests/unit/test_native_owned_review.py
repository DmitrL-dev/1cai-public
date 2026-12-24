"""The two versions belong to one synthetic project. No live platform access."""
import json
import os
from pathlib import Path
import sys

import pytest

from project_access_test_support import revoke_membership
from rentgen_core import local
from rentgen_core.context import Principal
from rentgen_core.errors import CoreError
from test_posix_snapshot_session import make_generation, PROJECT
from test_semantic_core import native
import test_native_owned_component as own

PROFILE = "9c1c018516588125ae42fa8869b19bb490ae880b"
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
               cancelled=lambda: False):
        return runtime.owned_review(
            ctx, config, before, after, **own.review_options(), cancelled=cancelled, profile=profile,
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
        with pytest.raises(CoreError) as error:
            review(**changes)
        assert error.value.code == code


@pytest.mark.parametrize("reason", ["cancel", "revoked", "layers"])
def test_owned_review_checks_authority_after_native_projection(project_pair, monkeypatch, reason):
    g, _, _, review = project_pair
    original = local._semantic_module
    finished = False

    def instrument(*args):
        extension = original(*args)

        class Native:
            def __getattr__(self, key):
                return getattr(extension, key)

            def owned_review(self, *values):
                nonlocal finished
                result = extension.owned_review(*values)
                assert json.loads(result)["comparison"]
                finished = True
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
        review(cancelled=lambda: finished and reason == "cancel")
    assert finished and error.value.code == {
        "cancel": "OPERATION_INTERRUPTED", "revoked": "PROJECT_FORBIDDEN", "layers": "SNAPSHOT_CORRUPT"}[reason]


TRIAL = """
import json, sys
from pathlib import Path
sys.path.insert(0, sys.argv[1])
from rentgen_core.local import LocalRuntime
from rentgen_core.context import Principal
folder = Path(sys.argv[2])
spec = json.loads((folder / "review-params.json").read_bytes())
api = LocalRuntime(folder / "registry.sqlite3")
ctx = api.state_context(Principal("reader", "local_os"), spec["project"])
config = (Path(sys.argv[3]), spec["module"], folder / "private")
options = spec["options"]
options["callsite"] = tuple(options["callsite"])
options["template_pin"] = tuple(options["template_pin"])
observation = json.loads((folder.parent / "review-input.json").read_bytes())
changed, identical = [page.encode() for page in observation["observations"]]
if sys.argv[4] == "review":
    data = api.owned_review(ctx, config, *spec["pins"], profile=observation["profile"],
                            changed=changed, identical=identical, **options)
else:
    assert sys.argv[4] == "separate"
    data = [api.owned_archive(ctx, snap, config, archive_sha256=archive, binary_sha256=binary, **options)
            for snap, archive, binary in spec["pins"]]
print(json.dumps({"result": data}))
"""


@pytest.mark.skipif(not os.getenv("RENTGEN_OWNED_PAIR"), reason="Private isolated Zword replies required")
def test_readback_from_isolated_comparison(tmp_path):
    from test_git_module_review_cost import measure

    root = Path(os.environ["RENTGEN_OWNED_PAIR"]).parent
    folder = root / "review-runtime"
    proof = json.loads((root / "archive-proof.json").read_bytes())
    raw = root / "review-input.json"
    assert 0 < raw.stat().st_size <= 1024 * 1024
    data = json.loads(raw.read_bytes())
    assert data["mode"] == "observe" and data["profile"] == PROFILE
    changed, identical = [page.encode() for page in data["observations"]]
    assert all(0 < len(page) <= 65536 for page in (changed, identical))
    pins = []
    for side in ("old", "new"):
        value = proof["sides"][side]
        pins.append((value["snapshot"], value["archive_sha256"], value["selected"]["sha256"]))
    lib = Path(os.environ["RENTGEN_SEMANTIC_MODULE"])
    assert own.digest(lib.read_bytes()) == proof["semantic_sha256"]
    spec = dict(module=proof["semantic_sha256"], project=PROJECT, pins=pins, options=own.review_options())
    with (folder / "review-params.json").open("x") as stream:
        json.dump(spec, stream)
    source = Path(__file__).resolve().parents[2]
    rows, outputs = [], {}
    for index in range(6):
        order = ["separate", "review"]
        for mode in (reversed(order) if index % 2 else order):
            cost, result = measure([sys.executable, "-I", "-B", "-X", "utf8", "-c", TRIAL,
                                    source, folder, lib, mode], tmp_path)
            assert outputs.setdefault(mode, result) == result
            rows.append(dict(trial=index + 1, mode=mode, **cost))
    review = outputs["review"]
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
    with pytest.raises(CoreError) as cancelled:
        runtime.owned_review(ctx, config, *pins, **options, cancelled=lambda: True)
    assert cancelled.value.code == "OPERATION_INTERRUPTED"
    with ctx.state.transaction(Principal("owner", "local_os"), write=True) as tx:
        revoke_membership(tx, ctx.principal)
    with pytest.raises(CoreError) as revoked:
        runtime.owned_review(ctx, config, *pins, **options)
    assert revoked.value.code == "PROJECT_FORBIDDEN"
    with (root / "review-result.json").open("x", encoding="ascii") as stream:
        json.dump(dict(schema=1, sides=proof["sides"], comparison=review["comparison"],
                       semantic_sha256=proof["semantic_sha256"], zword=PROFILE,
                       cancelled=cancelled.value.code, revoked=revoked.value.code,
                       runtime_observed=review["runtime_observed"], analyzer_started=review["analyzer_started"],
                       call_to_export_confirmed=review["call_to_export_confirmed"], samples=rows), stream)
