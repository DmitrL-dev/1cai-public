"""The three workbench states stay distinct: source, artifact, applied database."""
from dataclasses import asdict, replace
import json
from pathlib import Path

import pytest

from rentgen_core import workbench_state as wb
from rentgen_core.errors import CoreError

PROJECT = "11111111-1111-4111-8111-111111111111"
SNAPSHOT = "a" * 64
OBJECT = "22222222-2222-4222-8222-222222222222"
SAVE_OP = "33333333-3333-4333-8333-333333333333"
BUILD_OP = "44444444-4444-4444-8444-444444444444"
APPLY_OP = "55555555-5555-4555-8555-555555555555"


def source(saved=b"Procedure A()\nEndProcedure\n"):
    return wb.source_state(
        project_id=PROJECT,
        snapshot_id=SNAPSHOT,
        layer="main",
        relative_path="CommonModules/A/Module.bsl",
        object_uuid=OBJECT,
        saved_bytes=saved,
    )


def artifact(state, **overrides):
    values = dict(
        backend="designer",
        check_status="passed",
        checked_sha256=state.saved_sha256,
        artifact_sha256="f" * 64,
        operation_id=BUILD_OP,
    )
    values.update(overrides)
    return wb.build_artifact(state, **values)


def applied(artifact_value):
    return wb.apply_database(
        artifact_value,
        database_id="dev-base",
        confirmed_artifact_id=artifact_value["artifact_id"],
        observed_artifact_sha256=artifact_value["artifact_sha256"],
        running_revision=artifact_value["source_sha256"],
        operation_id=APPLY_OP,
    )


def test_shared_revision_fixture_matches_core_receipts():
    fixture = Path(__file__).resolve().parents[2] / "rust/workbench-runtime/tests/fixtures/revision-observations.json"
    observations = json.loads(fixture.read_text(encoding="utf-8"))
    state = wb.source_state(project_id=PROJECT, snapshot_id=SNAPSHOT, layer="main",
        relative_path="CommonModules/Пример/Ext/Module.bsl", object_uuid=OBJECT,
        saved_bytes="Процедура Тест()\r\nКонецПроцедуры\r\n".encode("utf-8-sig"))
    import hashlib
    built = artifact(state, artifact_sha256=hashlib.sha256(b"test artifact").hexdigest())
    record = wb.apply_database(built, database_id="Учебная", confirmed_artifact_id=built["artifact_id"],
        observed_artifact_sha256=built["artifact_sha256"], running_revision=state.saved_sha256, operation_id=APPLY_OP)
    assert observations == dict(schema=1, source_format="designer_xml", source=asdict(state),
                                artifact=built, applied=record)
    assert wb.current(record, built, state, expected_database_id="Учебная")["current"] is True


def test_source_binds_saved_bytes_without_claiming_build_or_apply():
    state = source()
    assert state.dirty is False
    assert state.buffer_sha256 is None
    assert state.saved_sha256 != source(b"other").saved_sha256


def test_unsaved_buffer_keeps_saved_revision_and_save_is_a_separate_transition():
    state = source()
    dirty = wb.edit_buffer(state, b"changed")
    assert dirty.dirty is True
    assert dirty.saved_sha256 == state.saved_sha256
    assert dirty.buffer_sha256 != state.buffer_sha256

    receipt = wb.save(dirty, buffer=b"changed", operation_id=SAVE_OP)
    assert receipt["schema"] == wb.SCHEMA
    assert receipt["transition"] == "save"
    assert receipt["artifact"] is None
    assert receipt["database"] is None
    assert receipt["source"].saved_sha256 == dirty.buffer_sha256
    assert receipt["source"].dirty is False
    assert len(receipt["transition_id"]) == 64


def test_save_reports_whether_bytes_changed():
    state = source()
    same = wb.save(
        state, buffer=b"Procedure A()\nEndProcedure\n", operation_id=SAVE_OP
    )
    changed = wb.save(state, buffer=b"changed", operation_id=SAVE_OP)
    assert same["changed"] is False
    assert changed["changed"] is True


def test_build_refuses_an_unsaved_editor_buffer():
    dirty = wb.edit_buffer(source(), b"changed")
    with pytest.raises(CoreError) as error:
        artifact(dirty)
    assert error.value.code == "WORKBENCH_TRANSITION_INVALID"


