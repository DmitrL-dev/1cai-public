"""Explicit local-only MCP tools over the official SDK's stdio transport.

The principal and registry/scanner are trusted startup configuration. Tool JSON
never configures identity or live roots. This module is not an HTTP adapter.
"""
import argparse
import base64
import binascii
from dataclasses import asdict, dataclass, is_dataclass, replace
import hashlib
import json
import math
from pathlib import Path
import re
import sqlite3
import sys
from uuid import uuid4

from .context import Explicit, SnapshotRef
from .errors import CoreError
from .local import LocalRuntime
from .local_identity import current_local_principal
from .capabilities import capability_report, operation_supported, require_operation
from .publication import capture_and_publish
from .snapshots import ProjectHead
from .source_paths import validate_source_path
from .owner_report_store import MAX_FRESHNESS_SECONDS
from . import mcp_drafts, mcp_generations

MAX_FRAME_BYTES = 65536
MAX_SOURCE_BYTES = 1024 * 1024
MAX_RESULT_BYTES = 2 * 1024 * 1024
MAX_PENDING_CALLS = 8
MAX_PROPOSAL_RESULT_BYTES = 131072
MAX_PROPOSAL_ARGUMENT_BYTES = 24576
_OUTPUT_SCOPE = "rentgenOutputScope"
_SOURCE_ERROR = "rentgenSourceError"
_DIFF_TOOL = "rentgen_snapshot_diff"
_SEMANTIC_TOOL = "rentgen_semantic_query"
_BATCH_TOOL = "rentgen_source_batch"
_MODULE_TOOL = "rentgen_module_source"
_NATIVE_READ = {_SEMANTIC_TOOL: "semantic", _BATCH_TOOL: "source_batch", _MODULE_TOOL: "module_source"}
_SOURCE_TOOLS = frozenset({"rentgen_source_list", "rentgen_source_read"})
_PINNED_SNAPSHOTS = frozenset({
    *_SOURCE_TOOLS,
    "rentgen_draft_start", "rentgen_draft_edit", "rentgen_draft_save",
})
_READ_FAMILIES = frozenset({"report", "source", *_NATIVE_READ.values()})


def _object(properties, required=None):
    return {
        "type": "object",
        "properties": properties,
        "required": list(properties if required is None else required),
        "additionalProperties": False,
    }


_UUID = {
    "type": "string",
    "pattern": r"^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$",
    "maxLength": 36,
}
_HASH = {"type": "string", "pattern": r"^[0-9a-f]{64}$", "maxLength": 64}
_GENERATION = {"type": "string", "maxLength": 76,
    "pattern": r"^generations/(?:[0-9a-f]{64}|[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})$"}
_SNAPSHOT = _object({"project_id": _UUID, "snapshot_id": _HASH, "manifest_hash": _HASH})
_HEAD = _object(
    {
        "project_id": _UUID,
        "revision": {"type": "integer", "minimum": 0, "maximum": 2**63 - 1},
        "source_revision": {"type": "integer", "minimum": 1, "maximum": 2**63 - 1},
        "snapshot": {"anyOf": [_SNAPSHOT, {"type": "null"}]},
    }
)
_PIN = {"project_id": _UUID, "snapshot_id": _HASH}
_SOURCE = {
    **_PIN,
    "layer_id": {
        "type": "string",
        "pattern": r"^[a-z][a-z0-9_-]{0,63}$",
        "maxLength": 64,
    },
    "relative_path": {"type": "string", "minLength": 1, "maxLength": 4096},
}
_SOURCE_REF = _object(
    {
        "snapshot": _SNAPSHOT,
        "layer_id": _SOURCE["layer_id"],
        "relative_path": {"type": "string", "minLength": 1, "maxLength": 1024},
        "raw_sha256": _HASH,
    }
)
_PROPOSAL_DOCUMENT = _object(
    {
        "domain": {
            "type": "string",
            "pattern": r"^rentgen\.source-proposal$",
            "maxLength": 23,
        },
        "schema_version": {"type": "integer", "minimum": 1, "maximum": 1},
        "source_ref": _SOURCE_REF,
        "original": _object(
            {
                "size_bytes": {"type": "integer", "minimum": 0, "maximum": 1048576},
                "raw_sha256": _HASH,
            }
        ),
        "replacement": _object(
            {
                "size_bytes": {"type": "integer", "minimum": 0, "maximum": 8192},
                "raw_sha256": _HASH,
                "base64": {"type": "string", "maxLength": 10924},
            }
        ),
        "policy": _object(
            {
                "encoding": {"type": "string", "pattern": "^utf-8$", "maxLength": 5},
                "bom": {"type": "boolean"},
                "newline": {"type": "string", "pattern": "^(lf|crlf)$", "maxLength": 4},
                "original_final_newline": {"type": "boolean"},
                "replacement_final_newline": {"type": "boolean"},
            }
        ),
        "content_id": _HASH,
    }
)
_PROPOSAL_TOOLS = frozenset({"rentgen_proposal_create", "rentgen_proposal_check"})
_PROPOSAL_LIVE_TOOLS = frozenset(
    {
        "rentgen_proposal_live_apply",
        "rentgen_proposal_live_undo",
        "rentgen_proposal_live_status",
        "rentgen_proposal_live_recover",
    }
)
_NATIVE_ARCHIVE_TOOL = "rentgen_native_archive"
_OWNER_REPORT_TOOLS = frozenset(
    {"rentgen_owner_report_get", "rentgen_owner_report_list"}
)
_METADATA_LIVE_TOOLS = frozenset(
    {
        "rentgen_metadata_live_apply",
        "rentgen_metadata_live_undo",
        "rentgen_metadata_live_status",
        "rentgen_metadata_live_recover",
    }
)
_LIVE_SOURCE_WRITES = (
    _PROPOSAL_LIVE_TOOLS - {"rentgen_proposal_live_status"}
) | (_METADATA_LIVE_TOOLS - {"rentgen_metadata_live_status"})
TOOL_SCHEMAS = {
    "rentgen_capabilities": _object({}),
    "rentgen_proposal_check": _object(
        {
            **_PIN,
            "proposal": _PROPOSAL_DOCUMENT,
            "diagnostics_profile": {
                "type": "string",
                "minLength": 1,
                "maxLength": 128,
                "pattern": r"^[a-z0-9][a-z0-9._-]*$",
            },
        }
    ),
    "rentgen_proposal_create": _object(
        {
            **_PIN,
            "source_ref": _SOURCE_REF,
            "replacement_base64": {
                "type": "string",
                "minLength": 0,
                "maxLength": 10924,
            },
        }
    ),
    "rentgen_project_list": _object({}),
    "rentgen_project_head": _object({"project_id": _UUID}),
    **{name: _object({"project_id": _UUID, "generation_relpath": _GENERATION}) for name in mcp_generations.TOOLS},
    "rentgen_publication_receipt": _object(
        {"project_id": _UUID, "operation_id": _UUID}
    ),
    "rentgen_capture": _object(
        {"project_id": _UUID, "operation_id": _UUID, "expected_head": _HEAD}
    ),
    "rentgen_source_list": _object(
        {
            **_PIN,
            "limit": {"type": "integer", "minimum": 1, "maximum": 200},
            "cursor": {"type": "string", "minLength": 1, "maxLength": 8192},
            "query": {"type": "string", "maxLength": 256},
            "kind": {"type": "string", "pattern": "^(all|module)$", "maxLength": 6},
            "layer": _SOURCE["layer_id"],
        },
        _PIN,
    ),
    "rentgen_source_read": _object(_SOURCE),
    _DIFF_TOOL: _object(
        {
            "project_id": _UUID,
            "before_snapshot_id": _HASH,
            "after_snapshot_id": _HASH,
            "limit": {"type": "integer", "minimum": 1, "maximum": 100},
            "cursor": {"type": "string", "minLength": 1, "maxLength": 8192},
        },
        ["project_id", "before_snapshot_id", "after_snapshot_id"],
    ),
    "rentgen_graph_resolve": _object(_SOURCE),
    "rentgen_impact": _object(
        {**_SOURCE, "depth": {"type": "integer", "minimum": 1, "maximum": 5}}, _SOURCE
    ),
    _NATIVE_ARCHIVE_TOOL: _object(
        {
            "project_id": _UUID,
            "snapshot_id": _HASH,
            "operation_id": _UUID,
            "namespace": {
                "type": "string",
                "pattern": r"^(platform-checks|test-runs|metadata-runs)$",
                "maxLength": 15,
            },
            "profile_id": _HASH,
        },
        ["project_id", "snapshot_id", "operation_id", "namespace"],
    ),
    "rentgen_owner_report_get": _object(
        {
            "project_id": _UUID, "snapshot_id": _HASH, "report_id": _UUID,
            "max_age_seconds": {"type": "integer", "minimum": 1, "maximum": MAX_FRESHNESS_SECONDS},
        },
        ["project_id", "snapshot_id", "report_id"],
    ),
    "rentgen_owner_report_list": _object(
        {
            "project_id": _UUID,
            "snapshot_id": _HASH,
            "limit": {"type": "integer", "minimum": 1, "maximum": 1000},
            "max_age_seconds": {"type": "integer", "minimum": 1, "maximum": MAX_FRESHNESS_SECONDS},
        },
        ["project_id", "snapshot_id"],
    ),
}
TOOL_SCHEMAS.update(
    {
        "rentgen_proposal_live_apply": _object(
            {
                "project_id": _UUID,
                "snapshot_id": _HASH,
                "operation_id": _UUID,
                "expected_head": _HEAD,
                "proposal": _PROPOSAL_DOCUMENT,
            }
        ),
        "rentgen_proposal_live_undo": _object(
            {"project_id": _UUID, "operation_id": _UUID}
        ),
        "rentgen_proposal_live_status": _object(
            {"project_id": _UUID, "operation_id": _UUID}
        ),
        "rentgen_proposal_live_recover": _object(
            {
                "project_id": _UUID,
                "operation_id": _UUID,
                "target": {"type": "string", "pattern": "^original$", "maxLength": 8},
            }
        ),
    }
)

