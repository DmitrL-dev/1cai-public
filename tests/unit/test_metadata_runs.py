import asyncio
import json
from contextlib import ExitStack
from pathlib import Path
from types import SimpleNamespace
from uuid import uuid4
import shutil

import pytest
import test_metadata_plans as fixtures
from rentgen_core import metadata_plans as plans, metadata_runs as runs
from rentgen_core.edt_execution import write_record
from rentgen_core.errors import CoreError
from rentgen_core.manifests import canonical_bytes, sha256
from rentgen_core.metadata_preview import build_preview

project, scanner, captured, pytestmark = (
    fixtures.project,
    fixtures.scanner,
    fixtures.captured,
    fixtures.pytestmark,
)


def test_readback_rejects_tampering_and_incomplete_run_never_restarts(
    captured, monkeypatch
):
    ctx, request = captured
    plan = plans.create_plan(ctx, request)
    operation = str(uuid4())
    run = runs.run_path(ctx, operation)
    run.mkdir(parents=True)
    binding = {
        "schema": 1,
        "project_id": ctx.project_id,
        "operation_id": operation,
        "profile_id": "a" * 64,
        "plan": plan,
    }
    write_record(run / "runtime-request.json", binding)

    def forbidden(*args, **kwargs):
        pytest.fail("An existing operation was restarted")

    monkeypatch.setattr(runs, "edt_session", forbidden)
    with pytest.raises(CoreError) as error:
        asyncio.run(runs.create_preview(ctx, plan, "a" * 64, operation))
    assert error.value.code == "METADATA_RUN_INCOMPLETE"
    plans.materialize(ctx, plan, run / "input")
    shutil.copytree(fixtures.FIXTURE, run / "baseline-xml")
    shutil.copytree(fixtures.FIXTURE.parent / "renamed", run / "candidate-xml")
    expected = runs._result(binding, build_preview(ctx, plan, run))
    write_record(run / "preview.json", expected)
    write_record(
        run / "runtime-closed.json", {"status": "closed", "metadata_verified": False}
    )
    assert runs.get_preview(ctx, operation) == expected
    assert asyncio.run(runs.create_preview(ctx, plan, "a" * 64, operation)) == expected
    expected["preview"]["apply"]["status"] = "accepted"
    (run / "preview.json").write_text(json.dumps(expected), "utf-8")
    with pytest.raises(CoreError):
        runs.get_preview(ctx, operation)


def test_preview_token_must_match_the_typed_intent(captured):
    _, request = captured
    header = "---\naction: preview\nobjectFqn: Catalog.Products.Attribute.Article\nnewName: SKU\nproblems: 0\ncontentHash: 0123456789abcdef\n---\nUntrusted explanation is data."

    def response(text):
        return SimpleNamespace(
            content=[
                SimpleNamespace(type="resource", resource=SimpleNamespace(text=text))
            ]
        )

    assert runs.preview_hash(response(header), request) == "0123456789abcdef"
    for changed in (
        header.replace("newName: SKU", "newName: Other"),
        # A same-name attribute of an unrelated catalog is not the planned target.
        header.replace("Catalog.Products.", "Catalog.Customers."),
        header.replace("problems: 0", "problems: 1"),
        header.replace("\n---\n", "\ncontentHash: 1111111111111111\n---\n"),
    ):
        with pytest.raises(CoreError):
            runs.preview_hash(response(changed), request)


def _finished_run(captured, exports=None):
    ctx, request = captured
    plan = plans.create_plan(ctx, request)
    operation = str(uuid4())
    run = runs.run_path(ctx, operation)
    run.mkdir(parents=True)
    binding = {
        "schema": 1,
        "project_id": ctx.project_id,
        "operation_id": operation,
        "profile_id": "a" * 64,
        "plan": plan,
    }
    write_record(run / "runtime-request.json", binding)
    plans.materialize(ctx, plan, run / "input")
    shutil.copytree(fixtures.FIXTURE, run / "baseline-xml")
    shutil.copytree(fixtures.FIXTURE.parent / "renamed", run / "candidate-xml")
    for name in ("baseline-xml", "candidate-xml"):
        for path, raw in (exports or {}).items():
            target = run / name / path
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_bytes(raw)
    preview = runs._result(binding, build_preview(ctx, plan, run))
    write_record(run / "preview.json", preview)
    write_record(
        run / "runtime-closed.json", {"status": "closed", "metadata_verified": False}
    )
    return ctx, operation, run, preview