def test_build_refuses_inputs_that_differ_from_the_saved_revision():
    state = source()
    with pytest.raises(CoreError) as error:
        artifact(state, checked_sha256="b" * 64)
    assert error.value.code == "WORKBENCH_BINDING_MISMATCH"


def test_build_artifact_is_deterministic_and_carries_no_database():
    state = source()
    first, second = artifact(state), artifact(state)
    assert first["artifact_id"] == second["artifact_id"]
    assert first["transition"] == "build"
    assert "database" not in first
    assert first["source_sha256"] == state.saved_sha256
    assert first["backend"] == "designer"
    assert len(first["transition_id"]) == 64


def test_apply_requires_a_passed_check_and_exact_readback():
    state = source()
    failed = artifact(state, check_status="failed")
    with pytest.raises(CoreError) as error:
        applied(failed)
    assert error.value.code == "WORKBENCH_TRANSITION_INVALID"

    built = artifact(state)
    with pytest.raises(CoreError) as error:
        wb.apply_database(
            built,
            database_id="dev-base",
            confirmed_artifact_id="c" * 64,
            observed_artifact_sha256=built["artifact_sha256"],
            running_revision=built["source_sha256"],
            operation_id=APPLY_OP,
        )
    assert error.value.code == "WORKBENCH_BINDING_MISMATCH"

    with pytest.raises(CoreError) as error:
        wb.apply_database(
            built,
            database_id="dev-base",
            confirmed_artifact_id=built["artifact_id"],
            observed_artifact_sha256=built["artifact_sha256"],
            running_revision="d" * 64,
            operation_id=APPLY_OP,
        )
    assert error.value.code == "WORKBENCH_BINDING_MISMATCH"

    receipt = applied(built)
    assert receipt["transition"] == "apply"
    assert receipt["artifact_id"] == built["artifact_id"]
    assert receipt["readback"] == {
        "artifact_id": built["artifact_id"],
        "confirmed": True,
    }
    assert len(receipt["transition_id"]) == 64


def test_current_state_detects_each_stale_transition():
    state = source()
    built = artifact(state)
    record = applied(built)
    fresh = wb.current(record, built, state, expected_database_id="dev-base")
    assert fresh["current"] is True and fresh["reasons"] == ()
    assert wb.require_current(record, built, state, expected_database_id="dev-base")["current"] is True

    unsaved = wb.edit_buffer(state, b"changed")
    dirty = wb.current(record, built, unsaved, expected_database_id="dev-base")
    assert dirty["current"] is False
    assert "editor_buffer_unsaved" in dirty["reasons"]

    newer = wb.save(unsaved, buffer=b"changed", operation_id=SAVE_OP)["source"]
    newer_built = artifact(newer)
    stale = wb.current(record, newer_built, newer, expected_database_id="dev-base")
    assert stale["current"] is False
    assert "applied_revision_differs" in stale["reasons"]
    assert "applied_artifact_differs" in stale["reasons"]
    with pytest.raises(CoreError) as error:
        wb.require_current(record, newer_built, newer, expected_database_id="dev-base")
    assert error.value.code == "WORKBENCH_STATE_STALE"


def test_current_state_rejects_unconfirmed_running_revision():
    state = source()
    built = artifact(state)
    record = applied(built)
    tampered = {**record, "running_revision": "e" * 64}
    value = wb.current(tampered, built, state, expected_database_id="dev-base")
    assert value["current"] is False
    assert value["reasons"] == ("running_revision_unconfirmed",)


@pytest.mark.parametrize(
    "kwargs, code",
    [
        ({"project_id": "not-a-uuid"}, "WORKBENCH_STATE_INVALID"),
        ({"snapshot_id": "A" * 64}, "WORKBENCH_STATE_INVALID"),
        ({"layer": "Main Layer"}, "WORKBENCH_STATE_INVALID"),
        ({"object_uuid": ""}, "WORKBENCH_STATE_INVALID"),
        ({"saved_bytes": "text"}, "WORKBENCH_STATE_INVALID"),
        ({"relative_path": ""}, "WORKBENCH_STATE_INVALID"),
    ],
)
def test_source_bindings_are_strict(kwargs, code):
    values = dict(
        project_id=PROJECT,
        snapshot_id=SNAPSHOT,
        layer="main",
        relative_path="CommonModules/A/Module.bsl",
        object_uuid=OBJECT,
        saved_bytes=b"x",
    )
    values.update(kwargs)
    with pytest.raises(CoreError) as error:
        wb.source_state(**values)
    assert error.value.code == code