_LIVE_METADATA_ARGUMENTS = {
    "project_id": _UUID,
    "snapshot_id": _HASH,
    "operation_id": _UUID,
}
TOOL_SCHEMAS.update(
    {
        name: _object(
            {
                **_LIVE_METADATA_ARGUMENTS,
                **(
                    {
                        "target": {
                            "type": "string",
                            "pattern": "^original$",
                            "maxLength": 8,
                        }
                    }
                    if name == "rentgen_metadata_live_recover"
                    else {}
                ),
            }
        )
        for name in _METADATA_LIVE_TOOLS
    }
)
_DESCRIPTIONS = {
    "rentgen_proposal_check": "Run the installed pinned BSL analyzer on an exact ephemeral proposal. Requires editing and analysis rights. Reports single-module diagnostics; tests are not run and apply is unavailable.",
    "rentgen_proposal_create": "Build an ephemeral single-module proposal and bounded diff from an exact SourceRef. Requires editing rights; no tests or source writes. Candidate limit 8 KiB.",
    "rentgen_proposal_live_apply": "Apply one validated BSL proposal to one existing base Designer XML source file with a sealed journal, compare-and-swap precondition and explicit recovery. This writes the registered source tree, never an information base.",
    "rentgen_proposal_live_undo": "Undo a confirmed direct BSL proposal only while the source tree still matches its after inventory.",
    "rentgen_proposal_live_status": "Read the sealed status of one direct BSL proposal operation without replaying it.",
    "rentgen_proposal_live_recover": "Recover an interrupted direct BSL proposal operation to its sealed original source using explicit recovery.",
    "rentgen_capabilities": "Report OS adapter support only; this does not grant project permissions or assert installed native dependencies.",
    "rentgen_project_list": "List authorized project IDs and labels; no source reads.",
    "rentgen_project_head": "Read the current project head without opening a generation.",
    "rentgen_generation_attribution": "Attribute one explicit generation locator in project state; does not inspect files or permit removal.",
    "rentgen_generation_verify": "Verify one explicit catalog-referenced generation under bounded retained reads; observation only, no cleanup lease.",
    "rentgen_publication_receipt": "Reconcile one capture operation using its durable receipt.",
    "rentgen_capture": "Capture and publish against the original expected head. Cancellation is not rollback; reconcile the operation receipt.",
    "rentgen_source_list": "Find retained sources across an explicit snapshot by path substring, file kind and exact layer; filters apply before pagination.",
    "rentgen_source_read": "Read up to 1 MiB of exact retained bytes as base64 with SourceRef and raw hash.",
    _DIFF_TOOL: "Compare source bytes in two explicit retained snapshots under one bounded read operation; does not inspect current sources or infer object identity.",
    "rentgen_graph_resolve": "Resolve a retained source module in an explicit snapshot's graph.",
    "rentgen_impact": "Return bounded static impact from an explicit snapshot's graph.",
    _NATIVE_ARCHIVE_TOOL: "Create an admin-only logical archive for one completed native run after re-resolving its exact project snapshot. Evidence remains readable and counted; no files are deleted or moved.",
    "rentgen_owner_report_get": "Read one immutable owner report receipt for an exact project snapshot. Optional max_age_seconds adds a non-persisted freshness view using the server clock. The server derives the report store from authenticated project state and rechecks project:read before output.",
    "rentgen_owner_report_list": "List bounded immutable owner report receipt summaries for an exact project snapshot. Optional max_age_seconds adds a non-persisted freshness view using one server clock value. The server derives the report store from authenticated project state and rechecks project:read before output.",
    "rentgen_metadata_live_apply": "Apply one retained rename_catalog_attribute candidate to a supported Designer XML source tree with a sealed receipt and CAS undo boundary.",
    "rentgen_metadata_live_undo": "Undo a confirmed live metadata apply only when the source tree still matches its after inventory.",
    "rentgen_metadata_live_status": "Read the sealed status of one live metadata operation without replaying it.",
    "rentgen_metadata_live_recover": "Recover an interrupted live metadata operation to its sealed original source using explicit recovery.",
}
TOOL_SCHEMAS.update(mcp_drafts.schemas(_object, _UUID, _HASH, _PROPOSAL_DOCUMENT))
_DESCRIPTIONS.update(mcp_drafts.DESCRIPTIONS)
# Keep the default installed tool catalog stable. The local operator must
# explicitly pin one project, the native component and its private cache.
_SCHEMAS = {
    **TOOL_SCHEMAS,
    _MODULE_TOOL: _object({
        **_PIN,
        "path": {"type": "string", "minLength": 1, "maxLength": 4353},
        "verify_inputs": {"type": "boolean"},
    }, ("project_id", "snapshot_id", "path")),
    _BATCH_TOOL: _object({
        **_PIN,
        "refs": {"type": "array", "minItems": 1, "maxItems": 32, "items": _SOURCE_REF},
    }),
    _SEMANTIC_TOOL: _object({
        **_PIN,
        "query": {"type": "string", "maxLength": 11,
                  "pattern": r"^(summary|definitions|module|references|dynamic|handlers|unlinked|metadata|text|identity|inputs)$"},
        "layer": _SOURCE["layer_id"],
        "metadata_type": {"type":"string","minLength":1,"maxLength":256},
        "path": {"type": "string", "minLength": 1, "maxLength": 4353},
        "name": {"type": "string", "minLength": 1, "maxLength": 1024},
        "offset": {"type": "integer", "minimum": 0, "maximum": 3_000_000},
    }, ("project_id", "snapshot_id", "query")),
}
_DESCRIPTIONS[_MODULE_TOOL] = (
    "Read one verified BSL module and its object identity at an explicit snapshot and layer/path. "
    "Returns the exact bytes in Base64, up to 640 KiB. Requires matching retained descriptors. "
    "Set verify_inputs to true to verify all retained file bytes in the same read."
)
_DESCRIPTIONS[_BATCH_TOOL] = (
    "Read 1 to 32 distinct SourceRefs in request order from one pinned snapshot. "
    "Base64, up to 640 KiB total source bytes. No partial results."
)
_DESCRIPTIONS[_SEMANTIC_TOOL] = (
    "Read a pinned semantic page. definitions requires name, module requires "
    "layer/path, references requires both. Dynamic candidates are hypotheses. "
    "unlinked lists unresolved form events. form_line marks the XML event, "
    "hint_line is optional lexical evidence in the module, never a definition. "
    "metadata searches objects, synonyms and fields with optional name, layer and metadata_type. "
    "identity requires an exact layer/path to a module and returns partial read-only descriptor evidence. "
    "inputs requires the same path and verifies every retained file without returning source text. "
    "text requires a literal name and returns case-sensitive module locations, including comments and strings."
)


@dataclass(frozen=True)
class McpScope:
    """Immutable trusted startup restrictions, additional to current memberships.

    This constrains this server connection, not other processes of the same SID.
    Tool JSON cannot construct or change this value.
    """

    project_id: str | None = None
    allowed_tools: frozenset[str] | None = None
    semantic: tuple[Path, str, Path | None] | None = None
    native_snapshot_reads: bool = False

    def __post_init__(self):
        from .context import validate_project_id

        if self.project_id is not None:
            try:
                validate_project_id(self.project_id)
            except CoreError as exc:
                raise ValueError("Scope requires one canonical project UUID") from exc
        tools = self.allowed_tools
        if (type(self.native_snapshot_reads) is not bool
                or (self.native_snapshot_reads and tools is None)):
            raise ValueError("Native snapshot reads require explicit tools")
        if tools is None:
            tools = frozenset(TOOL_SCHEMAS)
            if self.project_id is not None:
                tools -= {"rentgen_project_list", "rentgen_capabilities"}
        elif (
            type(tools) not in {list, tuple, set, frozenset}
            or not 1 <= len(tools) <= len(_SCHEMAS)
            or any(type(name) is not str for name in tools)
            or len(set(tools)) != len(tools)
            or not set(tools) <= _SCHEMAS.keys()
            or (self.project_id is not None and "rentgen_project_list" in tools)
        ):
            raise ValueError(
                "Expected unique known tools compatible with project scope"
            )
        object.__setattr__(self, "allowed_tools", frozenset(tools))
        if self.native_snapshot_reads and not self.allowed_tools.intersection(_PINNED_SNAPSHOTS):
            raise ValueError("Native snapshot reads require a source or draft tool")
        if self.native_snapshot_reads or self.allowed_tools.intersection(_NATIVE_READ):
            if (self.project_id is None or type(self.semantic) is not tuple
                    or len(self.semantic) != 3
                    or not isinstance(self.semantic[0], Path) or not self.semantic[0].is_absolute()
                    or (self.allowed_tools.intersection({_SEMANTIC_TOOL, _MODULE_TOOL}) and self.semantic[2] is None)
                    or (self.semantic[2] is not None and
                        (not isinstance(self.semantic[2], Path) or not self.semantic[2].is_absolute()))
                    or type(self.semantic[1]) is not str
                    or not re.fullmatch(_HASH["pattern"], self.semantic[1])):
                raise ValueError("Native reads require a project, module, SHA-256 and a cache for semantic queries")
        elif self.semantic is not None:
            raise ValueError("Native reads require an explicit --allow-tool")
        if self.project_id is not None and any(
            "project_id" not in _SCHEMAS[name]["required"] for name in tools
        ):
            raise ValueError("Project scope requires explicit project selectors")

    def require_tool(self, name):
        if name not in _SCHEMAS:
            raise CoreError(
                "UNKNOWN_TOOL", "Tool is not part of the local MCP allowlist"
            )
        if name not in self.allowed_tools:
            raise CoreError(
                "MCP_TOOL_FORBIDDEN", "Tool is outside this server's startup scope"
            )

    def require_project(self, arguments):
        if self.project_id is None:
            return
        # Called after schema validation. Check every structured project selector,
        # including SourceRef/proposal/expected_head; never interpret source text.
        pending = [arguments]
        while pending:
            value = pending.pop()
            if isinstance(value, dict):
                if "project_id" in value and value["project_id"] != self.project_id:
                    raise CoreError(
                        "MCP_PROJECT_FORBIDDEN",
                        "Project is outside this server's startup scope",
                    )
                pending.extend(value.values())
            elif isinstance(value, list):
                pending.extend(value)