def _evidence(preview):
    inventories = preview["preview"]["inventories"]
    passed = {"status": "passed", "counts": {"errors": 0, "failures": 0}}
    return {
        "schema": 1,
        "source": "real 1C/YAxUnit on a new owned file infobase",
        "source_preview_id": preview["preview_id"],
        "platform_sha256": "1" * 64,
        "ibcmd_sha256": "2" * 64,
        "engine_cfe_sha256": "3" * 64,
        "source_inventories": {
            "original": inventories["original"],
            "normalized": inventories["baseline"],
            "renamed": inventories["candidate"],
        },
        "reports": {
            name: passed
            for name in ("seed", "reopen-original", "normalized", "renamed", "restored")
        }
        | {"wrong-uuid": {"status": "failed", "counts": {"errors": 0, "failures": 1}}},
        "records": 3,
        "value_cases": ["unicode", "empty", "length_32"],
        "full_record_reference_preserved": True,
        "schema_restore_preserves_data": True,
        "wrong_uuid_compiles_but_loses_data": True,
        "product_apply_undo": False,
        "unmodified_preview_execution": True,
    }


def test_business_evidence_is_bound_to_preview_and_readable_after_restart(captured):
    ctx, operation, run, preview = _finished_run(captured)
    result = runs.attach_business_evidence(ctx, operation, _evidence(preview))
    assert result["preview"]["business_data_test"]["status"] == "passed"
    assert result["business_evidence"]["records"] == 3
    assert runs.get_preview(ctx, operation) == result
    assert (run / "business-evidence.json").exists()


@pytest.fixture
def migration(monkeypatch):
    monkeypatch.syspath_prepend(str(Path(__file__).resolve().parents[2] / "scripts/verification"))
    import verify_metadata_migration

    return verify_metadata_migration


def _input_rows(preview):
    inventories = preview["preview"]["inventories"]
    return [inventories[k] for k in ("original", "baseline", "candidate")]


def test_migration_receipt_attaches_to_its_closed_preview_and_survives_restart(captured, migration):
    # Exercise the verifier's actual receipt writer with constructed reports, no platform execution.
    ctx, operation, run, preview = _finished_run(captured)
    inputs = _input_rows(preview)
    with ExitStack() as pins:
        pinned = migration.pin_preview(run, inputs, pins)
        assert pinned == preview["preview_id"]
    old = _evidence(preview)
    args = SimpleNamespace(platform_sha256=old["platform_sha256"], ibcmd_sha256=old["ibcmd_sha256"])
    evidence = migration.migration_evidence(args, pinned, inputs, {}, old["reports"])
    assert evidence["schema"] == 2 and evidence["source"] == "installed platform and YAxUnit on a new owned file infobase"
    assert evidence["source_inventories"] == old["source_inventories"]
    with pytest.raises(CoreError, match="another preview"):
        runs.attach_business_evidence(ctx, operation, dict(evidence, source_preview_id=None))
    for invalid in (
        dict(evidence, schema=1),
        dict(old, schema=2),
        dict(evidence, schema=True),
        dict(evidence, schema=2.0),
        dict(evidence, schema=3),
        dict(evidence, source=old["source"]),
    ):
        with pytest.raises(CoreError):
            runs.attach_business_evidence(ctx, operation, invalid)
    assert not (run / "business-evidence.json").exists()
    result = runs.attach_business_evidence(ctx, operation, evidence)
    assert runs.get_preview(ctx, operation) == result
    assert result["business_evidence"]["source"] == evidence["source"]
    assert result["business_evidence"]["evidence_sha256"] == sha256(canonical_bytes(evidence))
    assert (run / "business-evidence.json").read_bytes() == canonical_bytes(evidence)
    with pytest.raises(CoreError) as error:
        runs.attach_business_evidence(ctx, operation, old)
    assert error.value.code == "METADATA_EVIDENCE_CONFLICT"