def test_transitions_reject_non_canonical_operation_ids():
    state = source()
    with pytest.raises(CoreError) as error:
        wb.save(state, buffer=b"x", operation_id="save-1")
    assert error.value.code == "WORKBENCH_STATE_INVALID"
    with pytest.raises(CoreError) as error:
        artifact(state, backend="unknown")
    assert error.value.code == "WORKBENCH_STATE_INVALID"


@pytest.mark.parametrize("field,other", [
    ("project_id", OBJECT), ("object_uuid", PROJECT), ("snapshot_id", "b" * 64),
    ("layer", "other"), ("relative_path", "CommonModules/B/Module.bsl"),
])
def test_matching_bytes_do_not_identify_another_source(field, other):
    original = source()
    built = artifact(original)
    selected = replace(original, **{field: other})
    result = wb.current(applied(built), built, selected, expected_database_id="dev-base")
    assert not result["current"]
    assert "source_identity_differs" in result["reasons"]


def test_changed_readback_or_receipt_cannot_stay_current():
    original = source()
    built = artifact(original)
    receipt = applied(built)
    for change in ({"readback": None}, {"readback": dict(receipt["readback"], confirmed=False)},
                   {"database_id": "other"}, {"transition_id": "a"*64}):
        assert not wb.current(dict(receipt, **change), built, original, expected_database_id="dev-base")["current"]


def test_save_needs_the_selected_buffer():
    with pytest.raises(CoreError, match="Saved bytes"):
        wb.save(wb.edit_buffer(source(), b"A"), buffer=b"B", operation_id=SAVE_OP)


def test_build_binding_is_checked_on_consumption():
    built = artifact(source())
    with pytest.raises(CoreError) as error:
        applied(dict(built, relative_path="CommonModules/B/Module.bsl"))
    assert error.value.code == "WORKBENCH_BINDING_MISMATCH"


def test_valid_receipt_for_another_selected_database_is_stale():
    original = source()
    built = artifact(original)
    result = wb.current(applied(built), built, original, expected_database_id="other")
    assert not result["current"] and result["reasons"] == ("database_identity_differs",)


def test_captured_entries_index_checks_all_fields_and_still_verifies_bytes(tmp_path, monkeypatch):
    from rentgen_core import capture
    from rentgen_core.manifests import CapturedInput, sha256

    entry = CapturedInput("base", "M.bsl", sha256(b"x"), 1, "utf-8")
    captured = capture.CapturedSources(PROJECT, SNAPSHOT, (entry,), b"", tmp_path, 1)
    reads = []
    monkeypatch.setattr(capture, "read_retained", lambda *args: reads.append(args) or b"x")
    for change in (dict(layer_id="addon"), dict(raw_sha256="0"*64), dict(size_bytes=2), dict(encoding=None)):
        with pytest.raises(CoreError) as error:
            captured.read_bytes(replace(entry, **change))
        assert error.value.code == "SOURCE_REF_MISMATCH"
    assert not reads
    assert captured.read_bytes(replace(entry)) == b"x"
    monkeypatch.setattr(capture, "read_retained", lambda *args: b"y")
    with pytest.raises(CoreError) as error:
        captured.read_bytes(entry)
    assert error.value.code == "SNAPSHOT_CORRUPT"

def test_changed_artifact_bytes_are_not_the_same_build_or_valid_readback():
    state = source()
    built = artifact(state)
    other = artifact(state, artifact_sha256="e" * 64)
    assert built["artifact_id"] != other["artifact_id"]
    with pytest.raises(CoreError) as error:
        wb.apply_database(
            built, database_id="dev-base", confirmed_artifact_id=built["artifact_id"],
            observed_artifact_sha256=other["artifact_sha256"],
            running_revision=state.saved_sha256, operation_id=APPLY_OP,
        )
    assert error.value.code == "WORKBENCH_BINDING_MISMATCH"