def _invalid(message="Tool arguments do not match the declared schema"):
    return CoreError("INVALID_ARGUMENT", message)


def _known_argument_fields():
    pending = list(_SCHEMAS.values())
    names = set()
    while pending:
        schema = pending.pop()
        properties = schema.get("properties", {})
        names.update(properties)
        pending.extend(properties.values())
        pending.extend(schema.get("anyOf", []))
        if "items" in schema:
            pending.append(schema["items"])
    return frozenset(names)


_KNOWN_ARGUMENT_FIELDS = _known_argument_fields()


def _schema_error(path, rule, message, **details):
    # Paths and expected fields come from our schema, never from argument values.
    return CoreError(
        "INVALID_ARGUMENT", message, details={"path": path, "rule": rule, **details}
    )


def _validate(value, schema, path=""):
    """Interpret our narrow declared schemas with exact Python integer types.

    Standard JSON Schema accepts 1.0 as an integer; command DTOs intentionally
    reject floats and booleans instead of allowing implicit numeric coercion.
    """
    if "anyOf" in schema:
        for option in schema["anyOf"]:
            try:
                _validate(value, option, path)
                return
            except CoreError:
                pass
        raise _schema_error(
            path,
            "anyOf",
            "Expected one of the declared argument types",
            expected_types=[option["type"] for option in schema["anyOf"]],
        )
    kind = schema["type"]
    if kind == "null":
        if value is not None:
            raise _schema_error(path, "type", "Expected null", expected_type=kind)
    elif kind == "object":
        if type(value) is not dict:
            raise _schema_error(path, "type", "Expected an object", expected_type=kind)
        missing = set(schema["required"]) - value.keys()
        extra = value.keys() - schema["properties"].keys()
        if missing or extra:
            # Reflect only names already present in our published schemas. Unknown
            # names could contain credentials or instructions; report their count.
            raise _schema_error(
                path,
                "object_fields",
                "Add missing fields and remove fields not allowed by this tool schema",
                missing_fields=sorted(missing),
                unexpected_fields=sorted(extra & _KNOWN_ARGUMENT_FIELDS),
                unrecognized_field_count=len(extra - _KNOWN_ARGUMENT_FIELDS),
                allowed_fields=sorted(schema["properties"]),
            )
        for key, item in value.items():
            _validate(item, schema["properties"][key], path + "/" + key)
    elif kind == "array":
        if type(value) is not list:
            raise _schema_error(path, "type", "Expected an array", expected_type=kind)
        if not schema["minItems"] <= len(value) <= schema["maxItems"]:
            raise _schema_error(
                path,
                "item_count",
                "Array length is outside the allowed range",
                minimum=schema["minItems"],
                maximum=schema["maxItems"],
            )
        for index, item in enumerate(value):
            _validate(item, schema["items"], path + "/" + str(index))
    elif kind == "boolean":
        if type(value) is not bool:
            raise _schema_error(path, "type", "Expected a boolean", expected_type=kind)
    elif kind == "integer":
        if type(value) is not int:
            raise _schema_error(
                path,
                "type",
                "Expected an integer; booleans and floats are not accepted",
                expected_type=kind,
            )
        if not schema["minimum"] <= value <= schema["maximum"]:
            raise _schema_error(
                path,
                "range",
                "Integer is outside the allowed range",
                minimum=schema["minimum"],
                maximum=schema["maximum"],
            )
    elif kind == "string":
        if type(value) is not str:
            raise _schema_error(path, "type", "Expected a string", expected_type=kind)
        if not schema.get("minLength", 0) <= len(value) <= schema["maxLength"]:
            raise _schema_error(
                path,
                "string_length",
                "String length is outside the allowed range",
                minimum=schema.get("minLength", 0),
                maximum=schema["maxLength"],
            )
        if "pattern" in schema and re.fullmatch(schema["pattern"], value) is None:
            raise _schema_error(
                path,
                "pattern",
                "String does not match the required format",
                expected_pattern=schema["pattern"],
            )
        try:
            value.encode("utf-8")
        except UnicodeError as exc:
            raise _schema_error(
                path, "utf8", "String must encode as valid UTF-8"
            ) from exc


def validate_arguments(name, arguments, *, scope=None):
    if name not in _SCHEMAS:
        raise CoreError("UNKNOWN_TOOL", "Tool is not part of the local MCP allowlist")
    if name in _NATIVE_READ and type(scope) is not McpScope:
        raise CoreError("MCP_TOOL_FORBIDDEN", "Native read requires an explicit startup scope")
    if scope is not None:
        scope.require_tool(name)
    _validate(arguments, _SCHEMAS[name])
    if scope is not None:
        scope.require_project(arguments)
    if name in mcp_drafts.TOOLS:
        return mcp_drafts.prepare(
            name, arguments, max_argument_bytes=MAX_PROPOSAL_ARGUMENT_BYTES
        )
    if name == "rentgen_source_list":
        from .source_catalog import source_query

        source_query(
            query=arguments.get("query", ""),
            kind=arguments.get("kind", "all"),
            layer=arguments.get("layer"),
        )
    if name in (_PROPOSAL_TOOLS | {"rentgen_proposal_live_apply"}):
        if (
            len(
                json.dumps(
                    arguments,
                    ensure_ascii=False,
                    separators=(",", ":"),
                    allow_nan=False,
                ).encode("utf-8")
            )
            > MAX_PROPOSAL_ARGUMENT_BYTES
        ):
            raise _invalid("Proposal tool arguments exceed 24 KiB")
        source_ref = (
            arguments["source_ref"]
            if name == "rentgen_proposal_create"
            else arguments["proposal"]["source_ref"]
        )
        path = source_ref["relative_path"]
        validate_source_path(path)
        if len(path.encode("utf-8")) > 1024:
            raise _invalid("Proposal source path exceeds 1024 UTF-8 bytes")
    if "relative_path" in arguments:
        validate_source_path(arguments["relative_path"])


def validate_frame(raw):
    """Reject ambiguous/unbounded input before the SDK parses the protocol frame."""

    def pairs(items):
        result = {}
        for key, value in items:
            if key in result:
                raise ValueError("duplicate")
            result[key] = value
        return result

    def constant(_):
        raise ValueError("nonfinite")

    def number(value):
        result = float(value)
        if not math.isfinite(result):
            raise ValueError("nonfinite")
        return result

    if len(raw) > MAX_FRAME_BYTES:
        raise _invalid("MCP frame exceeds 64 KiB")
    try:
        text = raw.decode("utf-8", errors="strict")
        json.loads(
            text, object_pairs_hook=pairs, parse_constant=constant, parse_float=number
        )
        return text
    except (ValueError, UnicodeError, RecursionError) as exc:
        raise _invalid(
            "MCP frame must be strict UTF-8 JSON without duplicate keys"
        ) from exc


class _WorkerCancellations:
    """Deduplicate cancellation while an admitted SDK request retains its worker.

    SDK 1.30 responds to every cancellation while a shielded responder remains
    in flight. Keep only the at-most-eight admitted calls, and release each entry
    in its handler's finally block. No session-long request-ID cache is needed.
    """

    def __init__(self):
        self.active = {}

    def duplicate(self, text):
        document = json.loads(text)
        if (
            not isinstance(document, dict)
            or document.get("jsonrpc") != "2.0"
            or document.get("method") != "notifications/cancelled"
            or "id" in document
        ):
            return False
        from mcp.types import CancelledNotification

        try:
            notification = CancelledNotification.model_validate(document)
        except ValueError:
            return False  # The SDK owns protocol-shape errors.
        request_id = notification.params.requestId
        if request_id not in self.active:
            return False
        duplicate = self.active[request_id]
        self.active[request_id] = True
        return duplicate


class _BoundedInput:
    def __init__(self, stream, cancellations=None):
        self.stream = stream
        self.cancellations = cancellations

    def __aiter__(self):
        return self

    async def __anext__(self):
        import anyio

        while True:
            raw = await anyio.to_thread.run_sync(
                self.stream.readline, MAX_FRAME_BYTES + 1
            )
            if not raw:
                raise StopAsyncIteration
            text = validate_frame(raw)
            if self.cancellations is None or not self.cancellations.duplicate(text):
                return text