def test_migration_preview_cannot_be_rebound_to_another_input_or_unclosed_run(captured, migration):
    _, _, run, preview = _finished_run(captured)
    inputs = _input_rows(preview)
    for i in range(3):
        changed = list(inputs)
        changed[i] = []
        with ExitStack() as pins, pytest.raises(ValueError, match="inventories"):
            migration.pin_preview(run, changed, pins)
    for name, change, message in (
        ("runtime-request.json", dict(operation_id=str(uuid4())), "identity"),
        ("preview.json", dict(preview_id="f" * 64), "identity"),
        ("runtime-closed.json", dict(metadata_verified=0), "closed"),
    ):
        path = run / name
        original = path.read_bytes()
        path.write_bytes(canonical_bytes(dict(json.loads(original), **change)))
        with ExitStack() as pins, pytest.raises(ValueError, match=message):
            migration.pin_preview(run, inputs, pins)
        path.write_bytes(original)
    request = run / "runtime-request.json"
    binding = json.loads(request.read_bytes())
    binding["plan"]["request"]["new_name"] = "Replaced"
    request.write_bytes(canonical_bytes(binding))
    with ExitStack() as pins, pytest.raises(ValueError, match="plan"):
        migration.pin_preview(run, inputs, pins)


def test_unbound_xml_export_is_distinct_from_partial_preview(captured, migration):
    _, _, run, preview = _finished_run(captured)
    inputs = _input_rows(preview)
    paths = [run / name for name in ("runtime-request.json", "runtime-closed.json", "preview.json")]
    originals = [p.read_bytes() for p in paths]
    for mask in range(1, 7):
        for i, path in enumerate(paths):
            if mask & (1 << i):
                path.write_bytes(originals[i])
            else:
                path.unlink(missing_ok=True)
        with ExitStack() as pins, pytest.raises(ValueError, match="Incomplete"):
            migration.pin_preview(run, inputs, pins)
    for path in paths:
        path.unlink(missing_ok=True)
    with ExitStack() as pins:
        assert migration.pin_preview(run, inputs, pins) is None


def test_business_evidence_rejects_rebinding_and_tampering(captured):
    ctx, operation, run, preview = _finished_run(captured)
    evidence = _evidence(preview)
    evidence["source_preview_id"] = "f" * 64
    with pytest.raises(CoreError, match="preview"):
        runs.attach_business_evidence(ctx, operation, evidence)
    evidence = _evidence(preview)
    runs.attach_business_evidence(ctx, operation, evidence)
    (run / "business-evidence.json").write_text("{}", "utf-8")
    with pytest.raises(CoreError):
        runs.get_preview(ctx, operation)


def test_business_evidence_can_bind_completed_owned_native_apply_undo(captured):
    ctx, operation, run, preview = _finished_run(captured)
    inventories = preview["preview"]["inventories"]
    evidence = _evidence(preview)
    evidence["product_apply_undo"] = True
    evidence["product_apply_undo_receipt"] = {
        "schema": 1,
        "operation_id": str(uuid4()),
        "preview_id": preview["preview_id"],
        "native_preview_id": "1" * 64,
        "workspace_result_id": "2" * 64,
        "undo_id": "3" * 64,
        "apply_status": "applied",
        "undo_status": "undone",
        "live_source_written": False,
        "original_digest": sha256(canonical_bytes(inventories["original"])),
        "candidate_digest": sha256(canonical_bytes(inventories["candidate"])),
    }
    result = runs.attach_business_evidence(ctx, operation, evidence)
    assert result["business_evidence"]["product_apply_undo"] is True
    assert result["business_evidence"]["product_apply_undo_receipt"]["undo_status"] == (
        "undone"
    )


def test_business_evidence_rejects_product_apply_undo_inventory_tampering(captured):
    ctx, operation, _, preview = _finished_run(captured)
    evidence = _evidence(preview)
    evidence["product_apply_undo"] = True
    evidence["product_apply_undo_receipt"] = {
        "schema": 1,
        "operation_id": str(uuid4()),
        "preview_id": preview["preview_id"],
        "native_preview_id": "1" * 64,
        "workspace_result_id": "2" * 64,
        "undo_id": "3" * 64,
        "apply_status": "applied",
        "undo_status": "undone",
        "live_source_written": False,
        "original_digest": sha256(
            canonical_bytes(preview["preview"]["inventories"]["original"])
        ),
        "candidate_digest": "f" * 64,
    }
    with pytest.raises(CoreError, match="inventory binding"):
        runs.attach_business_evidence(ctx, operation, evidence)
