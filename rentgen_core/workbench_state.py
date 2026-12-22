"""Three separate workbench states: source/editor, build artifact, applied database.

``save``, ``build`` and ``apply`` are distinct transitions. A receipt for one
transition never asserts another: a saved source is not built, a built artifact
is not applied, and an applied database is not silently re-bound to a newer
source revision. Every binding is an exact SHA256 or operation ID; nothing is
inferred from a path, a display label or a backend generation id.
These transitions check consistency of observations supplied by a trusted
caller. They do not run a build, grant permission or inspect a live database.
"""
from dataclasses import asdict, dataclass, replace
import hashlib
import json
import re
from uuid import UUID

from .errors import CoreError
from .source_paths import validate_source_path

SCHEMA = 1
_HASH = re.compile(r"[0-9a-f]{64}")
_LAYER = re.compile(r"[a-z][a-z0-9_-]{0,63}")
_BACKENDS = frozenset({"designer", "edt"})
_CHECK_STATUSES = frozenset({"passed", "failed", "not_run"})


def _require(condition, code, message):
    if not condition:
        raise CoreError(code, message)


def _digest(value):
    raw = json.dumps(
        value, ensure_ascii=False, sort_keys=True, separators=(",", ":")
    ).encode("utf-8")
    return hashlib.sha256(raw).hexdigest()


def _uuid(value, field):
    try:
        valid = type(value) is str and str(UUID(value)) == value
    except (TypeError, ValueError):
        valid = False
    _require(valid, "WORKBENCH_STATE_INVALID", f"{field} must be a canonical UUID")
    return value


def _hash(value, field):
    _require(
        type(value) is str and _HASH.fullmatch(value) is not None,
        "WORKBENCH_STATE_INVALID",
        f"{field} must be a lowercase SHA256",
    )
    return value


def _text(value, field, *, limit=1024):
    try:
        valid = (
            type(value) is str
            and 0 < len(value) <= limit
            and all(ord(char) >= 0x20 for char in value)
        )
    except TypeError:
        valid = False
    _require(valid, "WORKBENCH_STATE_INVALID", f"{field} must be bounded text")
    return value


def _bytes(value):
    _require(type(value) is bytes, "WORKBENCH_STATE_INVALID", "Expected exact bytes")
    return value


@dataclass(frozen=True)
class SourceState:
    """Selected source revision plus the editor buffer that may differ from it."""

    project_id: str
    snapshot_id: str
    layer: str
    relative_path: str
    object_uuid: str
    saved_sha256: str
    buffer_sha256: str | None = None

    @property
    def dirty(self):
        return self.buffer_sha256 is not None


def source_state(
    *, project_id, snapshot_id, layer, relative_path, object_uuid, saved_bytes
):
    """Bind an explicit saved revision; no buffer and no build/apply status."""
    _require(
        type(layer) is str and _LAYER.fullmatch(layer) is not None,
        "WORKBENCH_STATE_INVALID",
        "An explicit source layer is required",
    )
    state = SourceState(
        project_id=_uuid(project_id, "project_id"),
        snapshot_id=_hash(snapshot_id, "snapshot_id"),
        layer=layer,
        relative_path=validate_source_path(_text(relative_path, "relative_path")),
        object_uuid=_uuid(object_uuid, "object_uuid"),
        saved_sha256=hashlib.sha256(_bytes(saved_bytes)).hexdigest(),
    )
    return state


def edit_buffer(state, buffer):
    """Record an unsaved editor buffer without changing the saved revision."""
    _require(isinstance(state, SourceState), "WORKBENCH_STATE_INVALID", "Expected source")
    return replace(state, buffer_sha256=hashlib.sha256(_bytes(buffer)).hexdigest())


def _transition(receipt):
    value = {**receipt, "transition_id": _digest(receipt)}
    return {**value, "schema": SCHEMA}