class _InstalledBuilder:
    def __init__(self, scanner):
        self.scanner = scanner

    def build(self, captured, *, output_path, work_dir):
        if self.scanner is None:
            raise CoreError(
                "GRAPH_ADAPTER_UNAVAILABLE",
                "Capture requires a scanner configured at server startup",
            )
        from rentgen_graph.snapshot_adapter import RentgenCapturedGoBuilder

        return RentgenCapturedGoBuilder(self.scanner).build(
            captured, output_path=output_path, work_dir=work_dir
        )


@dataclass(frozen=True)
class _ProposalToolResult:
    value: dict
    context: object
    permissions: frozenset = frozenset({"project:read", "source:edit"})
    family: str = "proposal"


def _proposal_permissions(ctx, permissions=frozenset({"project:read", "source:edit"})):
    with ctx.state.transaction(ctx.principal) as tx:
        tx.require_all(permissions)


def _proposal_required_permissions(name):
    permissions = frozenset({"project:read", "source:edit"})
    return (
        permissions | {"analysis:run"}
        if name == "rentgen_proposal_check"
        else permissions
    )


def _proposal_dispatch(runtime, principal, name, args, *, state_ctx=None):
    permissions = _proposal_required_permissions(name)
    state_ctx = state_ctx or runtime.state_context(
        principal, args["project_id"], permissions=permissions
    )
    try:
        from .sources import SourceRef
        from .proposals import ProposalLimits, create_proposal_presentation

        selected = SnapshotRef(
            args["project_id"], args["snapshot_id"], args["snapshot_id"]
        )
        value = (
            args["source_ref"]
            if name == "rentgen_proposal_create"
            else args["proposal"]["source_ref"]
        )
        ref = SourceRef(
            SnapshotRef(**value["snapshot"]),
            value["layer_id"],
            value["relative_path"],
            value["raw_sha256"],
        )
        if ref.snapshot != selected:
            raise CoreError(
                "SOURCE_REF_MISMATCH",
                "SourceRef does not match selected project/snapshot",
            )
        if name == "rentgen_proposal_create":
            encoded = args["replacement_base64"]
            try:
                replacement = base64.b64decode(encoded, validate=True)
            except (ValueError, binascii.Error) as exc:
                raise _invalid("Expected canonical base64 candidate") from exc
            if base64.b64encode(replacement).decode("ascii") != encoded:
                raise _invalid("Expected canonical base64 candidate")
            if len(replacement) > 8192:
                raise CoreError(
                    "PROPOSAL_LIMIT_EXCEEDED", "MCP candidate exceeds 8 KiB"
                )
        _proposal_permissions(state_ctx, permissions)
        if runtime.graph_reader_factory is None:
            from rentgen_graph.snapshot_adapter import RentgenGraphReaderFactory

            runtime = replace(runtime, graph_reader_factory=RentgenGraphReaderFactory())
        ctx = runtime.resolve(principal, args["project_id"], args["snapshot_id"])
        if name == "rentgen_proposal_check":
            from .diagnostics import diagnose_proposal_json

            _proposal_permissions(state_ctx, permissions)
            provider = runtime.diagnostic_provider
            if provider is None:
                raise CoreError(
                    "DIAGNOSTIC_RUNTIME_UNAVAILABLE",
                    "No trusted diagnostics provider is configured",
                )
            adapter = provider.for_profile(args["diagnostics_profile"])
            raw = json.dumps(
                args["proposal"],
                ensure_ascii=False,
                allow_nan=False,
                separators=(",", ":"),
            ).encode("utf-8")
            diagnostic = diagnose_proposal_json(
                ctx, raw, adapter, limits=ProposalLimits(1048576, 8192, 16384, 24576)
            )
            _proposal_permissions(state_ctx, permissions)
            return _ProposalToolResult(
                {
                    "diagnostic": asdict(diagnostic),
                    "tests": {"status": "not_run"},
                    "apply": {"status": "unavailable"},
                },
                state_ctx,
                permissions,
            )
        presentation = create_proposal_presentation(
            ctx, ref, replacement, limits=ProposalLimits(1048576, 8192, 16384, 24576)
        )
        result = {
            "proposal": json.loads(presentation.canonical_json.decode("utf-8")),
            "diff": asdict(presentation.diff),
            "tests": {"status": "not_run"},
            "apply": {"status": "unavailable"},
        }
        _proposal_permissions(state_ctx, permissions)
        return _ProposalToolResult(result, state_ctx, permissions)
    except BaseException:
        _proposal_permissions(state_ctx, permissions)
        raise


def _family_limit(family):
    if family == "source":
        # The original 2 MiB limit applies to the JSON payload. The SDK
        # duplicates it as escaped text and structured data on the wire.
        return 3 * MAX_RESULT_BYTES + 2 * MAX_FRAME_BYTES
    if family == "diff":
        from .snapshot_diff import MAX_DIFF_OUTPUT_BYTES

        return MAX_DIFF_OUTPUT_BYTES
    if family == "draft":
        return MAX_RESULT_BYTES
    if family in {"proposal", "admin"}:
        return MAX_PROPOSAL_RESULT_BYTES
    if family in _READ_FAMILIES:
        return MAX_RESULT_BYTES
    raise ValueError("Unknown protected output family")


def _wire_scope(ctx, permissions, request_id, family="proposal"):
    return {
        _OUTPUT_SCOPE: {
            "project_id": ctx.project_id,
            "permissions": sorted(permissions),
            "request_id": request_id,
            **({"family": family} if family != "proposal" else {}),
        }
    }


def _proposal_reply(result, request_id, protocol_request_id):
    from mcp.types import CallToolResult, JSONRPCResponse, TextContent

    try:
        payload = {"result": result.value, "request_id": request_id}
        text = json.dumps(
            payload, ensure_ascii=False, allow_nan=False, separators=(",", ":")
        )
        reply = CallToolResult(
            content=[TextContent(type="text", text=text)],
            structuredContent=payload,
            _meta=_wire_scope(
                result.context, result.permissions, request_id, result.family
            ),
        )
        # Use the installed SDK's exact stdio serialization, including duplicate
        # text/structured content, the actual caller ID, and terminating newline.
        wire = (
            JSONRPCResponse(
                jsonrpc="2.0",
                id=0 if protocol_request_id is None else protocol_request_id,
                result=reply.model_dump(by_alias=True, mode="json", exclude_none=True),
            )
            .model_dump_json(by_alias=True, exclude_none=True)
            .encode("utf-8")
            + b"\n"
        )
        if len(wire) > _family_limit(result.family):
            raise CoreError(
                "OUTPUT_LIMIT_EXCEEDED",
                "Protected SDK response exceeds its wire size limit",
            )
    except BaseException:
        _proposal_permissions(result.context, result.permissions)
        raise
    _proposal_permissions(result.context, result.permissions)
    return reply


def _diff_payload_hash(payload):
    canonical = json.dumps(
        payload, sort_keys=True, ensure_ascii=True, allow_nan=False,
        separators=(",", ":"),
    ).encode("ascii")
    return hashlib.sha256(canonical).hexdigest()


def _output_payload(text):
    def pairs(items):
        document = {}
        for key, value in items:
            if key in document:
                raise ValueError("Duplicate output key")
            document[key] = value
        return document

    def constant(_):
        raise ValueError("Non-finite output number")

    def number(value):
        result = float(value)
        if not math.isfinite(result):
            raise ValueError("Non-finite output number")
        return result

    return json.loads(text, object_pairs_hook=pairs, parse_constant=constant, parse_float=number)


def _diff_reply(runtime, principal, operation, request_id, protocol_request_id):
    from mcp.types import CallToolResult, JSONRPCResponse, TextContent
    from .snapshot_diff import DiffOperationResult, DiffOutputScope, authorize_diff_output

    if type(operation) is not DiffOperationResult or type(operation.output_scope) is not DiffOutputScope:
        raise CoreError("PROJECT_ACCESS_UNAVAILABLE", "Invalid protected comparison scope")
    scope = operation.output_scope
    try:
        payload = json.loads(_json({"result": {"snapshot_diff": operation.value}, "request_id": request_id}))
        reply = CallToolResult(
            content=[TextContent(type="text", text=_json(payload))],
            structuredContent=payload,
            _meta={_OUTPUT_SCOPE: {
                **asdict(scope),
                "family": "diff",
                "permissions": ["project:read"],
                "request_id": request_id,
                "protocol_request_id": 0 if protocol_request_id is None else protocol_request_id,
                "payload_sha256": _diff_payload_hash(payload),
            }},
        )
        dumped = reply.model_dump(by_alias=True, mode="json", exclude_none=True)
        _validated_diff_output(dumped, dumped["_meta"][_OUTPUT_SCOPE], dumped["_meta"][_OUTPUT_SCOPE]["protocol_request_id"])
        wire = JSONRPCResponse(
            jsonrpc="2.0", id=0 if protocol_request_id is None else protocol_request_id,
            result=dumped,
        ).model_dump_json(by_alias=True, exclude_none=True).encode("utf-8") + b"\n"
        if len(wire) > _family_limit("diff"):
            raise CoreError("OUTPUT_LIMIT_EXCEEDED", "Protected SDK response exceeds its wire size limit")
    except BaseException:
        authorize_diff_output(runtime, principal, scope)
        raise
    authorize_diff_output(runtime, principal, scope)
    return reply


def _validated_diff_output(result, scope, protocol_request_id):
    """Rebuild only immutable pair authority; never transfer an owned read session."""
    from .context import validate_project_id
    from .snapshot_diff import DiffOutputScope
    from .snapshots import validate_operation_id

    fields = {"project_id", "before_snapshot_id", "after_snapshot_id", "catalog_digest", "deadline"}
    extra = {"family", "permissions", "request_id", "protocol_request_id", "payload_sha256"}
    if type(scope) is not dict or set(scope) != fields | extra:
        raise ValueError("Invalid internal comparison scope")
    if scope["family"] != "diff" or scope["permissions"] != ["project:read"]:
        raise ValueError("Invalid comparison output authority")
    validate_project_id(scope["project_id"])
    validate_operation_id(scope["request_id"])
    if type(scope["protocol_request_id"]) is not type(protocol_request_id) or scope["protocol_request_id"] != protocol_request_id:
        raise ValueError("Comparison response belongs to another request")
    for field in ("before_snapshot_id", "after_snapshot_id", "catalog_digest", "payload_sha256"):
        if type(scope[field]) is not str or re.fullmatch(r"[0-9a-f]{64}", scope[field]) is None:
            raise ValueError("Invalid comparison output binding")
    if type(scope["deadline"]) is not float or not math.isfinite(scope["deadline"]) or scope["deadline"] <= 0:
        raise ValueError("Invalid comparison output deadline")
    content = result.get("content")
    structured = result.get("structuredContent")
    if (
        set(result) - {"content", "structuredContent", "isError", "_meta"}
        or type(result.get("_meta")) is not dict
        or set(result["_meta"]) != {_OUTPUT_SCOPE}
        or type(content) is not list or len(content) != 1
        or type(content[0]) is not dict or set(content[0]) != {"type", "text"}
        or content[0]["type"] != "text" or type(content[0]["text"]) is not str
        or type(structured) is not dict or result.get("isError") is True
    ):
        raise ValueError("Comparison requires both complete SDK representations")
    text_payload = json.loads(content[0]["text"])
    if (
        content[0]["text"] != _json(structured)
        or _diff_payload_hash(text_payload) != scope["payload_sha256"]
        or _diff_payload_hash(structured) != scope["payload_sha256"]
        or set(structured) != {"result", "request_id"}
        or structured["request_id"] != scope["request_id"]
        or type(structured["result"]) is not dict
        or set(structured["result"]) != {"snapshot_diff"}
    ):
        raise ValueError("Comparison output representations or request differ")
    value = structured["result"]["snapshot_diff"]
    if type(value) is not dict:
        raise ValueError("Invalid comparison document")
    for label, field in (("before_snapshot", "before_snapshot_id"), ("after_snapshot", "after_snapshot_id")):
        expected = {"project_id": scope["project_id"], "snapshot_id": scope[field], "manifest_hash": scope[field]}
        if value.get(label) != expected:
            raise ValueError("Comparison output pair differs from its authority")
    return DiffOutputScope(**{field: scope[field] for field in fields})


def _dispatch(runtime, principal, name, args, *, cancelled=lambda: False):
    if name in _PROPOSAL_TOOLS:
        return _proposal_dispatch(runtime, principal, name, args)
    if name == "rentgen_capabilities":
        return capability_report()
    if name == "rentgen_project_list":
        return runtime.registry.list_for(principal)
    project = args["project_id"]
    if name == "rentgen_project_head":
        return runtime.head(principal, project)
    if name in {"rentgen_capture", "rentgen_publication_receipt"}:
        ctx = runtime.state_context(
            principal,
            project,
            permissions={"analysis:run"} if name == "rentgen_capture" else (),
        )
        if name == "rentgen_publication_receipt":
            with ctx.state.transaction(principal) as tx:
                return tx.get_publication(args["operation_id"])
        head = dict(args["expected_head"])
        if head["snapshot"] is not None:
            head["snapshot"] = SnapshotRef(**head["snapshot"])
        return capture_and_publish(
            ctx,
            expected_head=ProjectHead(**head),
            operation_id=args["operation_id"],
            builder=runtime.graph_builder,
            cancelled=cancelled,
        )
    # Authenticate before importing/opening the graph adapter or generation.
    runtime.state_context(principal, project)
    if runtime.graph_reader_factory is None:
        from rentgen_graph.snapshot_adapter import RentgenGraphReaderFactory

        runtime = replace(runtime, graph_reader_factory=RentgenGraphReaderFactory())
    if name == "rentgen_source_list":
        page = dict(
            limit=args.get("limit", 100),
            cursor=args.get("cursor"),
            query=args.get("query", ""),
            kind=args.get("kind", "all"),
            layer=args.get("layer"),
        )
        return runtime._source_request(principal, project, args["snapshot_id"], page=page, cancelled=cancelled)
    if name in {"rentgen_graph_resolve", "rentgen_impact"}:
        ctx = runtime.resolve(principal, project, args["snapshot_id"])
        ref = ctx.sources.resolve(args["layer_id"], args["relative_path"])
        if name == "rentgen_graph_resolve":
            return ctx.graph.resolve_module(ref)
        return ctx.graph.impact(ref, depth=args.get("depth", 1))
    ref, raw = runtime._source_request(principal, project, args["snapshot_id"], layer=args["layer_id"],
                                       path=args["relative_path"], cancelled=cancelled)
    if len(raw) > MAX_SOURCE_BYTES:
        raise CoreError(
            "SOURCE_OUTPUT_LIMIT_EXCEEDED",
            "Use the local CLI to export sources larger than 1 MiB",
        )
    return {
        "ref": ref,
        "raw_sha256": ref.raw_sha256,
        "size_bytes": len(raw),
        "encoding": "base64",
        "data": base64.b64encode(raw).decode("ascii"),
    }


def _json_default(value):
    if is_dataclass(value):
        return asdict(value)
    raise TypeError("Unsupported tool result")


def _json(value):
    return json.dumps(
        value,
        default=_json_default,
        ensure_ascii=True,
        allow_nan=False,
        separators=(",", ":"),
    )


def _guard_source_reads(scope):
    return sys.platform == "linux" or (type(scope) is McpScope and scope.native_snapshot_reads)


def _source_binding(runtime, principal, project, snapshot):
    """Keep only a fingerprint on the SDK envelope between worker and writer."""
    from .resolver import ContextResolver

    registry = runtime.registry
    # Select the catalog under project:read using this same registration.
    _, registration, _, catalog = ContextResolver(registry)._select(principal, Explicit(project), snapshot)
    return _diff_payload_hash([
        str(registry.path), registration.project_id, str(registration.source_root),
        str(registration.state_root), registration.display_name, asdict(catalog),
    ])


def _validate_source_output(document, scope, project):
    """Validate both SDK representations and remove the private error marker."""
    result = document["result"]
    payload = result["structuredContent"]
    if (
        set(document) != {"jsonrpc", "id", "result"} or document["jsonrpc"] != "2.0"
        or type(document["id"]) not in {int, str}
        or type(scope["protocol_request_id"]) is not type(document["id"])
        or scope["protocol_request_id"] != document["id"] or scope["project_id"] != project
        or type(payload) is not dict
        or result["content"] != [{"type": "text", "text": _json(payload)}]
        or _diff_payload_hash(payload) != scope["payload_sha256"]
    ):
        raise ValueError("Invalid snapshot source output")
    expected = asdict(SnapshotRef(project, scope["snapshot_id"], scope["snapshot_id"]))
    fields = {"content", "structuredContent", "isError"}
    if result.get("isError") is True:
        if (set(result) != fields | {_SOURCE_ERROR} or result[_SOURCE_ERROR] != _diff_payload_hash(scope)
                or set(payload) != {"error"} or payload["error"]["request_id"] != scope["request_id"]):
            raise ValueError("Invalid snapshot source error")
        del result[_SOURCE_ERROR]
        return
    if (set(result) != fields or result["isError"] is not False
            or set(payload) != {"result", "request_id"} or payload["request_id"] != scope["request_id"]
            or type(payload["result"]) is not dict):
        raise ValueError("Invalid snapshot source result")
    body = payload["result"]
    if set(body) == {"entries", "next_cursor"} and type(body["entries"]) is list:
        rows = body["entries"]
    elif set(body) == {"ref", "raw_sha256", "size_bytes", "encoding", "data"}:
        rows = (body,)
    else:
        raise ValueError("Invalid snapshot source result")
    if any(row["ref"]["snapshot"] != expected for row in rows):
        raise ValueError("Source reference belongs to another snapshot")