def save(state, *, buffer, operation_id):
    """Save the editor buffer. This transition never builds or applies anything."""
    _require(isinstance(state, SourceState), "WORKBENCH_STATE_INVALID", "Expected source")
    operation_id = _uuid(operation_id, "operation_id")
    digest = hashlib.sha256(_bytes(buffer)).hexdigest()
    _require(
        state.buffer_sha256 is None or digest == state.buffer_sha256,
        "WORKBENCH_BINDING_MISMATCH",
        "Saved bytes differ from the selected editor buffer",
    )
    saved = replace(state, saved_sha256=digest, buffer_sha256=None)
    return {
        **_transition(
            {
                "project_id": saved.project_id,
                "operation_id": operation_id,
                "transition": "save",
                "source": asdict(saved),
                "changed": saved.saved_sha256 != state.saved_sha256,
            }
        ),
        "source": saved,
        "artifact": None,
        "database": None,
    }


def build_artifact(
    state, *, backend, check_status, checked_sha256, artifact_sha256, operation_id
):
    """Build exactly the saved revision; an unsaved buffer is not a valid input."""
    _require(isinstance(state, SourceState), "WORKBENCH_STATE_INVALID", "Expected source")
    _require(
        state.buffer_sha256 is None,
        "WORKBENCH_TRANSITION_INVALID",
        "Build requires a saved editor buffer",
    )
    operation_id = _uuid(operation_id, "operation_id")
    _require(
        type(backend) is str and backend in _BACKENDS,
        "WORKBENCH_STATE_INVALID",
        "Unsupported build backend",
    )
    _require(
        type(check_status) is str and check_status in _CHECK_STATUSES,
        "WORKBENCH_STATE_INVALID",
        "Unsupported build check status",
    )
    checked_sha256 = _hash(checked_sha256, "checked_sha256")
    _require(
        checked_sha256 == state.saved_sha256,
        "WORKBENCH_BINDING_MISMATCH",
        "Build inputs differ from the saved source revision",
    )
    document = {
        "schema": SCHEMA,
        "operation_id": operation_id,
        "project_id": state.project_id,
        "snapshot_id": state.snapshot_id,
        "layer": state.layer,
        "relative_path": state.relative_path,
        "object_uuid": state.object_uuid,
        "source_sha256": state.saved_sha256,
        "artifact_sha256": _hash(artifact_sha256, "artifact_sha256"),
        "backend": backend,
        "check": {"status": check_status, "sha256": checked_sha256},
    }
    artifact = {**document, "artifact_id": _digest(document), "transition": "build"}
    return {**artifact, "transition_id": _digest(artifact)}


_SOURCE_ID = ("project_id", "snapshot_id", "layer", "relative_path", "object_uuid")


def _checked_artifact(artifact):
    _require(
        type(artifact) is dict and type(artifact.get("check")) is dict,
        "WORKBENCH_STATE_INVALID", "Expected a build record with a check",
    )
    check = artifact["check"]
    _require(
        type(artifact.get("schema")) is int and artifact["schema"] == SCHEMA
        and artifact.get("transition") == "build"
        and set(artifact) == {*_SOURCE_ID, "schema", "artifact_sha256", "operation_id", "source_sha256",
                              "backend", "check", "artifact_id", "transition", "transition_id"}
        and set(check) == {"status", "sha256"},
        "WORKBENCH_STATE_INVALID", "Incomplete build record",
    )
    source = SourceState(
        _uuid(artifact["project_id"], "project_id"), _hash(artifact["snapshot_id"], "snapshot_id"),
        _text(artifact["layer"], "layer"), _text(artifact["relative_path"], "relative_path"),
        _uuid(artifact["object_uuid"], "object_uuid"), _hash(artifact["source_sha256"], "source_sha256"),
    )
    validate_source_path(source.relative_path)
    _require(_LAYER.fullmatch(source.layer), "WORKBENCH_STATE_INVALID", "Invalid layer")
    expected = build_artifact(source, backend=artifact["backend"], check_status=check["status"],
                              checked_sha256=check["sha256"], artifact_sha256=artifact["artifact_sha256"],
                              operation_id=artifact["operation_id"])
    _require(artifact == expected, "WORKBENCH_BINDING_MISMATCH", "Build receipt does not match its inputs")