def _execute(
    runtime, principal, name, arguments, *, protocol_request_id=None, scope=None,
    cancelled=lambda: False,
):
    from mcp.types import CallToolResult, TextContent

    request_id = str(uuid4())
    proposal_context = None
    private = None
    permissions = frozenset()
    family = "proposal"
    try:
        prepared = validate_arguments(name, arguments, scope=scope)
        require_operation(name)
        if name in _PINNED_SNAPSHOTS and type(scope) is McpScope and scope.native_snapshot_reads:
            runtime = replace(runtime, snapshot_core=scope.semantic[:2])
        if name in _SOURCE_TOOLS and _guard_source_reads(scope):
            # A server without --project may serve several projects. Bind this
            # reply to the validated request, never to a connection-wide default.
            selected = Explicit(arguments["project_id"])
            snapshot_id = arguments["snapshot_id"]
            private = _wire_scope(selected, {"project:read"}, request_id, "source")
            # A missing snapshot can fail selection. Its error still needs the
            # requested project's permission at the final delivery boundary.
            authority = private[_OUTPUT_SCOPE]
            authority.update(snapshot_id=snapshot_id, protocol_request_id=protocol_request_id, binding=None)
            authority["binding"] = _source_binding(runtime, principal, selected.project_id, snapshot_id)
        if name in mcp_generations.TOOLS:
            return mcp_generations.execute(runtime, principal, name, arguments, request_id, protocol_request_id)
        elif name == _DIFF_TOOL:
            from .snapshot_diff import compare_retained_pair

            operation = compare_retained_pair(
                runtime, principal, arguments["project_id"],
                arguments["before_snapshot_id"], arguments["after_snapshot_id"],
                limit=arguments.get("limit", 100), cursor=arguments.get("cursor"),
                cancelled=cancelled,
            )
            return _diff_reply(runtime, principal, operation, request_id, protocol_request_id)
        elif name in _NATIVE_READ:
            family = _NATIVE_READ[name]
            permissions = frozenset({"project:read"})
            proposal_context = runtime.state_context(
                principal, arguments["project_id"], permissions=permissions)
            if name == _BATCH_TOOL:
                value = runtime.source_batch(proposal_context, arguments["snapshot_id"],
                    scope.semantic, _json(arguments["refs"]), mcp=True, cancelled=cancelled)
            elif name == _MODULE_TOOL:
                value = runtime.module_source(proposal_context, arguments["snapshot_id"],
                    scope.semantic, arguments["path"], mcp=True, cancelled=cancelled,
                    verify_inputs=arguments.get("verify_inputs", False))
            else:
                value = runtime.semantic_query(proposal_context, arguments["snapshot_id"],
                    scope.semantic, arguments, cancelled=cancelled)
            result = _ProposalToolResult(value, proposal_context, permissions, family)
        elif name in mcp_drafts.TOOLS:
            family = "draft"
            permissions = mcp_drafts.permissions(name)
            proposal_context = runtime.state_context(
                principal, arguments["project_id"], permissions=permissions
            )
            value = mcp_drafts.dispatch(
                runtime, principal, name, arguments, prepared, proposal_context
            )
            result = _ProposalToolResult(
                {"draft": value}, proposal_context, permissions, family
            )
        elif name in _PROPOSAL_TOOLS:
            permissions = _proposal_required_permissions(name)
            proposal_context = runtime.state_context(
                principal,
                arguments["project_id"],
                permissions=permissions,
            )
            result = _proposal_dispatch(
                runtime, principal, name, arguments, state_ctx=proposal_context
            )
        elif name in _PROPOSAL_LIVE_TOOLS:
            from . import proposal_live_apply

            permissions = frozenset({"project:read", "source:edit", "analysis:run"})
            proposal_context = runtime.state_context(
                principal, arguments["project_id"], permissions=permissions
            )
            if name == "rentgen_proposal_live_apply":
                if runtime.graph_reader_factory is None:
                    from rentgen_graph.snapshot_adapter import RentgenGraphReaderFactory

                    runtime = replace(
                        runtime, graph_reader_factory=RentgenGraphReaderFactory()
                    )
                ctx = runtime.resolve(
                    principal,
                    arguments["project_id"],
                    arguments["snapshot_id"],
                )
                proposal_context = ctx
                from .proposals import ProposalLimits, parse_proposal

                raw = json.dumps(
                    arguments["proposal"],
                    ensure_ascii=False,
                    allow_nan=False,
                    separators=(",", ":"),
                ).encode("utf-8")
                proposal = parse_proposal(
                    ctx,
                    raw,
                    limits=ProposalLimits(1048576, 8192, 16384, 24576),
                )
                head = dict(arguments["expected_head"])
                if head["snapshot"] is not None:
                    head["snapshot"] = SnapshotRef(**head["snapshot"])
                value = proposal_live_apply.apply_live(
                    ctx,
                    arguments["operation_id"],
                    proposal,
                    expected_head=ProjectHead(**head),
                )
            elif name == "rentgen_proposal_live_undo":
                value = proposal_live_apply.undo_live(
                    proposal_context, arguments["operation_id"]
                )
            elif name == "rentgen_proposal_live_status":
                value = proposal_live_apply.get_live_status(
                    proposal_context, arguments["operation_id"]
                )
            else:
                value = proposal_live_apply.recover_live(
                    proposal_context,
                    arguments["operation_id"],
                    target=arguments["target"],
                )
            result = _ProposalToolResult(
                {"proposal_live": value}, proposal_context, permissions
            )
        elif name == _NATIVE_ARCHIVE_TOOL:
            from .native_resources import archive_native_run

            permissions = frozenset({"project:read", "project:admin"})
            family = "admin"
            # Keep the authenticated, snapshot-free context available so a
            # resolution failure after revocation can be redacted by the final
            # permission check, just like the local CLI command.
            proposal_context = runtime.state_context(
                principal, arguments["project_id"], permissions=permissions
            )
            if runtime.graph_reader_factory is None:
                from rentgen_graph.snapshot_adapter import RentgenGraphReaderFactory

                runtime = replace(
                    runtime, graph_reader_factory=RentgenGraphReaderFactory()
                )
            ctx = runtime.resolve(
                principal, arguments["project_id"], arguments["snapshot_id"]
            )
            proposal_context = ctx
            value = archive_native_run(
                ctx,
                arguments["operation_id"],
                namespace=arguments["namespace"],
                profile_id=arguments.get("profile_id"),
            )
            result = _ProposalToolResult(
                {"archive": value}, proposal_context, permissions, family
            )
        elif name in _METADATA_LIVE_TOOLS:
            from . import metadata_live_apply

            permissions = frozenset({"project:read", "source:edit", "analysis:run"})
            proposal_context = runtime.state_context(
                principal, arguments["project_id"], permissions=permissions
            )
            ctx = runtime.resolve(
                principal,
                arguments["project_id"],
                arguments["snapshot_id"],
            )
            proposal_context = ctx
            if name == "rentgen_metadata_live_apply":
                value = metadata_live_apply.apply_live(ctx, arguments["operation_id"])
            elif name == "rentgen_metadata_live_undo":
                value = metadata_live_apply.undo_live(ctx, arguments["operation_id"])
            elif name == "rentgen_metadata_live_status":
                value = metadata_live_apply.get_live_status(
                    ctx, arguments["operation_id"]
                )
            else:
                value = metadata_live_apply.recover_live(
                    ctx,
                    arguments["operation_id"],
                    target=arguments["target"],
                )
            result = _ProposalToolResult(
                {"metadata_live": value}, proposal_context, permissions, family
            )
        elif name in _OWNER_REPORT_TOOLS:
            from .owner_report_store import OwnerReportStore

            permissions = frozenset({"project:read"})
            family = "report"
            proposal_context = runtime.state_context(
                principal, arguments["project_id"], permissions=permissions
            )
            ctx = proposal_context
            SnapshotRef(
                ctx.project_id, arguments["snapshot_id"], arguments["snapshot_id"]
            )
            with ctx.state.transaction(ctx.principal) as tx:
                tx.get_snapshot(arguments["snapshot_id"])
            store = OwnerReportStore(Path(ctx.state.path).parent / "owner-reports")
            read_policy = (
                {"max_age_seconds": arguments["max_age_seconds"]}
                if "max_age_seconds" in arguments else {}
            )

            def authorize():
                _proposal_permissions(ctx, permissions)

            if name == "rentgen_owner_report_get":
                value = store.get(
                    arguments["report_id"],
                    expected_project_id=ctx.project_id,
                    expected_snapshot_id=arguments["snapshot_id"],
                    authorize=authorize,
                    **read_policy,
                )
                result = _ProposalToolResult(
                    {"owner_report": value}, proposal_context, permissions, family
                )
            else:
                receipts = store.list(
                    expected_project_id=ctx.project_id,
                    expected_snapshot_id=arguments["snapshot_id"],
                    authorize=authorize,
                    limit=arguments.get("limit", 100),
                    **read_policy,
                )
                value = [
                    {
                        key: receipt[key]
                        for key in (
                            "schema",
                            "report_id",
                            "project_id",
                            "snapshot_id",
                            "status",
                            "created_at",
                            "receipt_id",
                        ) + (("freshness",) if "freshness" in receipt else ())
                    }
                    for receipt in receipts
                ]
                result = _ProposalToolResult(
                    {"owner_reports": value}, proposal_context, permissions, family
                )
        else:
            result = _dispatch(
                runtime, principal, name, arguments,
                cancelled=cancelled,
            )
        if isinstance(result, _ProposalToolResult):
            return _proposal_reply(result, request_id, protocol_request_id)
        payload = {"result": result, "request_id": request_id}
        text = _json(payload)
        if len(text.encode("utf-8")) > MAX_RESULT_BYTES:
            raise CoreError(
                "OUTPUT_LIMIT_EXCEEDED",
                "Tool result exceeds 2 MiB; use a smaller page or the local CLI",
            )
        structured = json.loads(text)
        if private is not None:
            private[_OUTPUT_SCOPE]["payload_sha256"] = _diff_payload_hash(structured)
        return CallToolResult(
            content=[TextContent(type="text", text=text)],
            structuredContent=structured,
            _meta=private,
        )
    except CoreError as exc:
        payload = exc.to_dict(request_id)
    except ImportError:
        payload = CoreError(
            "GRAPH_ADAPTER_UNAVAILABLE", "Install the supported rentgen_graph package"
        ).to_dict(request_id)
    except KeyboardInterrupt:
        payload = CoreError(
            "OPERATION_INTERRUPTED",
            "Operation may have committed; reconcile the original operation receipt",
            details={"operation_id": arguments.get("operation_id")},
        ).to_dict(request_id)
    except (OSError, sqlite3.Error):
        payload = CoreError(
            "LOCAL_OPERATION_FAILED",
            "Local operation failed; no success receipt is asserted",
        ).to_dict(request_id)
    except Exception:
        payload = CoreError(
            "LOCAL_OPERATION_FAILED",
            "Local operation failed; no success receipt is asserted",
        ).to_dict(request_id)
    if proposal_context is not None:
        return _proposal_error_reply(
            payload,
            proposal_context,
            request_id,
            protocol_request_id,
            permissions,
            family,
        )
    error_meta = {}
    if private is not None:
        private[_OUTPUT_SCOPE]["payload_sha256"] = _diff_payload_hash(payload)
        # Error bodies have no source ref. Bind the project and selection in
        # a separate SDK field, recognizable even if _meta itself was lost.
        error_meta = {"_meta": private, _SOURCE_ERROR: _diff_payload_hash(private[_OUTPUT_SCOPE])}
    return CallToolResult(
        content=[TextContent(type="text", text=_json(payload))],
        structuredContent=payload,
        isError=True,
        **error_meta,
    )


def _proposal_error_reply(
    payload,
    ctx,
    request_id,
    protocol_request_id,
    permissions=frozenset({"project:read", "source:edit"}),
    family="proposal",
):
    from mcp.types import CallToolResult, JSONRPCResponse, TextContent

    def encode(document):
        reply = CallToolResult(
            content=[TextContent(type="text", text=_json(document))],
            structuredContent=document,
            isError=True,
            _meta=_wire_scope(ctx, permissions, request_id, family),
        )
        wire = (
            JSONRPCResponse(
                jsonrpc="2.0",
                id=0 if protocol_request_id is None else protocol_request_id,
                result=reply.model_dump(by_alias=True, mode="json", exclude_none=True),
            )
            .model_dump_json(by_alias=True, exclude_none=True)
            .encode("utf-8")
            + b"\n"
        )
        return reply, len(wire)

    reply, size = encode(payload)
    if size > _family_limit(family):
        reply, _ = encode(
            CoreError(
                "OUTPUT_LIMIT_EXCEEDED",
                "Protected SDK response exceeds its wire size limit",
            ).to_dict(request_id)
        )
    try:
        _proposal_permissions(ctx, permissions)
    except CoreError as exc:
        reply, _ = encode(exc.to_dict(request_id))
    except (OSError, sqlite3.Error):
        reply, _ = encode(
            CoreError(
                "PROJECT_ACCESS_UNAVAILABLE",
                "Current project permissions could not be verified",
            ).to_dict(request_id)
        )
    return reply


def create_server(runtime, principal, *, cancellations=None, scope=None):
    """Trusted composition only; callers cannot select identity through protocol data."""
    import anyio
    from mcp.server.lowlevel import Server
    from mcp.types import Tool, ToolAnnotations, CallToolResult, TextContent

    scope = McpScope() if scope is None else scope
    if type(scope) is not McpScope:
        raise ValueError("Expected an immutable MCP startup scope")
    server = Server("rentgen-local", version="1")
    limiter = anyio.CapacityLimiter(1)
    cancellations = cancellations or _WorkerCancellations()
    pending = 0

    @server.list_tools()
    async def list_tools():
        return [
            Tool(
                name=name,
                description=_DESCRIPTIONS[name],
                inputSchema=schema,
                annotations=ToolAnnotations(
                    readOnlyHint=name
                    not in mcp_drafts.WRITES
                    | {"rentgen_capture", _NATIVE_ARCHIVE_TOOL}
                    | _LIVE_SOURCE_WRITES,
                    destructiveHint=name in _LIVE_SOURCE_WRITES,
                    openWorldHint=False,
                ),
            )
            for name, schema in _SCHEMAS.items()
            if name in scope.allowed_tools and operation_supported(name)
        ]

    @server.call_tool(validate_input=False)
    async def call_tool(name, arguments):
        nonlocal pending
        if pending >= MAX_PENDING_CALLS:
            payload = CoreError(
                "SERVER_BUSY", "At most eight tool calls may be pending"
            ).to_dict(str(uuid4()))
            return CallToolResult(
                content=[TextContent(type="text", text=_json(payload))],
                structuredContent=payload,
                isError=True,
            )
        pending += 1
        request_id = server.request_context.request_id
        cancellations.active[request_id] = False
        try:
            result = await anyio.to_thread.run_sync(
                lambda: _execute(
                    runtime,
                    principal,
                    name,
                    arguments,
                    protocol_request_id=request_id,
                    scope=scope,
                    **({"cancelled": lambda: cancellations.active.get(request_id, False)}
                       if name in {_DIFF_TOOL, *_NATIVE_READ, "rentgen_capture"}
                       or (name in _SOURCE_TOOLS and _guard_source_reads(scope)) else {}),
                ),
                abandon_on_cancel=False,
                limiter=limiter,
            )
            # Deliver a pending SDK cancellation only after the worker finishes.
            # The SDK already responded to cancellation; do not respond twice.
            await anyio.lowlevel.checkpoint()
            return result
        finally:
            cancellations.active.pop(request_id, None)
            pending -= 1

    return server