def apply_database(
    artifact,
    *,
    database_id,
    confirmed_artifact_id,
    observed_artifact_sha256,
    running_revision,
    operation_id,
):
    """Record a database apply only after a read-back confirms the built bytes."""
    _checked_artifact(artifact)
    artifact_id = _hash(artifact.get("artifact_id"), "artifact_id")
    _require(
        artifact["check"]["status"] == "passed",
        "WORKBENCH_TRANSITION_INVALID",
        "Apply requires a passed build check",
    )
    operation_id = _uuid(operation_id, "operation_id")
    _require(
        _hash(confirmed_artifact_id, "confirmed_artifact_id") == artifact_id
        and _hash(observed_artifact_sha256, "observed_artifact_sha256") == artifact["artifact_sha256"],
        "WORKBENCH_BINDING_MISMATCH",
        "Read-back confirms another build artifact",
    )
    _require(
        _hash(running_revision, "running_revision") == artifact["source_sha256"],
        "WORKBENCH_BINDING_MISMATCH",
        "Running revision differs from the built source revision",
    )
    return _applied_record(artifact, database_id, operation_id)


def _applied_record(artifact, database_id, operation_id):
    artifact_id = artifact["artifact_id"]
    database = {
        "schema": SCHEMA,
        "operation_id": operation_id,
        "database_id": _text(database_id, "database_id"),
        "artifact_sha256": artifact["artifact_sha256"],
        "artifact_id": artifact_id,
        "source_sha256": artifact["source_sha256"],
        "running_revision": artifact["source_sha256"],
        "transition": "apply",
        "readback": {
            "artifact_id": artifact_id,
            "confirmed": True,
        },
    }
    return {**database, "transition_id": _digest(database)}


def current(applied, artifact, state, *, expected_database_id):
    """Report whether the applied database still matches source and artifact."""
    _require(type(applied) is dict, "WORKBENCH_STATE_INVALID", "Expected applied record")
    _checked_artifact(artifact)
    _require(isinstance(state, SourceState), "WORKBENCH_STATE_INVALID", "Expected source")
    reasons = []
    if applied.get("database_id") != _text(expected_database_id, "expected_database_id"):
        reasons.append("database_identity_differs")
    if any(getattr(state, key) != artifact[key] for key in _SOURCE_ID):
        reasons.append("source_identity_differs")
    if artifact["check"]["status"] != "passed":
        reasons.append("build_check_not_passed")
    readback = applied.get("readback")
    if (type(readback) is not dict or readback.get("confirmed") is not True
            or readback.get("artifact_id") != applied.get("artifact_id")):
        reasons.append("readback_unconfirmed")
    if state.buffer_sha256 is not None:
        reasons.append("editor_buffer_unsaved")
    if state.saved_sha256 != artifact.get("source_sha256"):
        reasons.append("source_revision_differs")
    if applied.get("source_sha256") != artifact.get("source_sha256"):
        reasons.append("applied_revision_differs")
    if applied.get("artifact_id") != artifact.get("artifact_id"):
        reasons.append("applied_artifact_differs")
    if applied.get("running_revision") != applied.get("source_sha256"):
        reasons.append("running_revision_unconfirmed")
    if not reasons:
        expected = _applied_record(
            artifact, applied.get("database_id"), _uuid(applied.get("operation_id"), "operation_id"),
        )
        if type(applied.get("schema")) is not int or applied != expected:
            reasons.append("applied_receipt_differs")
    return {
        "schema": SCHEMA,
        "current": not reasons,
        "reasons": tuple(reasons),
        "source_sha256": state.saved_sha256,
        "artifact_id": artifact.get("artifact_id"),
        "database_id": applied.get("database_id"),
    }


def require_current(applied, artifact, state, *, expected_database_id):
    """Raise instead of letting a stale applied revision look verified."""
    value = current(applied, artifact, state, expected_database_id=expected_database_id)
    _require(
        value["current"],
        "WORKBENCH_STATE_STALE",
        "Applied database does not match the selected source revision",
    )
    return value