class _GuardedOutput:
    """Authorize protected bytes after the SDK's actual final serialization.

    Internal metadata is generated by this transport, never by tool arguments.
    It is removed before public encoding. No request-ID cache or abandoned
    response scope is retained across calls. This is the supported stdio boundary;
    custom transports around create_server need their own output authorization.
    """

    def __init__(self, stream, runtime, principal, *, scope=None):
        self._stream = stream
        self._runtime = runtime
        self._principal = principal
        self._guard_sources = _guard_source_reads(scope)
        self._source_project = scope.project_id if scope is not None else None

    @staticmethod
    def _error(document, request_id, code, message):
        payload = CoreError(code, message).to_dict(request_id)
        return {
            "jsonrpc": "2.0",
            "id": document["id"],
            "result": {
                "content": [{"type": "text", "text": _json(payload)}],
                "structuredContent": payload,
                "isError": True,
            },
        }

    @staticmethod
    def _bytes(document):
        return (
            json.dumps(
                document, ensure_ascii=False, allow_nan=False, separators=(",", ":")
            ).encode("utf-8")
            + b"\n"
        )

    def _write(self, text):
        # A duplicate outer key can hide a protected first result from a
        # last-value parser while raw forwarding would still disclose it.
        # Refuse ambiguous frames before any write; no request ID is trusted.
        document = _output_payload(text)
        if type(document) is not dict:
            raise ValueError("Expected one MCP output object")
        result = document.get("result")
        meta = result.get("_meta") if type(result) is dict else None
        scope = meta.get(_OUTPUT_SCOPE) if type(meta) is dict else None
        marked = type(meta) is dict and _OUTPUT_SCOPE in meta
        structured = result.get("structuredContent") if type(result) is dict else None
        # SDK clients may consume either representation. Protect both, including
        # a text-only reply whose structured content was lost in serialization.
        payloads = [structured]
        content = result.get("content", []) if type(result) is dict else []
        malformed_text = False
        for item in content if type(content) is list else []:
            if type(item) is dict and item.get("type") == "text":
                try:
                    payloads.append(_output_payload(item.get("text", "")))
                except (ValueError, TypeError, RecursionError):
                    malformed_text = True
        diff_payload = any(
            type(payload) is dict and type(payload.get("result")) is dict
            and "snapshot_diff" in payload["result"] for payload in payloads
        )
        diff_scope = type(scope) is dict and scope.get("family") == "diff"
        generation_payload = any(mcp_generations.protected_payload(payload) for payload in payloads)
        if generation_payload or type(scope) is dict and scope.get("family") == "generation":
            raw = mcp_generations.guarded_bytes(document, result, scope, self._runtime, self._principal, self._bytes, self._error)
            return self._write_bytes(raw, text)
        if diff_payload or diff_scope:
            raw = self._diff_bytes(document, result, scope)
            return self._write_bytes(raw, text)
        # Every TextContent emitted by this owned server is strict JSON, for
        # success and error replies alike. Without internal scope, malformed
        # text cannot safely be treated as an ordinary result: a lost diff scope
        # and structured representation must not disclose corrupted text. SDK
        # incidental plaintext errors are normalized to the same bounded error.
        if malformed_text and not marked:
            raw = self._bytes(self._error(
                document, str(uuid4()), "PROJECT_ACCESS_UNAVAILABLE",
                "Unscoped tool output could not be verified",
            ))
            return self._write_bytes(raw, text)
        protected_keys = set()
        if type(result) is dict and _SOURCE_ERROR in result:
            protected_keys.add("source")
        draft_diagnostic = False
        for payload in payloads:
            body = payload.get("result") if type(payload) is dict else None
            if type(body) is dict:
                protected_keys |= {
                    "proposal",
                    "diagnostic",
                    "draft",
                    "archive",
                    "owner_report",
                    "owner_reports",
                    *_NATIVE_READ.values(),
                } & body.keys()
                # A damaged SDK frame can lose its scope and individual fields
                # while still carrying source bytes, paths or a page cursor.
                if self._guard_sources and (
                    {"ref", "raw_sha256", "data", "entries", "next_cursor"} & body.keys()
                ):
                    protected_keys.add("source")
                if type(body.get("draft")) is dict and "diagnostic" in body["draft"]:
                    draft_diagnostic = True
        protected = bool(protected_keys)
        if not marked and not protected:
            raw = text.encode("utf-8")
        else:
            request_id = str(uuid4())
            if marked:
                del meta[_OUTPUT_SCOPE]
                if not meta:
                    del result["_meta"]
            try:
                from .context import validate_project_id

                family = (
                    scope.get("family", "proposal") if type(scope) is dict else None
                )
                expected_keys = {
                    "project_id",
                    "permissions",
                    "request_id",
                } | ({"family"} if family in {"draft", "admin", *_READ_FAMILIES} else set())
                if family == "source":
                    expected_keys.update({"snapshot_id", "binding", "payload_sha256", "protocol_request_id"})
                if (
                    type(scope) is not dict
                    or family not in {"draft", "proposal", "admin", *_READ_FAMILIES}
                    or set(scope) != expected_keys
                ):
                    raise ValueError("Invalid internal output scope")
                if (
                    ("draft" in protected_keys and family != "draft")
                    or (
                        bool({"proposal", "diagnostic"} & protected_keys)
                        and family != "proposal"
                    )
                    or ("archive" in protected_keys and family != "admin")
                    or ("source" in protected_keys and family != "source")
                    or any(key in protected_keys and family != key for key in _NATIVE_READ.values())
                    or (
                        bool({"owner_report", "owner_reports"} & protected_keys)
                        and family != "report"
                    )
                ):
                    raise ValueError("Invalid internal output family")
                validate_project_id(scope["project_id"])
                from .snapshots import validate_operation_id

                validate_operation_id(scope["request_id"])
                request_id = scope["request_id"]
                permissions = scope["permissions"]
                if family == "draft":
                    allowed = (
                        ["project:read"],
                        ["project:read", "source:edit"],
                        ["analysis:run", "project:read", "source:edit"],
                    )
                elif family == "admin":
                    allowed = (["project:admin", "project:read"],)
                elif family in _READ_FAMILIES:
                    allowed = (["project:read"],)
                else:
                    allowed = (
                        ["project:read", "source:edit"],
                        ["analysis:run", "project:read", "source:edit"],
                    )
                if type(permissions) is not list or permissions not in allowed:
                    raise ValueError("Invalid internal output permissions")
                if family == "source":
                    if not self._guard_sources:
                        raise ValueError("Unexpected protected source output")
                    _validate_source_output(document, scope, self._source_project or scope["project_id"])
                if family in _NATIVE_READ.values() and (family in protected_keys or not result.get("isError")):
                    if (malformed_text or len(payloads) != 2 or payloads[0] != payloads[1]
                            or result.get("isError") or protected_keys != {family}
                            or structured["request_id"] != request_id):
                        raise ValueError("Invalid native read output")
                    binding = f"semantic-v1\0{self._runtime.registry_path}\0{scope['project_id']}"
                    if structured["result"][family]["scope"] != hashlib.sha256(binding.encode()).hexdigest():
                        raise ValueError("Native read output belongs to a different project")
                if (
                    "diagnostic" in protected_keys or draft_diagnostic
                ) and "analysis:run" not in permissions:
                    raise ValueError("Insufficient internal diagnostic permissions")
                raw = self._bytes(document)
                if len(raw) > _family_limit(family):
                    raw = self._bytes(
                        self._error(
                            document,
                            request_id,
                            "OUTPUT_LIMIT_EXCEEDED",
                            "Protected SDK response exceeds its wire size limit",
                        )
                    )
            except Exception:
                raw = self._bytes(
                    self._error(
                        document,
                        request_id,
                        "PROJECT_ACCESS_UNAVAILABLE",
                        "Protected output scope could not be verified",
                    )
                )
            else:
                # All transformations and size checks precede this last access
                # check. Write and flush run synchronously in this same worker.
                try:
                    if family == "source" and not (result["isError"] and scope["binding"] is None):
                        current = _source_binding(self._runtime, self._principal, scope["project_id"], scope["snapshot_id"])
                        if current != scope["binding"]:
                            raise ValueError("Source snapshot changed before delivery")
                    else:
                        self._runtime.state_context(
                            self._principal,
                            scope["project_id"],
                            permissions=frozenset(permissions),
                        )
                except Exception as exc:
                    forbidden = (
                        isinstance(exc, CoreError) and exc.code == "PROJECT_FORBIDDEN"
                    )
                    raw = self._bytes(
                        self._error(
                            document,
                            request_id,
                            "PROJECT_FORBIDDEN"
                            if forbidden
                            else "PROJECT_ACCESS_UNAVAILABLE",
                            "Current project access was denied"
                            if forbidden
                            else "Current project permissions could not be verified",
                        )
                    )
        return self._write_bytes(raw, text)

    def _diff_bytes(self, document, result, scope):
        request_id = str(uuid4())
        try:
            validated = _validated_diff_output(result, scope, document["id"])
            request_id = scope["request_id"]
            del result["_meta"][_OUTPUT_SCOPE]
            if not result["_meta"]:
                del result["_meta"]
            raw = self._bytes(document)
            if len(raw) > _family_limit("diff"):
                raw = self._bytes(self._error(document, request_id, "OUTPUT_LIMIT_EXCEEDED", "Protected SDK response exceeds its wire size limit"))
        except Exception:
            return self._bytes(self._error(document, request_id, "PROJECT_ACCESS_UNAVAILABLE", "Protected comparison scope could not be verified"))
        try:
            from .snapshot_diff import authorize_diff_output

            # The worker that owns the retained sessions has already drained.
            # Recheck this immutable authority after encoding, immediately before
            # the synchronous write in this output worker.
            authorize_diff_output(self._runtime, self._principal, validated)
        except CoreError as exc:
            return self._bytes(self._error(document, request_id, exc.code, exc.message))
        except Exception:
            return self._bytes(self._error(document, request_id, "PROJECT_ACCESS_UNAVAILABLE", "Current comparison authority could not be verified"))
        return raw

    def _write_bytes(self, raw, text):
        remaining = memoryview(raw)
        while remaining:
            written = self._stream.write(remaining)
            if type(written) is not int or written <= 0 or written > len(remaining):
                raise OSError("Local MCP output write failed")
            remaining = remaining[written:]
        self._stream.flush()
        return len(text)

    async def write(self, text):
        import anyio

        return await anyio.to_thread.run_sync(
            self._write, text, abandon_on_cancel=False
        )

    async def flush(self):
        # The guarded write already flushed before releasing its worker.
        return None


async def serve(runtime, principal, scope=None):
    from mcp.server.stdio import stdio_server

    cancellations = _WorkerCancellations()
    server = create_server(runtime, principal, cancellations=cancellations, scope=scope)
    stdin = _BoundedInput(sys.stdin.buffer, cancellations)
    stdout = _GuardedOutput(sys.stdout.buffer, runtime, principal, scope=scope)
    async with stdio_server(stdin=stdin, stdout=stdout) as (read, write):
        await server.run(read, write, server.create_initialization_options())


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(
        description="Local Rentgen MCP over stdio; tools reflect OS capabilities", allow_abbrev=False
    )
    parser.add_argument("--registry", type=Path, required=True)
    parser.add_argument("--identity-profile", type=Path)
    parser.add_argument("--scanner", type=Path)
    parser.add_argument("--scanner-sha256")
    parser.add_argument("--project", action="append", metavar="PROJECT_UUID")
    parser.add_argument("--allow-tool", action="append", metavar="TOOL")
    parser.add_argument("--semantic-module", type=Path)
    parser.add_argument("--semantic-sha256")
    parser.add_argument("--semantic-cache", type=Path)
    parser.add_argument("--native-snapshot-reads", action="store_true")
    parser.add_argument("--native-capture-checkpoints", action="store_true",
                        help="Use a pinned Rust reader only during explicitly scoped Linux capture")
    args = parser.parse_args(argv)
    if args.project is not None and len(args.project) != 1:
        parser.error("--project must be supplied exactly once")
    try:
        capture_core = None
        semantic = args.semantic_module, args.semantic_sha256, args.semantic_cache
        if args.native_capture_checkpoints:
            # A read-only launch must never implicitly enable capture, or vice versa.
            tools = set(args.allow_tool or ())
            if (sys.platform != "linux" or not args.project or "rentgen_capture" not in tools
                    or not tools <= {"rentgen_capture", "rentgen_project_head"}
                    or args.native_snapshot_reads or args.semantic_cache is not None
                    or None in (args.scanner, args.scanner_sha256, *semantic[:2])):
                raise ValueError("Capture checkpoints require one Linux project, capture tools and both pins")
            capture_core = semantic[:2]
            semantic = None
        scope = McpScope(
            project_id=args.project[0] if args.project else None,
            allowed_tools=args.allow_tool,
            semantic=semantic if semantic and any(v is not None for v in semantic) else None,
            native_snapshot_reads=args.native_snapshot_reads,
        )
    except ValueError as exc:
        parser.error(str(exc))
    try:
        import anyio

        principal = current_local_principal(identity_profile=args.identity_profile)
        try:
            from rentgen_diagnostics.installed import InstalledDiagnostics

            diagnostics = InstalledDiagnostics()
        except ImportError:
            diagnostics = None
        if sys.platform == "linux":
            from ._linux_capture import LinuxCaptureBackend

            builder = LinuxCaptureBackend(args.scanner, args.scanner_sha256, checkpoint_core=capture_core)
        else:
            if args.scanner_sha256 is not None:
                raise CoreError("INVALID_ARGUMENT", "Scanner SHA-256 configuration requires Linux")
            builder = _InstalledBuilder(args.scanner)
        runtime = LocalRuntime(
            args.registry,
            graph_builder=builder,
            diagnostic_provider=diagnostics,
        )
        anyio.run(serve, runtime, principal, scope)
        return 0
    except KeyboardInterrupt:
        print(
            "Local MCP interrupted; reconcile any capture by its original operation receipt",
            file=sys.stderr,
        )
    except Exception:
        print(
            "Local MCP stopped; invalid transport input or local runtime failure",
            file=sys.stderr,
        )
    return 2


if __name__ == "__main__":
    raise SystemExit(main())
