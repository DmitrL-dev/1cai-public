"""Local OS CLI. Console entry point: rentgen_core.cli:main.

Normal stdout is one JSON envelope; --help is human-readable. Principal IDs are
never command arguments; identity-profile is trusted local startup configuration.
This adapter is not suitable for serving remote requests.
"""
import argparse
from dataclasses import asdict, dataclass, is_dataclass, replace
import base64
import json
from pathlib import Path
import sqlite3
import sys
from typing import Callable
from uuid import uuid4

from .errors import CoreError
from .local import LocalRuntime
from .local_identity import current_local_principal, initialize_local_identity
from .capabilities import capability_report, require_operation
from .registry import ProjectRegistry, ProjectSummary
from .source_configuration import SourceLayerSpec, configure_source_layers
from .context import Principal, SnapshotRef
from .publication import capture_and_publish
from .resolver import require_snapshot
from .snapshots import ProjectHead, validate_operation_id
from .sources import SourceRef
from .owner_report_store import MAX_FRESHNESS_SECONDS

_MAX_JSON_BYTES = 1024 * 1024
_OWNER_REPORT_OUTPUT_LIMIT = 2 * 1024**2 + 8192
_METADATA_TREE_LIMITS = {
    "max_files": 1024,
    "max_file_bytes": 256 * 1024,
    "max_total_bytes": 512 * 1024,
}
_EDT_ATTRIBUTE_LIMITS = {
    "max_files": 256,
    "max_file_bytes": 1024 * 1024,
    "max_total_bytes": 16 * 1024 * 1024,
    "max_children": 20_000,
}
_EDT_INVENTORY_LIMITS = {
    "max_xml_bytes": 4 * 1024**2,
    "max_nodes": 50_000,
    "max_depth": 64,
    "max_inventory": 20_000,
    "max_collection": 200,
    "max_total_bytes": 64 * 1024**2,
    "max_asset_bytes": 16 * 1024**2,
    "max_mdo_files": 2048,
    "max_identities": 20_000,
}
_EDT_IDENTITY_THREE_WAY_LIMITS = {
    "max_input_bytes": 8 * 1024**2,
    "max_objects": 20_000,
    "max_owners": 20_000,
    "max_layers": 64,
    "max_rows": 20_000,
}


_PINNED_SNAPSHOT_COMMANDS = frozenset({"source-list", "source-read", "draft-start", "draft-edit", "draft-save"})


class _Parser(argparse.ArgumentParser):
    def error(self, message):
        raise CoreError("INVALID_ARGUMENT", message)


class _Once(argparse.Action):
    def __call__(self, parser, namespace, values, option_string=None):
        seen = getattr(namespace, "_provided_once", None)
        if seen is None:
            seen = set()
            setattr(namespace, "_provided_once", seen)
        if self.dest in seen:
            raise CoreError("INVALID_ARGUMENT", "Repeated option: " + option_string)
        seen.add(self.dest)
        setattr(namespace, self.dest, values)


def _owner_report_max_age(value):
    try:
        seconds = int(value)
        if 1 <= seconds <= MAX_FRESHNESS_SECONDS:
            return seconds
    except ValueError:
        pass
    raise argparse.ArgumentTypeError(
        f"Report maximum age must be an integer between 1 and {MAX_FRESHNESS_SECONDS} seconds"
    )


def _parser():
    parser = _Parser(
        prog="rentgen", description="Explicit local projects; use capabilities for OS support."
    )
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("capabilities", allow_abbrev=False)
    for name in ("identity", "identity-init"):
        command = commands.add_parser(name, allow_abbrev=False)
        command.add_argument("--identity-profile", type=Path, action=_Once)
    for name in (
        "export-analyze",
        "registry-init",
        "project-register",
        "project-list",
        "project-head",
        "layers-get",
        "layers-set",
        "publication-receipt",
        "generation-attribution",
        "generation-verify",
        "state-migrate",
        "state-upgrade-access",
        "state-upgrade-workflows",
        "membership-list",
        "membership-set",
        "membership-revoke",
        "membership-receipt",
        "capture",
        "source-list",
        "semantic-query",
        "source-batch",
        "module-source",
        "snapshot-git-base",
        "metadata-summary",
        "metadata-search",
        "metadata-object",
        "snapshot-diff",
        "source-read",
        "graph-resolve",
        "impact",
        "proposal-create",
        "proposal-diff",
        "proposal-check",
        "proposal-platform-check",
        "proposal-platform-result",
        "proposal-live-apply",
        "proposal-live-undo",
        "proposal-live-status",
        "proposal-live-recover",
        "test-profile-register",
        "test-profile-list",
        "test-profile-disable",
        "edt-profile-register",
        "edt-profile-list",
        "edt-profile-disable",
        "metadata-plan",
        "metadata-materialize",
        "edt-attribute-plan",
        "edt-inventory",
        "edt-inventory-plan",
        "metadata-preview",
        "metadata-result",
        "metadata-evidence",
        "metadata-workspace-create",
        "metadata-workspace-apply",
        "metadata-workspace-undo",
        "metadata-workspace-status",
        "metadata-workspace-recover",
        "metadata-live-apply",
        "metadata-live-undo",
        "metadata-live-status",
        "metadata-live-recover",
        "native-archive",
        "proposal-test",
        "proposal-test-result",
        "test-run-qualify",
        "draft-save",
        "draft-start",
        "draft-edit",
        "draft-get",
        "draft-list",
        "draft-history",
        "draft-archive",
        "draft-restore",
        "draft-receipt",
        "owner-report-build",
        "owner-report-save",
        "owner-report-get",
        "owner-report-list",
    ):
        command = commands.add_parser(name, allow_abbrev=False)
        command.add_argument("--registry", required=True, type=Path, action=_Once)
        command.add_argument("--identity-profile", type=Path, action=_Once)
        if name not in ("registry-init", "project-register", "project-list"):
            command.add_argument("--project", required=True, action=_Once)
        if name in _PINNED_SNAPSHOT_COMMANDS:
            command.add_argument("--semantic-module", type=Path, action=_Once)
            command.add_argument("--semantic-sha256", action=_Once)
        if name in {"semantic-query", "source-batch", "module-source", "snapshot-git-base"}:
            command.add_argument("--snapshot", required=True, action=_Once)
            command.add_argument("--semantic-module", type=Path, required=True, action=_Once)
            command.add_argument("--semantic-sha256", required=True, action=_Once)
        if name == "snapshot-git-base":
            command.add_argument("--base-snapshot", required=True, action=_Once)
            command.add_argument("--base-commit", required=True, action=_Once)
            command.add_argument("--tip-commit", required=True, action=_Once)
            command.add_argument("--current-commit", action=_Once)
            command.add_argument("--current-snapshot", action=_Once)
            command.add_argument("--plan-cursor", action=_Once)
            module_choice = command.add_mutually_exclusive_group()
            module_choice.add_argument("--plan-module", action=_Once)
            module_choice.add_argument("--follow-plan-module", action=_Once)
            module_choice.add_argument("--plan-descriptor", action=_Once)
            command.add_argument("--current-module-layer", action=_Once)
            command.add_argument("--upstream-module-layer", action=_Once)
            command.add_argument("--expect-plan-id", action=_Once)
            command.add_argument("--draft-commit", action=_Once)
            command.add_argument("--draft-id", action=_Once)
            command.add_argument("--revision", type=int, action=_Once)
            command.add_argument("--repository", type=Path, required=True, action=_Once)
            command.add_argument("--git-executable", type=Path, required=True, action=_Once)
            command.add_argument("--git-sha256", required=True, action=_Once)
        elif name == "source-batch":
            command.add_argument("--refs", required=True, action=_Once)
        elif name == "module-source":
            command.add_argument("--semantic-cache", type=Path, required=True, action=_Once)
            command.add_argument("--path", required=True, action=_Once)
            command.add_argument("--verify-inputs", action="store_true")
        elif name == "semantic-query":
            command.add_argument("--semantic-cache", type=Path, required=True, action=_Once)
            command.add_argument("--query", required=True, action=_Once)
            command.add_argument("--path", action=_Once)
            command.add_argument("--name", action=_Once)
            command.add_argument("--layer", action=_Once)
            command.add_argument("--type", dest="metadata_type", action=_Once)
            command.add_argument("--offset", type=int, default=0, action=_Once)
        elif name == "export-analyze":
            command.add_argument("--archive", type=Path, required=True, action=_Once)
            command.add_argument("--archive-sha256", required=True, action=_Once)
            command.add_argument("--input-core", type=Path, required=True, action=_Once)
            command.add_argument("--input-core-sha256", required=True, action=_Once)
            command.add_argument("--query", default="", action=_Once)
            command.add_argument("--limit", type=int, default=50, action=_Once)
        elif name in {"metadata-summary", "metadata-search", "metadata-object"}:
            command.add_argument("--snapshot", required=True, action=_Once)
            command.add_argument("--layer", required=name == "metadata-object", action=_Once)
            if name == "metadata-search":
                command.add_argument("--query", default="", action=_Once)
                command.add_argument("--type", dest="metadata_type", action=_Once)
                command.add_argument("--limit", type=int, default=100, action=_Once)
            if name == "metadata-object":
                command.add_argument("--path", required=True, action=_Once)
        elif name == "metadata-materialize":
            for label in ("base", "current", "upstream"):
                command.add_argument(
                    "--" + label + "-json", type=Path, required=True, action=_Once
                )
            for limit, ceiling in _METADATA_TREE_LIMITS.items():
                command.add_argument(
                    "--" + limit.replace("_", "-"),
                    type=int,
                    default=ceiling,
                    action=_Once,
                )
        elif name == "edt-attribute-plan":
            for label in ("base", "current", "upstream"):
                command.add_argument(
                    "--" + label + "-json", type=Path, required=True, action=_Once
                )
            for limit, ceiling in _EDT_ATTRIBUTE_LIMITS.items():
                command.add_argument(
                    "--" + limit.replace("_", "-"),
                    type=int,
                    default=ceiling,
                    action=_Once,
                )
        elif name == "edt-inventory-plan":
            for label in ("base", "current", "upstream"):
                command.add_argument(
                    "--" + label + "-json", type=Path, required=True, action=_Once
                )
            for limit, ceiling in _EDT_IDENTITY_THREE_WAY_LIMITS.items():
                command.add_argument(
                    "--" + limit.replace("_", "-"),
                    type=int,
                    default=ceiling,
                    action=_Once,
                )
        elif name == "edt-inventory":
            command.add_argument("--snapshot", required=True, action=_Once)
            command.add_argument("--layer-id", action=_Once)
            for limit, ceiling in _EDT_INVENTORY_LIMITS.items():
                command.add_argument(
                    "--" + limit.replace("_", "-"),
                    type=int,
                    default=ceiling,
                    action=_Once,
                )
        elif name.startswith("metadata-"):
            command.add_argument("--snapshot", required=True, action=_Once)
            if name == "metadata-plan":
                command.add_argument(
                    "--request-json", type=Path, required=True, action=_Once
                )
            if name == "metadata-preview":
                command.add_argument(
                    "--plan-json", type=Path, required=True, action=_Once
                )
                command.add_argument("--profile-id", required=True, action=_Once)
            if name in {
                "metadata-preview",
                "metadata-result",
                "metadata-evidence",
                "metadata-workspace-create",
                "metadata-workspace-apply",
                "metadata-workspace-undo",
                "metadata-workspace-status",
                "metadata-workspace-recover",
                "metadata-live-apply",
                "metadata-live-undo",
                "metadata-live-status",
                "metadata-live-recover",
            }:
                command.add_argument("--operation-id", required=True, action=_Once)
            if name == "metadata-evidence":
                command.add_argument(
                    "--evidence-json", type=Path, required=True, action=_Once
                )
            if name.startswith("metadata-workspace-"):
                command.add_argument(
                    "--workspace", type=Path, required=True, action=_Once
                )
            if name == "metadata-workspace-recover":
                command.add_argument(
                    "--target",
                    choices=("original", "candidate"),
                    required=True,
                    action=_Once,
                )
            if name == "metadata-live-recover":
                command.add_argument(
                    "--target",
                    choices=("original",),
                    required=True,
                    action=_Once,
                )
        elif name == "native-archive":
            command.add_argument("--snapshot", required=True, action=_Once)
            command.add_argument("--operation-id", required=True, action=_Once)
            command.add_argument(
                "--namespace",
                choices=("platform-checks", "test-runs", "metadata-runs"),
                required=True,
                action=_Once,
            )
            command.add_argument("--profile-id", action=_Once)
        elif name == "project-register":
            for option in ("source-root", "state-root"):
                command.add_argument(
                    "--" + option, type=Path, required=True, action=_Once
                )
            command.add_argument("--name", required=True, action=_Once)
            command.add_argument("--source-format", choices=("unknown", "designer_xml", "edt"),
                                 default="unknown", action=_Once)
        elif name == "layers-set":
            command.add_argument(
                "--expected-revision", type=int, required=True, action=_Once
            )
            command.add_argument(
                "--layers-json", type=Path, required=True, action=_Once
            )
        elif name in {"generation-attribution", "generation-verify"}:
            command.add_argument("--generation-relpath", required=True, action=_Once)
        elif name == "publication-receipt":
            command.add_argument("--operation-id", required=True, action=_Once)
        elif name in {"proposal-platform-result", "proposal-test-result", "test-run-qualify"}:
            command.add_argument("--operation-id", required=True, action=_Once)
            if name == "proposal-platform-result":
                command.add_argument("--verify-draft-id", action=_Once)
                command.add_argument("--save-operation-id", action=_Once)
                command.add_argument("--revision", type=int, action=_Once)
                command.add_argument("--platform-sha256", action=_Once)
                command.add_argument("--semantic-module", type=Path, action=_Once)
                command.add_argument("--semantic-sha256", action=_Once)
        elif name.startswith("proposal-live-"):
            command.add_argument("--operation-id", required=True, action=_Once)
            if name == "proposal-live-apply":
                command.add_argument("--snapshot", required=True, action=_Once)
                command.add_argument(
                    "--proposal-json", type=Path, required=True, action=_Once
                )
                command.add_argument(
                    "--expected-head-json", type=Path, required=True, action=_Once
                )
            if name == "proposal-live-recover":
                command.add_argument(
                    "--target", choices=("original",), required=True, action=_Once
                )
        elif name in {"test-profile-register", "edt-profile-register"}:
            command.add_argument(
                "--profile-json", type=Path, required=True, action=_Once
            )
        elif name in {"test-profile-disable", "edt-profile-disable"}:
            command.add_argument("--profile-id", required=True, action=_Once)
        elif name in {
            "state-migrate",
            "state-upgrade-access",
            "state-upgrade-workflows",
        }:
            command.add_argument(
                "--backup-directory", type=Path, required=True, action=_Once
            )
            command.add_argument(
                "--operation-id", required=name != "state-migrate", action=_Once
            )
        elif name == "membership-list":
            command.add_argument("--limit", type=int, action=_Once)
            command.add_argument("--after-principal-json", type=Path, action=_Once)
        elif name == "membership-receipt":
            command.add_argument("--operation-id", required=True, action=_Once)
        elif name in {"membership-set", "membership-revoke"}:
            command.add_argument(
                "--principal-json", type=Path, required=True, action=_Once
            )
            command.add_argument("--operation-id", required=True, action=_Once)
            command.add_argument(
                "--expected-revision", type=int, required=True, action=_Once
            )
            if name == "membership-set":
                command.add_argument(
                    "--permissions-json", type=Path, required=True, action=_Once
                )
        elif name == "capture":
            command.add_argument("--scanner", type=Path, action=_Once)
            command.add_argument("--semantic-module", type=Path, action=_Once,
                                 help="Optional pinned Linux x64 checkpoint reader for this capture")
            command.add_argument("--semantic-sha256", action=_Once)
            command.add_argument(
                "--scanner-sha256", action=_Once,
                help="Trusted SHA-256 of the static Linux x64 scanner",
            )
            command.add_argument("--operation-id", action=_Once)
            command.add_argument("--expected-head-json", type=Path, action=_Once)
        elif name.startswith("owner-report-"):
            command.add_argument("--store", type=Path, required=True, action=_Once)
            command.add_argument("--snapshot", required=True, action=_Once)
            if name == "owner-report-build":
                command.add_argument(
                    "--profile", type=Path, required=True, action=_Once
                )
                command.add_argument("--report-id", action=_Once)
            elif name == "owner-report-save":
                command.add_argument(
                    "--report-json", type=Path, required=True, action=_Once
                )
                command.add_argument("--report-id", action=_Once)
            elif name == "owner-report-get":
                command.add_argument("--report-id", required=True, action=_Once)
            else:
                command.add_argument("--limit", type=int, default=100, action=_Once)
            if name in {"owner-report-get", "owner-report-list"}:
                command.add_argument(
                    "--max-age-seconds", type=_owner_report_max_age, action=_Once,
                    help="Add a freshness view using the host clock; stored receipts stay unchanged",
                )
        if name.startswith("draft-"):
            if name not in {"draft-list", "draft-receipt"}:
                command.add_argument("--draft-id", required=True, action=_Once)
            if name in {
                "draft-save",
                "draft-start",
                "draft-edit",
                "draft-archive",
                "draft-restore",
                "draft-receipt",
            }:
                command.add_argument("--operation-id", required=True, action=_Once)
            if name in {"draft-save", "draft-edit", "draft-archive", "draft-restore"}:
                command.add_argument(
                    "--expected-revision", type=int, required=True, action=_Once
                )
            if name in {"draft-save", "draft-start", "draft-edit"}:
                command.add_argument("--snapshot", required=True, action=_Once)
            if name == "draft-save":
                command.add_argument(
                    "--proposal-json", type=Path, required=True, action=_Once
                )
            if name in {"draft-save", "draft-start"}:
                command.add_argument("--title", required=True, action=_Once)
            if name == "draft-start":
                command.add_argument(
                    "--source-ref-json", type=Path, required=True, action=_Once
                )
            if name == "draft-edit":
                command.add_argument(
                    "--edits-json", type=Path, required=True, action=_Once
                )
            if name == "draft-get":
                command.add_argument("--revision", type=int, action=_Once)
            if name in {"draft-list", "draft-history"}:
                command.add_argument("--limit", type=int, default=20, action=_Once)
            if name == "draft-list":
                command.add_argument("--after-draft-id", action=_Once)
                command.add_argument(
                    "--status",
                    choices=("active", "archived"),
                    default="active",
                    action=_Once,
                )
            if name == "draft-history":
                command.add_argument("--before-revision", type=int, action=_Once)
        if name in {
            "proposal-create",
            "proposal-diff",
            "proposal-check",
            "proposal-platform-check",
            "proposal-test",
        }:
            command.add_argument("--snapshot", required=True, action=_Once)
            if name == "proposal-create":
                command.add_argument(
                    "--source-ref-json", type=Path, required=True, action=_Once
                )
                command.add_argument(
                    "--replacement-file", type=Path, required=True, action=_Once
                )
            else:
                command.add_argument(
                    "--proposal-json", type=Path, required=True, action=_Once
                )
            if name == "proposal-check":
                command.add_argument(
                    "--diagnostics-profile", required=True, action=_Once
                )
            if name == "proposal-platform-check":
                command.add_argument("--operation-id", action=_Once)
                command.add_argument("--bind-draft-id", action=_Once)
                command.add_argument("--revision", type=int, action=_Once)
                command.add_argument("--save-operation-id", action=_Once)
                command.add_argument("--semantic-module", type=Path, action=_Once)
                command.add_argument("--semantic-sha256", action=_Once)
                command.add_argument(
                    "--platform", type=Path, required=True, action=_Once
                )
                command.add_argument("--platform-sha256", required=True, action=_Once)
            if name == "proposal-test":
                command.add_argument("--operation-id", required=True, action=_Once)
                command.add_argument("--test-profile", required=True, action=_Once)
        if name == "snapshot-diff":
            command.add_argument("--before", required=True, action=_Once)
            command.add_argument("--after", required=True, action=_Once)
            command.add_argument("--limit", type=int, default=100, action=_Once)
            command.add_argument("--cursor", action=_Once)
        if name in {"source-list", "source-read", "graph-resolve", "impact"}:
            command.add_argument("--snapshot", action=_Once)
            if name == "source-list":
                command.add_argument("--limit", type=int, action=_Once)
                command.add_argument("--cursor", action=_Once)
                command.add_argument("--query", action=_Once)
                command.add_argument("--kind", choices=("all", "module"), action=_Once)
                command.add_argument("--layer", action=_Once)
            else:
                command.add_argument("--source-ref-json", type=Path, action=_Once)
                command.add_argument("--layer", action=_Once)
                command.add_argument("--path", action=_Once)
                if name == "source-read":
                    output = command.add_mutually_exclusive_group(required=True)
                    output.add_argument("--base64", action="store_true")
                    output.add_argument("--output", type=Path, action=_Once)
                if name == "impact":
                    command.add_argument("--depth", type=int, action=_Once)
    return parser


def _object(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError("Duplicate JSON key")
        result[key] = value
    return result


def _reject_constant(value):
    raise ValueError("Non-finite JSON number")


def _json_file(path):
    with Path(path).open("rb") as source:
        raw = source.read(_MAX_JSON_BYTES + 1)
    if len(raw) > _MAX_JSON_BYTES:
        raise CoreError("INVALID_ARGUMENT", "JSON input exceeds 1 MiB")
    try:
        return json.loads(
            raw.decode("utf-8"),
            object_pairs_hook=_object,
            parse_constant=_reject_constant,
        )
    except (UnicodeError, ValueError, RecursionError) as exc:
        raise CoreError(
            "INVALID_ARGUMENT", "Expected bounded UTF-8 JSON without duplicate keys"
        ) from exc


def _fields(value, expected):
    if not isinstance(value, dict) or set(value) != set(expected):
        raise CoreError(
            "INVALID_ARGUMENT", "JSON fields do not match the command schema"
        )
    return value


def _runtime(args):
    if args.command in _PINNED_SNAPSHOT_COMMANDS:
        pin = args.semantic_module, args.semantic_sha256
        if any(v is not None for v in pin):
            if any(v is None for v in pin):
                raise CoreError("INVALID_ARGUMENT", "Provide both --semantic-module and --semantic-sha256")
            return LocalRuntime(args.registry, snapshot_core=pin)
    return LocalRuntime(args.registry)


def _snapshot_ref(value):
    return SnapshotRef(**_fields(value, ("project_id", "snapshot_id", "manifest_hash")))


def _expected_head(path):
    value = _json_file(path)
    # A raw ProjectHead or the exact successful project-head command envelope.
    if isinstance(value, dict) and set(value) == {"result", "request_id"}:
        value = value["result"]
    value = dict(
        _fields(value, ("project_id", "revision", "snapshot", "source_revision"))
    )
    if value["snapshot"] is not None:
        value["snapshot"] = _snapshot_ref(value["snapshot"])
    return ProjectHead(**value)


def _graph_factory():
    try:
        from rentgen_graph.snapshot_adapter import RentgenGraphReaderFactory
    except ImportError as exc:
        raise CoreError(
            "GRAPH_ADAPTER_UNAVAILABLE", "Install the supported rentgen_graph package"
        ) from exc
    return RentgenGraphReaderFactory()


class _InstalledBuilder:
    """Lazy only to allow committed receipt replay without the former scanner."""

    def __init__(self, scanner):
        self.scanner = scanner

    def build(self, captured, *, output_path, work_dir):
        if self.scanner is None:
            raise CoreError(
                "GRAPH_ADAPTER_UNAVAILABLE",
                "Capture requires an explicit --scanner executable",
            )
        try:
            from rentgen_graph.snapshot_adapter import RentgenCapturedGoBuilder
        except ImportError as exc:
            raise CoreError(
                "GRAPH_ADAPTER_UNAVAILABLE",
                "Install the supported rentgen_graph package",
            ) from exc
        return RentgenCapturedGoBuilder(self.scanner).build(
            captured, output_path=output_path, work_dir=work_dir
        )


def _capture(args, runtime, ctx):
    replay = args.operation_id is not None
    if replay != (args.expected_head_json is not None):
        raise CoreError(
            "INVALID_ARGUMENT",
            "Replay requires both --operation-id and the original --expected-head-json",
        )
    if replay:
        operation_id = validate_operation_id(args.operation_id)
        head = _expected_head(args.expected_head_json)
    else:
        if runtime.graph_builder is None and args.scanner is None:
            raise CoreError(
                "GRAPH_ADAPTER_UNAVAILABLE",
                "Initial capture requires an explicit --scanner executable",
            )
        operation_id = str(uuid4())
        with ctx.state.transaction(ctx.principal) as tx:
            head = tx.get_project_head()
    if head.project_id != ctx.project_id:
        raise CoreError("HEAD_CONFLICT", "Expected head belongs to another project")
    _emit(
        {"recovery": {"operation_id": operation_id, "expected_head": head}},
        stream=sys.stderr,
    )
    scanner_sha256 = getattr(args, "scanner_sha256", None)
    pin = getattr(args, "semantic_module", None), getattr(args, "semantic_sha256", None)
    if pin == (None, None):
        pin = None
    elif sys.platform != "linux" or None in pin:
        raise CoreError("INVALID_ARGUMENT", "Capture checkpoints require Linux and both semantic module options")
    if sys.platform == "linux":
        from ._linux_capture import LinuxCaptureBackend

        if runtime.graph_builder is not None and (
            args.scanner is not None or scanner_sha256 is not None or pin is not None
        ):
            raise CoreError(
                "INVALID_ARGUMENT", "Choose runtime or command-line scanner configuration"
            )
        builder = runtime.graph_builder or LinuxCaptureBackend(args.scanner, scanner_sha256, checkpoint_core=pin)
    else:
        if scanner_sha256 is not None:
            raise CoreError("INVALID_ARGUMENT", "Scanner SHA-256 configuration requires Linux")
        builder = runtime.graph_builder or _InstalledBuilder(args.scanner)
    return capture_and_publish(
        ctx, expected_head=head, builder=builder, operation_id=operation_id
    )


@dataclass(frozen=True, repr=False)
class _PlainSourceOutput:
    runtime: LocalRuntime
    principal: Principal
    project_id: str
    matches_selection: Callable[[], bool] | None = None
    file: tuple[Path, bytes] | None = None

    def authorize(self):
        if self.matches_selection is None:
            # Request validation or initial selection failed before a snapshot was bound.
            self.runtime.state_context(self.principal, self.project_id, permissions={"project:read"})
            return
        try:
            if self.matches_selection():
                return
        except CoreError as exc:
            if exc.code not in {"PROJECT_NOT_FOUND", "PROJECT_STATE_MISMATCH", "SNAPSHOT_NOT_FOUND",
                                "SNAPSHOT_CORRUPT", "SNAPSHOT_SCHEMA_MISMATCH"}:
                raise
        raise CoreError("SOURCE_REF_MISMATCH", "Snapshot binding changed")


def _write_source_file(path, raw):
    # Exclusive creation never overwrites an existing file, including a symlink.
    with path.open("xb") as output:
        output.write(raw)


def _snapshot_command(args, runtime, principal, *, scope=None):
    plain = None
    if (args.command in {"source-list", "source-read"} and sys.platform == "linux"
            and runtime.snapshot_core is None):
        plain = _PlainSourceOutput(runtime, principal, args.project)
        if scope is not None:
            scope.plain_source = plain
    ref, snapshot_id = None, args.snapshot
    if args.command == "source-list":
        from .source_catalog import source_query

        filters = source_query(
            query=args.query or "", kind=args.kind or "all", layer=args.layer
        )
    if args.command != "source-list":
        if args.source_ref_json is not None:
            if args.layer is not None or args.path is not None:
                raise CoreError(
                    "INVALID_ARGUMENT", "Choose a SourceRef or a layer/path pair"
                )
            value = dict(
                _fields(
                    _json_file(args.source_ref_json),
                    ("snapshot", "layer_id", "relative_path", "raw_sha256"),
                )
            )
            value["snapshot"] = _snapshot_ref(value["snapshot"])
            ref = SourceRef(**value)
            if ref.snapshot.project_id != args.project or (
                snapshot_id is not None and snapshot_id != ref.snapshot.snapshot_id
            ):
                raise CoreError(
                    "SOURCE_REF_MISMATCH",
                    "SourceRef does not match the selected project/snapshot",
                )
            snapshot_id = ref.snapshot.snapshot_id
        elif args.layer is None or args.path is None:
            raise CoreError(
                "INVALID_ARGUMENT",
                "Provide --source-ref-json or both --layer and --path",
            )
    runtime = replace(
        runtime, graph_reader_factory=runtime.graph_reader_factory or _graph_factory()
    )
    if args.command in {"graph-resolve", "impact"}:
        ctx = runtime.resolve(principal, args.project, snapshot_id)
        require_snapshot(ctx)
        if ref is None:
            ref = ctx.sources.resolve(args.layer, args.path)
        if args.command == "graph-resolve":
            return ctx.graph.resolve_module(ref)
        return ctx.graph.impact(ref, depth=1 if args.depth is None else args.depth)
    if args.command == "source-list":
        query = {"page": dict(limit=100 if args.limit is None else args.limit, cursor=args.cursor, **filters)}
    else:
        query = dict(ref=ref, layer=args.layer, path=args.path)
    if plain is not None:
        def on_selected(matches_selection):
            nonlocal plain
            plain = replace(plain, matches_selection=matches_selection)
            if scope is not None:
                scope.plain_source = plain

        query["on_selected"] = on_selected
    answer = runtime._source_request(principal, args.project, snapshot_id, **query)
    if plain is not None and plain.matches_selection is None:
        raise CoreError("SOURCE_REF_MISMATCH", "Missing snapshot binding")
    if args.command == "source-list":
        return answer
    ref, raw = answer
    result = {"ref": ref, "raw_sha256": ref.raw_sha256, "size_bytes": len(raw)}
    if args.base64:
        return {
            **result,
            "encoding": "base64",
            "data": base64.b64encode(raw).decode("ascii"),
        }
    if plain is not None and scope is not None:
        # Serialize the receipt before either CLI output can disclose data.
        scope.plain_source = replace(plain, file=(args.output, raw))
    else:
        if plain is not None:
            plain.authorize()
        _write_source_file(args.output, raw)
    return {**result, "output": str(args.output.absolute())}


@dataclass
class _ProposalScope:
    context: object = None
    permissions: frozenset = frozenset({"project:read", "source:edit"})
    diff_runtime: object = None
    diff_principal: object = None
    diff_project_id: str | None = None
    request_id: str | None = None
    plain_source: _PlainSourceOutput | None = None


@dataclass(frozen=True)
class _BatchCommandResult:
    wire: bytes
    context: object


@dataclass(frozen=True)
class _ProposalCommandResult:
    value: object
    context: object
    permissions: frozenset = frozenset({"project:read", "source:edit"})
    output_limit: int = 2 * 1024**2


@dataclass(frozen=True)
class _DiffCommandResult:
    operation: object
    runtime: object
    principal: object


def _proposal_permissions(ctx, permissions=frozenset({"project:read", "source:edit"})):
    with ctx.state.transaction(ctx.principal) as tx:
        tx.require_all(permissions)


def _installed_diagnostic_provider():
    try:
        from rentgen_diagnostics.installed import InstalledDiagnostics
    except ImportError as exc:
        raise CoreError(
            "DIAGNOSTIC_RUNTIME_UNAVAILABLE",
            "Install the supported diagnostics adapter",
        ) from exc
    return InstalledDiagnostics()


def _proposal_input(
    ctx, path, limit, *, permissions=frozenset({"project:read", "source:edit"})
):
    _proposal_permissions(ctx, permissions)
    with Path(path).open("rb") as source:
        raw = source.read(limit + 1)
    if len(raw) > limit:
        raise CoreError("INVALID_ARGUMENT", "Proposal input exceeds its byte limit")
    return raw


def _metadata_tree(raw, limits):
    """Decode only bounded canonical base64 bytes; paths are logical locators."""
    from .source_paths import validate_file_paths

    try:
        value = _fields(
            json.loads(
                raw.decode("utf-8"),
                object_pairs_hook=_object,
                parse_constant=_reject_constant,
            ),
            ("schema", "encoding", "files"),
        )
        if (
            type(value["schema"]) is not int
            or value["schema"] != 1
            or value["encoding"] != "base64"
            or not isinstance(value["files"], dict)
        ):
            raise ValueError
        files = value["files"]
        if len(files) > limits["max_files"]:
            raise CoreError("THREE_WAY_LIMIT", "Metadata tree file limit exceeded")
        validate_file_paths(files)
        encoded_limit = 4 * ((limits["max_file_bytes"] + 2) // 3)
        tree, total = {}, 0
        for path, encoded in files.items():
            if not isinstance(encoded, str):
                raise ValueError
            if len(encoded) > encoded_limit:
                raise CoreError("THREE_WAY_LIMIT", "Metadata tree byte limit exceeded")
            content = base64.b64decode(encoded, validate=True)
            if base64.b64encode(content).decode("ascii") != encoded:
                raise ValueError
            total += len(content)
            if (
                len(content) > limits["max_file_bytes"]
                or total > limits["max_total_bytes"]
            ):
                raise CoreError("THREE_WAY_LIMIT", "Metadata tree byte limit exceeded")
            tree[path] = content
        return tree
    except CoreError as exc:
        if exc.code == "THREE_WAY_LIMIT":
            raise
        raise CoreError("INVALID_ARGUMENT", "Metadata tree JSON is invalid") from exc
    except (UnicodeError, ValueError, RecursionError) as exc:
        raise CoreError("INVALID_ARGUMENT", "Metadata tree JSON is invalid") from exc


def _metadata_materialize_command(args, ctx, permissions):
    from . import materialize_metadata_three_way

    limits = {name: getattr(args, name) for name in _METADATA_TREE_LIMITS}
    if any(
        type(limits[name]) is not int or not 1 <= limits[name] <= ceiling
        for name, ceiling in _METADATA_TREE_LIMITS.items()
    ):
        raise CoreError("THREE_WAY_LIMIT", "Metadata CLI limits are out of bounds")
    trees = [
        _metadata_tree(
            _proposal_input(ctx, path, _MAX_JSON_BYTES, permissions=permissions), limits
        )
        for path in (args.base_json, args.current_json, args.upstream_json)
    ]
    try:
        value = materialize_metadata_three_way(*trees, **limits)
    except CoreError as exc:
        # Engine diagnostics are deliberately not a payload-bearing CLI surface.
        raise CoreError(
            exc.code, "Metadata materialization could not be completed"
        ) from exc
    summary = {
        key: value[key]
        for key in (
            "schema",
            "scope",
            "status",
            "base_digest",
            "current_digest",
            "upstream_digest",
            "candidate_digest",
            "counts",
            "merged_objects",
            "merged_objects_truncated",
        )
    }
    for key in ("merged_bsl_scopes", "merged_bsl_scopes_truncated"):
        if key in value:
            summary[key] = value[key]
    return _ProposalCommandResult(summary, ctx, frozenset(permissions))


def _edt_attribute_plan_command(args, ctx, permissions):
    from . import plan_edt_attribute_three_way

    limits = {name: getattr(args, name) for name in _EDT_ATTRIBUTE_LIMITS}
    if any(
        type(limits[name]) is not int or not 1 <= limits[name] <= ceiling
        for name, ceiling in _EDT_ATTRIBUTE_LIMITS.items()
    ):
        raise CoreError("THREE_WAY_LIMIT", "EDT attribute CLI limits are out of bounds")
    trees = [
        _metadata_tree(
            _proposal_input(ctx, path, _MAX_JSON_BYTES, permissions=permissions), limits
        )
        for path in (args.base_json, args.current_json, args.upstream_json)
    ]
    try:
        value = plan_edt_attribute_three_way(*trees, **limits)
    except CoreError as exc:
        # Preserve the engine code without exposing arbitrary source diagnostics.
        raise CoreError(exc.code, "EDT attribute plan could not be completed") from exc
    _proposal_permissions(ctx, permissions)
    return _ProposalCommandResult(value, ctx, frozenset(permissions))


def _edt_identity_inventory_json(raw):
    """Decode one producer inventory object; never unwrap or interpret source trees."""
    try:
        value = json.loads(
            raw.decode("utf-8"),
            object_pairs_hook=_object,
            parse_constant=_reject_constant,
        )
        if type(value) is not dict:
            raise ValueError
        return value
    except (CoreError, UnicodeError, ValueError, RecursionError) as exc:
        raise CoreError("INVALID_ARGUMENT", "EDT inventory JSON is invalid") from exc


def _snapshot_git_base(runtime, ctx, *, draft_commit=None, draft_id=None, revision=None, **binding):
    """The CLI owns draft access. The shared read-only runtime never imports it."""
    if draft_commit is not None or draft_id is not None or revision is not None:
        from functools import partial
        from .draft_editing import _stored

        binding["_saved_side"] = (partial(_stored, ctx), draft_commit, draft_id, revision)
    return runtime.snapshot_git_base(ctx, **binding)


def _edt_identity_three_way_command(args, ctx, permissions):
    from .edt_identity_three_way import (
        EDTIdentityThreeWayLimits,
        plan_edt_identity_three_way,
    )

    limits = EDTIdentityThreeWayLimits(
        **{name: getattr(args, name) for name in _EDT_IDENTITY_THREE_WAY_LIMITS}
    )
    values = []
    for path in (args.base_json, args.current_json, args.upstream_json):
        raw = _proposal_input(
            ctx, path, limits.max_input_bytes, permissions=permissions
        )
        _proposal_permissions(ctx, permissions)
        value = _edt_identity_inventory_json(raw)
        _proposal_permissions(ctx, permissions)
        snapshot = value.get("snapshot")
        if (
            type(snapshot) is not dict
            or type(snapshot.get("project_id")) is not str
            or snapshot["project_id"].lower() != ctx.project_id
        ):
            raise CoreError(
                "EDT_IDENTITY_PLAN_INVALID", "EDT inventory project is invalid"
            )
        values.append(value)
    try:
        value = plan_edt_identity_three_way(*values, limits=limits)
    except CoreError as exc:
        raise CoreError(exc.code, "EDT identity plan could not be completed") from exc
    _proposal_permissions(ctx, permissions)
    return _ProposalCommandResult(
        value, ctx, frozenset(permissions), output_limit=8 * 1024**2
    )


def _edt_inventory_command(
    args, runtime, principal, ctx, permissions, *, proposal_scope=None
):
    from .edt_inventory import EDTInventoryLimits, edt_metadata_inventory

    limits = EDTInventoryLimits(
        **{name: getattr(args, name) for name in _EDT_INVENTORY_LIMITS}
    )
    _proposal_permissions(ctx, permissions)
    try:
        runtime = replace(
            runtime,
            graph_reader_factory=runtime.graph_reader_factory or _graph_factory(),
        )
        selected = runtime.resolve(
            principal,
            args.project,
            args.snapshot,
            authorize_read=lambda: _proposal_permissions(ctx, permissions),
        )
        if proposal_scope is not None:
            proposal_scope.context = selected
        if selected.sources is None:
            raise CoreError(
                "SNAPSHOT_REQUIRED", "A published project snapshot is required"
            )
        value = edt_metadata_inventory(selected, layer_id=args.layer_id, limits=limits)
    except CoreError as exc:
        raise CoreError(exc.code, "EDT inventory could not be completed") from exc
    return _ProposalCommandResult(
        value, selected, frozenset(permissions), output_limit=8 * 1024**2
    )


def _owner_report_store(ctx, path):
    """Resolve an owner-report store below the authenticated project state."""
    from .owner_report_store import OwnerReportStore

    candidate = Path(path).absolute()
    state_root = Path(ctx.state.path).parent.absolute()
    expected = state_root / "owner-reports"
    if candidate != expected:
        raise CoreError(
            "OWNER_REPORT_STORE_INVALID",
            "Owner-report store must be the project's owner-reports directory",
        )
    return OwnerReportStore(candidate)


def _require_owner_report_snapshot(ctx, snapshot_id, permissions):
    SnapshotRef(ctx.project_id, snapshot_id, snapshot_id)
    _proposal_permissions(ctx, permissions)
    with ctx.state.transaction(ctx.principal) as tx:
        tx.get_snapshot(snapshot_id)


def _owner_report_profile(path):
    try:
        path = path if isinstance(path, Path) else Path(path)
        if (
            not path.is_absolute()
            or ".." in path.parts
            or path.drive.startswith("\\\\")
            or any(ord(char) < 32 for char in str(path))
        ):
            raise ValueError
    except (OSError, TypeError, ValueError):
        raise CoreError(
            "OBSERVER_PROFILE_INVALID", "Absolute local observer profile is required"
        ) from None
    if not path.is_dir() or path.is_symlink():
        raise CoreError(
            "OBSERVER_PROFILE_NOT_FOUND", "Observer profile directory is unavailable"
        )
    return path


def _owner_report_command(args, ctx, permissions, *, runtime=None):
    from .edt_profiles import parse_json

    _require_owner_report_snapshot(ctx, args.snapshot, permissions)
    store = _owner_report_store(ctx, args.store)
    read_policy = {}
    if args.command in {"owner-report-get", "owner-report-list"} and args.max_age_seconds is not None:
        read_policy["max_age_seconds"] = args.max_age_seconds

    def authorize():
        _proposal_permissions(ctx, permissions)

    if args.command == "owner-report-build":
        if runtime is None:
            raise CoreError("OBSERVER_PROFILE_INVALID", "Observer runtime is required")
        from .observer import Observer

        observer = Observer(
            runtime,
            ctx.principal,
            ctx.project_id,
            _owner_report_profile(args.profile),
        )
        report = observer.owner_report(args.snapshot)
        store.initialize()
        value = store.save(report, report_id=args.report_id, authorize=authorize)
    elif args.command == "owner-report-save":
        raw = _proposal_input(
            ctx, args.report_json, 2 * 1024**2, permissions=permissions
        )
        report = parse_json(raw)
        if (
            not isinstance(report, dict)
            or report.get("project_id") != ctx.project_id
            or report.get("snapshot_id") != args.snapshot
        ):
            raise CoreError(
                "OWNER_REPORT_STORE_CONTEXT",
                "Owner report does not match selected project and snapshot",
            )
        store.initialize()
        value = store.save(report, report_id=args.report_id, authorize=authorize)
    elif args.command == "owner-report-get":
        value = store.get(
            args.report_id,
            expected_project_id=ctx.project_id,
            expected_snapshot_id=args.snapshot,
            authorize=authorize,
            **read_policy,
        )
    else:
        receipts = store.list(
            expected_project_id=ctx.project_id,
            expected_snapshot_id=args.snapshot,
            authorize=authorize,
            limit=args.limit,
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
    output_limit = (
        _OWNER_REPORT_OUTPUT_LIMIT
        if args.command
        in {"owner-report-build", "owner-report-save", "owner-report-get"}
        else 2 * 1024**2
    )
    return _ProposalCommandResult(value, ctx, frozenset(permissions), output_limit)


def _proposal_command(args, runtime, state_ctx):
    # CLI paths are explicit local inputs, never accepted by an MCP tool. No
    # payload, generation or adapter is opened before current editing rights.
    permissions = frozenset({"project:read", "source:edit"})
    if args.command in {"proposal-check", "proposal-platform-check", "proposal-test"}:
        permissions = permissions | {"analysis:run"}
    try:
        _proposal_permissions(state_ctx, permissions)
        selected = SnapshotRef(args.project, args.snapshot, args.snapshot)
        ref = None
        if args.command == "proposal-create":
            _proposal_permissions(state_ctx, permissions)
            value = dict(
                _fields(
                    _json_file(args.source_ref_json),
                    ("snapshot", "layer_id", "relative_path", "raw_sha256"),
                )
            )
            value["snapshot"] = _snapshot_ref(value["snapshot"])
            ref = SourceRef(**value)
            if ref.snapshot != selected:
                raise CoreError(
                    "SOURCE_REF_MISMATCH",
                    "SourceRef does not match selected project/snapshot",
                )
        _proposal_permissions(state_ctx, permissions)
        runtime = replace(
            runtime,
            graph_reader_factory=runtime.graph_reader_factory or _graph_factory(),
        )
        ctx = runtime.resolve(state_ctx.principal, args.project, args.snapshot)
        from .proposals import (
            ProposalLimits,
            create_proposal_presentation,
            parse_proposal_presentation,
        )

        limits = ProposalLimits(1048576, 1048576, 1572864, 262144)
        if args.command == "proposal-test":
            from .test_execution import check_proposal_tests

            raw = _proposal_input(
                state_ctx,
                args.proposal_json,
                limits.max_canonical_bytes,
                permissions=permissions,
            )
            result = check_proposal_tests(
                ctx, raw, args.test_profile, args.operation_id, limits=limits
            )
            return _ProposalCommandResult(result, state_ctx, permissions)
        if args.command == "proposal-platform-check":
            from .native_platform import NativePlatform
            from .platform_check import check_proposal_platform_json

            operation_id = (
                validate_operation_id(args.operation_id)
                if args.operation_id is not None
                else str(uuid4())
            )
            platform = NativePlatform(args.platform, args.platform_sha256)
            binding = (args.bind_draft_id, args.revision, args.save_operation_id,
                       args.semantic_module, args.semantic_sha256)
            if any(item is not None for item in binding) and None in binding:
                raise CoreError("INVALID_ARGUMENT", "Expected the full draft, save and Rust module selection")
            raw = _proposal_input(
                state_ctx,
                args.proposal_json,
                limits.max_canonical_bytes,
                permissions=permissions,
            )
            _proposal_permissions(state_ctx, permissions)
            # Publish reconciliation identity before the executor can create a
            # journal or start work. This is an identity, not an admission receipt.
            _emit(
                {"recovery": {"operation_id": operation_id,
                              "project_id": state_ctx.project_id}},
                stream=sys.stderr,
            )
            result = check_proposal_platform_json(
                ctx,
                raw,
                platform,
                limits=limits,
                operation_id=operation_id,
                **({"saved_selection": binding} if args.bind_draft_id is not None else {}),
            )
            return _ProposalCommandResult(result, state_ctx, permissions)
        if args.command == "proposal-check":
            from .diagnostics import diagnose_proposal_json

            raw = _proposal_input(
                state_ctx,
                args.proposal_json,
                limits.max_canonical_bytes,
                permissions=permissions,
            )
            _proposal_permissions(state_ctx, permissions)
            provider = runtime.diagnostic_provider or _installed_diagnostic_provider()
            adapter = provider.for_profile(args.diagnostics_profile)
            diagnostic = diagnose_proposal_json(ctx, raw, adapter, limits=limits)
            _proposal_permissions(state_ctx, permissions)
            return _ProposalCommandResult(
                {
                    "diagnostic": asdict(diagnostic),
                    "tests": {"status": "not_run"},
                    "apply": {"status": "unavailable"},
                },
                state_ctx,
                permissions,
            )
        if ref is not None:
            raw = _proposal_input(
                state_ctx, args.replacement_file, limits.max_replacement_bytes
            )
            presentation = create_proposal_presentation(ctx, ref, raw, limits=limits)
        else:
            raw = _proposal_input(
                state_ctx, args.proposal_json, limits.max_canonical_bytes
            )
            presentation = parse_proposal_presentation(ctx, raw, limits=limits)
        result = {
            "proposal": json.loads(presentation.canonical_json.decode("utf-8")),
            "diff": asdict(presentation.diff),
            "tests": {"status": "not_run"},
            "apply": {"status": "unavailable"},
        }
        _proposal_permissions(state_ctx, permissions)
        return _ProposalCommandResult(result, state_ctx, permissions)
    except BaseException:
        # A revoked request must not release a stale source-related error/log.
        _proposal_permissions(state_ctx, permissions)
        raise


def _proposal_live_command(args, runtime, state_ctx):
    """Apply or reconcile one direct BSL proposal on the registered source tree."""
    from . import proposal_live_apply

    permissions = frozenset({"project:read", "source:edit", "analysis:run"})
    try:
        _proposal_permissions(state_ctx, permissions)
        if args.command == "proposal-live-apply":
            runtime = replace(
                runtime,
                graph_reader_factory=runtime.graph_reader_factory or _graph_factory(),
            )
            selected = runtime.resolve(state_ctx.principal, args.project, args.snapshot)
            raw = _proposal_input(
                state_ctx,
                args.proposal_json,
                proposal_live_apply.LIMITS.max_canonical_bytes,
                permissions=permissions,
            )
            from .proposals import parse_proposal

            proposal = parse_proposal(selected, raw, limits=proposal_live_apply.LIMITS)
            value = proposal_live_apply.apply_live(
                selected,
                args.operation_id,
                proposal,
                expected_head=_expected_head(args.expected_head_json),
            )
            return _ProposalCommandResult(value, state_ctx, permissions)
        if args.command == "proposal-live-undo":
            value = proposal_live_apply.undo_live(state_ctx, args.operation_id)
        elif args.command == "proposal-live-status":
            value = proposal_live_apply.get_live_status(state_ctx, args.operation_id)
        else:
            value = proposal_live_apply.recover_live(
                state_ctx, args.operation_id, target=args.target
            )
        return _ProposalCommandResult(value, state_ctx, permissions)
    except BaseException:
        _proposal_permissions(state_ctx, permissions)
        raise


def _execute(args, *, proposal_scope=None):
    require_operation(args.command)
    if args.command == "capabilities":
        return capability_report()
    if args.command == "identity-init":
        return initialize_local_identity(args.identity_profile)
    principal = (
        current_local_principal() if args.identity_profile is None
        else current_local_principal(identity_profile=args.identity_profile)
    )
    if args.command == "identity":
        return principal
    if args.command == "registry-init":
        ProjectRegistry.create(args.registry)
        return {"created": True}
    runtime = _runtime(args)
    if args.command == "project-register":
        project = runtime.registry.register(
            principal,
            source_root=args.source_root,
            state_root=args.state_root,
            display_name=args.name,
            source_format=args.source_format,
        )
        return ProjectSummary(project.project_id, project.display_name)
    if args.command == "project-list":
        return runtime.registry.list_for(principal)
    if args.command == "project-head":
        return runtime.head(principal, args.project)
    if args.command == "snapshot-diff" and sys.platform != "win32":
        from .snapshot_diff import compare_retained_pair

        if proposal_scope is not None:
            proposal_scope.diff_runtime = runtime
            proposal_scope.diff_principal = principal
            proposal_scope.diff_project_id = args.project
        # The coordinator creates its budget before state/catalog lookup. Do
        # not perform the ordinary state_context or two eager resolvers here.
        operation = compare_retained_pair(runtime, principal, args.project,
            args.before, args.after, limit=args.limit, cursor=args.cursor)
        return _DiffCommandResult(operation, runtime, principal)
    permissions = (
        {"project:read", "analysis:run"}
        if args.command
        in {"metadata-materialize", "owner-report-build", "owner-report-save", "export-analyze", "snapshot-git-base"}
        else {"project:read"}
        if args.command
        in {
            "owner-report-get",
            "owner-report-list",
            "edt-inventory",
            "edt-inventory-plan",
            "metadata-summary",
            "metadata-search",
            "metadata-object",
            "semantic-query",
            "source-batch",
            "module-source",
        }
        else {"project:admin"}
        if args.command
        in {
            "layers-set",
            "state-migrate",
            "state-upgrade-access",
            "state-upgrade-workflows",
            "membership-list",
            "membership-set",
            "membership-revoke",
            "membership-receipt",
            "test-profile-register",
            "test-profile-disable",
            "edt-profile-register",
            "edt-profile-disable",
            "native-archive",
        }
        else {"project:read", "source:edit", "analysis:run"}
        if args.command
        in {
            "proposal-check",
            "proposal-platform-check",
            "proposal-platform-result",
            "proposal-test",
            "proposal-test-result",
            "test-run-qualify",
            "test-profile-list",
            "edt-profile-list",
            "metadata-plan",
            "edt-attribute-plan",
            "metadata-preview",
            "metadata-result",
            "metadata-evidence",
            "metadata-workspace-create",
            "metadata-workspace-apply",
            "metadata-workspace-undo",
            "metadata-workspace-status",
            "metadata-workspace-recover",
            "metadata-live-apply",
            "metadata-live-undo",
            "metadata-live-status",
            "metadata-live-recover",
            "proposal-live-apply",
            "proposal-live-undo",
            "proposal-live-status",
            "proposal-live-recover",
        }
        else {"project:read", "source:edit"}
        if args.command
        in {
            "proposal-create",
            "proposal-diff",
            "draft-save",
            "draft-start",
            "draft-edit",
            "draft-archive",
            "draft-restore",
        }
        else {"project:read"}
        if args.command.startswith("draft-") or args.command in {"snapshot-diff", "generation-verify"}
        else {"analysis:run"}
        if args.command == "capture"
        else set()
    )
    ctx = runtime.state_context(principal, args.project, permissions=permissions)
    if args.command == "snapshot-git-base":
        if proposal_scope is not None:
            proposal_scope.context = ctx
            proposal_scope.permissions = frozenset(permissions)
        value = _snapshot_git_base(runtime, ctx, base_snapshot=args.base_snapshot, snapshot=args.snapshot,
            base_commit=args.base_commit, tip_commit=args.tip_commit, repository=args.repository,
            draft_commit=args.draft_commit, draft_id=args.draft_id, revision=args.revision,
            current_snapshot=args.current_snapshot, current_commit=args.current_commit, plan_cursor=args.plan_cursor,
            **({"plan_module": args.plan_module, "expect_plan_id": args.expect_plan_id}
               if args.plan_module is not None or args.expect_plan_id is not None else {}),
            **({"follow_plan_module": args.follow_plan_module} if args.follow_plan_module is not None else {}),
            **({"plan_descriptor": args.plan_descriptor} if args.plan_descriptor is not None else {}),
            **({"current_module_layer": args.current_module_layer} if args.current_module_layer is not None else {}),
            **({"upstream_module_layer": args.upstream_module_layer} if args.upstream_module_layer is not None else {}),
            git_executable=args.git_executable, git_sha256=args.git_sha256,
            semantic_module=args.semantic_module, semantic_sha256=args.semantic_sha256)
        return _ProposalCommandResult(value, ctx, frozenset(permissions))
    if args.command in {"semantic-query", "source-batch", "module-source"}:
        if proposal_scope is not None:
            proposal_scope.context = ctx
            proposal_scope.permissions = frozenset(permissions)
        if args.command in {"source-batch", "module-source"}:
            cli_id = proposal_scope.request_id if proposal_scope is not None else None
            if args.command == "module-source":
                value = runtime.module_source(ctx, args.snapshot,
                    (args.semantic_module, args.semantic_sha256, args.semantic_cache), args.path,
                    cli_id=cli_id, verify_inputs=args.verify_inputs)
            else:
                value = runtime.source_batch(ctx, args.snapshot,
                    (args.semantic_module, args.semantic_sha256, None), args.refs, cli_id=cli_id)
            if cli_id is not None:
                return _BatchCommandResult(value, ctx)
            return _ProposalCommandResult(value, ctx, frozenset(permissions))
        if not 0 <= args.offset <= 3_000_000:
            raise CoreError("INVALID_QUERY_OPTIONS", "Invalid semantic offset")
        value = runtime.semantic_query(ctx, args.snapshot,
            (args.semantic_module, args.semantic_sha256, args.semantic_cache), vars(args))
        return _ProposalCommandResult(value, ctx, frozenset(permissions))
    if args.command in {"generation-attribution", "generation-verify"}:
        permissions = frozenset({"project:read"})
        if proposal_scope is not None:
            proposal_scope.context = ctx
            proposal_scope.permissions = permissions
        if args.command == "generation-attribution":
            with ctx.state.transaction(principal) as tx:
                value = asdict(tx.get_generation_attribution(args.generation_relpath))
        else:
            from .generation_verification import verify_catalog_generation

            value = asdict(verify_catalog_generation(ctx, args.generation_relpath,
                graph_reader_factory=None if sys.platform == "win32" else _graph_factory()))
        return _ProposalCommandResult(value, ctx, permissions)
    if args.command == "export-analyze":
        from .submitted_export import analyze_export

        if proposal_scope is not None:
            proposal_scope.context = ctx
            proposal_scope.permissions = frozenset(permissions)
        value = analyze_export(
            ctx, archive=args.archive, archive_sha256=args.archive_sha256,
            input_core=args.input_core, input_core_sha256=args.input_core_sha256,
            query=args.query, limit=args.limit,
        )
        return _ProposalCommandResult(value, ctx, frozenset(permissions))
    if args.command == "edt-inventory-plan":
        if proposal_scope is not None:
            proposal_scope.context = ctx
            proposal_scope.permissions = frozenset(permissions)
        return _edt_identity_three_way_command(args, ctx, permissions)
    if args.command == "edt-inventory":
        if proposal_scope is not None:
            proposal_scope.context = ctx
            proposal_scope.permissions = frozenset(permissions)
        return _edt_inventory_command(
            args, runtime, principal, ctx, permissions, proposal_scope=proposal_scope
        )
    if args.command == "edt-attribute-plan":
        if proposal_scope is not None:
            proposal_scope.context = ctx
            proposal_scope.permissions = frozenset(permissions)
        return _edt_attribute_plan_command(args, ctx, permissions)
    if args.command == "metadata-materialize":
        if proposal_scope is not None:
            proposal_scope.context = ctx
            proposal_scope.permissions = frozenset(permissions)
        return _metadata_materialize_command(args, ctx, permissions)
    if args.command == "native-archive":
        from .native_resources import archive_native_run

        if proposal_scope is not None:
            # Keep the authenticated, snapshot-free context available so an
            # error during snapshot re-resolution is redacted by the final
            # permission check in main._emit_error.
            proposal_scope.context = ctx
            proposal_scope.permissions = frozenset(permissions)
        runtime = replace(
            runtime,
            graph_reader_factory=runtime.graph_reader_factory or _graph_factory(),
        )
        ctx = runtime.resolve(principal, args.project, args.snapshot)
        if proposal_scope is not None:
            proposal_scope.context = ctx
            proposal_scope.permissions = frozenset(permissions)
        value = archive_native_run(
            ctx,
            args.operation_id,
            namespace=args.namespace,
            profile_id=args.profile_id,
        )
        return _ProposalCommandResult(value, ctx, frozenset(permissions))
    if args.command.startswith("owner-report-"):
        if proposal_scope is not None:
            proposal_scope.context = ctx
            proposal_scope.permissions = frozenset(permissions)
        return _owner_report_command(args, ctx, frozenset(permissions), runtime=runtime)
    if args.command.startswith("proposal-live-"):
        if proposal_scope is not None:
            proposal_scope.context = ctx
            proposal_scope.permissions = frozenset(permissions)
        return _proposal_live_command(args, runtime, ctx)
    if args.command in {"metadata-summary", "metadata-search", "metadata-object"}:
        from . import project_navigation

        if proposal_scope is not None:
            proposal_scope.context = ctx
            proposal_scope.permissions = frozenset(permissions)
        # Resolve an exact selected snapshot, never a replacement current head.
        runtime = replace(
            runtime,
            graph_reader_factory=runtime.graph_reader_factory or _graph_factory(),
        )
        selected = runtime.resolve(principal, args.project, args.snapshot)
        if proposal_scope is not None:
            proposal_scope.context = selected
        if args.command == "metadata-summary":
            value = project_navigation.summary(selected, layer_id=args.layer)
        elif args.command == "metadata-search":
            value = project_navigation.search(
                selected, query=args.query, metadata_type=args.metadata_type,
                layer_id=args.layer, limit=args.limit,
            )
        else:
            value = project_navigation.object_details(
                selected, layer_id=args.layer, relative_path=args.path,
            )
        return _ProposalCommandResult(
            value, selected, frozenset(permissions), project_navigation.OUTPUT_LIMIT
        )
    if args.command.startswith("metadata-"):
        import asyncio
        from .edt_profiles import parse_json
        from .metadata_plans import create_plan
        from .metadata_runs import attach_business_evidence, create_preview, get_preview
        from . import metadata_live_apply, metadata_workspace

        if proposal_scope is not None:
            proposal_scope.context = ctx
            proposal_scope.permissions = frozenset(permissions)
        runtime = replace(
            runtime,
            graph_reader_factory=runtime.graph_reader_factory or _graph_factory(),
        )
        selected = runtime.resolve(ctx.principal, ctx.project_id, args.snapshot)
        if args.command == "metadata-plan":
            raw = _proposal_input(ctx, args.request_json, 8192, permissions=permissions)
            value = create_plan(selected, parse_json(raw))
        elif args.command == "metadata-preview":
            raw = _proposal_input(ctx, args.plan_json, 32768, permissions=permissions)
            value = asyncio.run(
                create_preview(
                    selected, parse_json(raw), args.profile_id, args.operation_id
                )
            )
        elif args.command == "metadata-evidence":
            raw = _proposal_input(
                ctx, args.evidence_json, 2 * 1024**2, permissions=permissions
            )
            value = attach_business_evidence(
                selected, args.operation_id, parse_json(raw)
            )
        elif args.command == "metadata-workspace-create":
            value = metadata_workspace.create_workspace(
                selected, args.operation_id, args.workspace
            )
        elif args.command == "metadata-workspace-apply":
            value = metadata_workspace.apply_workspace(
                selected, args.operation_id, args.workspace
            )
        elif args.command == "metadata-workspace-undo":
            value = metadata_workspace.undo_workspace(
                selected, args.operation_id, args.workspace
            )
        elif args.command == "metadata-workspace-status":
            value = metadata_workspace.get_workspace_status(
                selected, args.operation_id, args.workspace
            )
        elif args.command == "metadata-workspace-recover":
            value = metadata_workspace.recover_workspace(
                selected, args.operation_id, args.workspace, target=args.target
            )
        elif args.command == "metadata-live-apply":
            value = metadata_live_apply.apply_live(selected, args.operation_id)
        elif args.command == "metadata-live-undo":
            value = metadata_live_apply.undo_live(selected, args.operation_id)
        elif args.command == "metadata-live-status":
            value = metadata_live_apply.get_live_status(selected, args.operation_id)
        elif args.command == "metadata-live-recover":
            value = metadata_live_apply.recover_live(
                selected, args.operation_id, target=args.target
            )
        else:
            value = get_preview(selected, args.operation_id)
        return _ProposalCommandResult(value, ctx, frozenset(permissions))
    if args.command.startswith("edt-profile-"):
        from . import edt_profiles

        if proposal_scope is not None:
            proposal_scope.context = ctx
            proposal_scope.permissions = frozenset(permissions)
        if args.command == "edt-profile-register":
            from ._windows_source_tree import read_retained

            value = edt_profiles.register_profile(
                ctx,
                edt_profiles.parse_json(
                    read_retained(args.profile_json.absolute(), 131072)
                ),
            )
        elif args.command == "edt-profile-list":
            value = edt_profiles.list_profiles(ctx)
        else:
            value = edt_profiles.disable_profile(ctx, args.profile_id)
        return _ProposalCommandResult(value, ctx, frozenset(permissions))
    if (
        args.command.startswith("test-profile-")
        or args.command in {"proposal-test-result", "test-run-qualify"}
    ):
        from . import test_profiles

        if proposal_scope is not None:
            proposal_scope.context = ctx
            proposal_scope.permissions = frozenset(permissions)
        if args.command == "test-profile-register":
            from ._windows_source_tree import read_retained

            value = test_profiles.register_profile(
                ctx,
                test_profiles._json(
                    read_retained(args.profile_json.absolute(), 131072)
                ),
            )
        elif args.command == "test-profile-list":
            value = test_profiles.list_profiles(ctx)
        elif args.command == "test-profile-disable":
            value = test_profiles.disable_profile(ctx, args.profile_id)
        elif args.command == "test-run-qualify":
            from .test_run_qualification import qualify_test_run

            value = qualify_test_run(ctx, args.operation_id)
        else:
            from .platform_runs import get_platform_run

            value = get_platform_run(ctx, args.operation_id, namespace="test-runs")
        return _ProposalCommandResult(value, ctx, frozenset(permissions))
    if args.command == "proposal-platform-result":
        from .platform_runs import get_platform_run

        if proposal_scope is not None:
            proposal_scope.context = ctx
            proposal_scope.permissions = frozenset(permissions)
        options = (args.verify_draft_id, args.revision, args.platform_sha256,
                   args.semantic_module, args.semantic_sha256)
        if args.save_operation_id is not None or any(item is not None for item in options):
            if None in options:
                raise CoreError("INVALID_ARGUMENT", "Expected a draft revision and both executable and module pins")
            from .metadata_apply_gate import inspect_saved_compile

            value = inspect_saved_compile(
                runtime, ctx, args.operation_id, (args.verify_draft_id, args.revision),
                args.platform_sha256, args.semantic_module, args.semantic_sha256, args.save_operation_id,
            )
        else:
            value = get_platform_run(ctx, args.operation_id)
        return _ProposalCommandResult(value, ctx, frozenset(permissions))
    if args.command.startswith("draft-"):
        if proposal_scope is not None:
            proposal_scope.context = ctx
            proposal_scope.permissions = frozenset(permissions)
        return _ProposalCommandResult(
            _draft_command(args, runtime, ctx), ctx, frozenset(permissions)
        )
    if args.command in {
        "proposal-create",
        "proposal-diff",
        "proposal-check",
        "proposal-platform-check",
        "proposal-test",
    }:
        if proposal_scope is not None:
            proposal_scope.context = ctx
            proposal_scope.permissions = frozenset(permissions)
        return _proposal_command(args, runtime, ctx)
    if args.command.startswith("membership-"):
        return _membership_command(args, ctx)
    if args.command == "state-upgrade-access":
        from .access_migration import upgrade_project_access

        operation_id = validate_operation_id(args.operation_id)
        return upgrade_project_access(
            ctx.state,
            principal,
            backup_directory=args.backup_directory,
            operation_id=operation_id,
        )
    if args.command == "state-upgrade-workflows":
        from .workflow_migration import upgrade_project_workflows

        return upgrade_project_workflows(
            ctx.state,
            principal,
            backup_directory=args.backup_directory,
            operation_id=validate_operation_id(args.operation_id),
        )
    if args.command == "capture":
        return _capture(args, runtime, ctx)
    if args.command == "snapshot-diff":
        from .snapshot_diff import compare_snapshots

        if proposal_scope is not None:
            proposal_scope.context = ctx
            proposal_scope.permissions = frozenset(permissions)
        runtime = replace(
            runtime,
            graph_reader_factory=runtime.graph_reader_factory or _graph_factory(),
        )
        before = runtime.resolve(principal, args.project, args.before)
        after = runtime.resolve(principal, args.project, args.after)
        report = compare_snapshots(before, after, limit=args.limit, cursor=args.cursor)
        document = json.loads(json.dumps(report, default=_default, allow_nan=False))
        return _ProposalCommandResult(
            document,
            ctx,
            frozenset(permissions),
        )
    if args.command in {"source-list", "source-read", "graph-resolve", "impact"}:
        return _snapshot_command(args, runtime, principal, scope=proposal_scope)
    if args.command == "state-migrate":
        from .state_migration import migrate_project_state

        operation_id = (
            validate_operation_id(args.operation_id)
            if args.operation_id is not None
            else str(uuid4())
        )
        _emit(
            {
                "migration_recovery": {
                    "operation_id": operation_id,
                    "project_id": ctx.project_id,
                    "backup_directory": str(args.backup_directory.absolute()),
                }
            },
            stream=sys.stderr,
        )
        return migrate_project_state(
            ctx.state,
            principal,
            backup_directory=args.backup_directory,
            operation_id=operation_id,
        )
    if args.command == "layers-set":
        document = _json_file(args.layers_json)
        if not isinstance(document, list) or not 1 <= len(document) <= 256:
            raise CoreError("INVALID_ARGUMENT", "Expected 1..256 layer specifications")
        fields = ("layer_id", "ordinal", "kind", "root_relative_path", "source_format")
        layers = tuple(SourceLayerSpec(**_fields(item, fields)) for item in document)
        return configure_source_layers(
            ctx, layers, expected_revision=args.expected_revision
        )
    with ctx.state.transaction(principal) as tx:
        if args.command == "layers-get":
            return tx.get_source_configuration()
        return tx.get_publication(args.operation_id)


def _target_principal(path):
    from .access import principal_value

    target = Principal(**_fields(_json_file(path), ("id", "authority")))
    principal_value(target)
    return target


def _draft_command(args, runtime, ctx):
    from . import draft_editing, drafts

    # Reject unsupported schema before reading any caller-selected local file.
    with ctx.state.transaction(ctx.principal) as tx:
        drafts._require(
            tx,
            write=args.command in {
                "draft-save", "draft-start", "draft-edit", "draft-archive", "draft-restore"
            },
        )
    if args.command in {"draft-start", "draft-edit"}:
        drafts._uuid(args.draft_id)
        drafts._uuid(args.operation_id)
        selected = SnapshotRef(args.project, args.snapshot, args.snapshot)
        if args.command == "draft-start":
            drafts._title(args.title)
            value = dict(
                _fields(
                    _json_file(args.source_ref_json),
                    ("snapshot", "layer_id", "relative_path", "raw_sha256"),
                )
            )
            value["snapshot"] = _snapshot_ref(value["snapshot"])
            ref = SourceRef(**value)
        else:
            drafts._revision(args.expected_revision, minimum=1)
            edits = _json_file(args.edits_json)
            draft_editing.validate_edits(edits)
            _, saved = draft_editing._stored(ctx, args.draft_id, args.expected_revision)
            ref = saved.source_ref
        if ref.snapshot != selected:
            raise CoreError(
                "SOURCE_REF_MISMATCH",
                "SourceRef does not match selected project/snapshot",
            )
        runtime = replace(
            runtime,
            graph_reader_factory=runtime.graph_reader_factory or _graph_factory(),
        )
        pinned = runtime.resolve(ctx.principal, args.project, args.snapshot)
        if args.command == "draft-start":
            return draft_editing.start_draft(
                pinned, ref, draft_id=args.draft_id, title=args.title,
                operation_id=args.operation_id,
            )
        return draft_editing.edit_draft(
            pinned, args.draft_id, expected_revision=args.expected_revision,
            operation_id=args.operation_id, edits=edits,
        )
    if args.command == "draft-save":
        raw = _proposal_input(ctx, args.proposal_json, 1536 * 1024)
        runtime = replace(
            runtime,
            graph_reader_factory=runtime.graph_reader_factory or _graph_factory(),
        )
        pinned = runtime.resolve(ctx.principal, args.project, args.snapshot)
        return drafts.save_draft(
            pinned,
            raw,
            draft_id=args.draft_id,
            title=args.title,
            expected_revision=args.expected_revision,
            operation_id=args.operation_id,
        )
    if args.command == "draft-get":
        result = drafts.get_draft(ctx, args.draft_id, revision=args.revision)
        return {
            "receipt": result["receipt"],
            "proposal": json.loads(result["canonical_json"]),
        }
    if args.command == "draft-list":
        return drafts.list_drafts(
            ctx,
            limit=args.limit,
            after_draft_id=args.after_draft_id,
            status=args.status,
        )
    if args.command == "draft-history":
        return drafts.draft_history(
            ctx, args.draft_id, limit=args.limit, before_revision=args.before_revision
        )
    if args.command == "draft-receipt":
        return drafts.get_draft_receipt(ctx, args.operation_id)
    action = (
        drafts.archive_draft
        if args.command == "draft-archive"
        else drafts.restore_draft
    )
    return action(
        ctx,
        args.draft_id,
        expected_revision=args.expected_revision,
        operation_id=args.operation_id,
    )


def _membership_command(args, ctx):
    from .access import change_membership

    if args.command == "membership-list":
        after = (
            None
            if args.after_principal_json is None
            else _target_principal(args.after_principal_json)
        )
        with ctx.state.transaction(ctx.principal) as tx:
            return tx.list_memberships(
                limit=100 if args.limit is None else args.limit, after=after
            )
    if args.command == "membership-receipt":
        with ctx.state.transaction(ctx.principal) as tx:
            return tx.get_membership_receipt(args.operation_id)
    target = _target_principal(args.principal_json)
    permissions = (
        _json_file(args.permissions_json) if args.command == "membership-set" else None
    )
    return change_membership(
        ctx.state,
        ctx.principal,
        target=target,
        permissions=permissions,
        action="membership.set"
        if args.command == "membership-set"
        else "membership.revoke",
        operation_id=args.operation_id,
        expected_revision=args.expected_revision,
    )


def _default(value):
    if is_dataclass(value):
        return asdict(value)
    raise TypeError("Unsupported command result")


def _emit(value, *, stream=None, plain_source=None):
    encoded = json.dumps(value, default=_default, ensure_ascii=True, allow_nan=False)
    if plain_source is not None:
        if plain_source.file is not None:
            plain_source.authorize()
            _write_source_file(*plain_source.file)
        plain_source.authorize()
    print(encoded, file=stream or sys.stdout, flush=True)


def _write_diff_output(encoded):
    if hasattr(sys.stdout, "buffer"):
        stream, remaining = sys.stdout.buffer, memoryview(encoded)
    else:
        stream, remaining = sys.stdout, encoded.decode("utf-8")
    while remaining:
        written = stream.write(remaining)
        if type(written) is not int or written <= 0 or written > len(remaining):
            raise OSError("Local CLI output write failed")
        remaining = remaining[written:]
    stream.flush()


def _emit_error(payload, scope, request_id):
    if scope.diff_runtime is not None:
        encoded = json.dumps(payload, ensure_ascii=True, allow_nan=False)
        try:
            scope.diff_runtime.state_context(scope.diff_principal, scope.diff_project_id,
                                            permissions={"project:read"})
        except CoreError as exc:
            encoded = json.dumps(exc.to_dict(request_id), ensure_ascii=True, allow_nan=False)
        except (OSError, sqlite3.Error):
            encoded = json.dumps(CoreError("PROJECT_ACCESS_UNAVAILABLE",
                "Current project permissions could not be verified").to_dict(request_id),
                ensure_ascii=True, allow_nan=False)
        print(encoded, flush=True)
        return
    if scope.context is None and scope.plain_source is None:
        _emit(payload)
        return
    encoded = json.dumps(payload, ensure_ascii=True, allow_nan=False)
    try:
        if scope.plain_source is not None:
            scope.plain_source.authorize()
        else:
            _proposal_permissions(scope.context, scope.permissions)
    except CoreError as exc:
        encoded = json.dumps(
            exc.to_dict(request_id), ensure_ascii=True, allow_nan=False
        )
    except (OSError, sqlite3.Error):
        encoded = json.dumps(
            CoreError(
                "PROJECT_ACCESS_UNAVAILABLE",
                "Current project permissions could not be verified",
            ).to_dict(request_id),
            ensure_ascii=True,
            allow_nan=False,
        )
    # A replacement authorization error contains no candidate/report details.
    # No original error survives this last check after serialization.
    print(encoded, flush=True)


def main(argv=None) -> int:
    """Run a trusted local command; return zero on success, two on failure."""
    request_id = str(uuid4())
    scope = _ProposalScope(request_id=request_id)
    try:
        args = _parser().parse_args(argv)
        result = _execute(args, proposal_scope=scope)
        if isinstance(result, _DiffCommandResult):
            from .snapshot_diff import MAX_DIFF_OUTPUT_BYTES, authorize_diff_output

            operation = result.operation
            try:
                envelope = {"result": operation.value, "request_id": request_id}
                encoded = json.dumps(envelope, default=_default, ensure_ascii=False,
                    allow_nan=False, separators=(",", ":")).encode("utf-8") + b"\n"
                if len(encoded) > MAX_DIFF_OUTPUT_BYTES:
                    raise CoreError("OUTPUT_LIMIT_EXCEEDED", "Command result exceeds its byte limit")
            except BaseException:
                authorize_diff_output(result.runtime, result.principal, operation.output_scope)
                raise
            authorize_diff_output(result.runtime, result.principal, operation.output_scope)
            _write_diff_output(encoded)
        elif isinstance(result, _BatchCommandResult):
            # Only the pinned Rust producer can construct this frame. Keep
            # the last access check and the same output bound as other reads.
            wire = result.wire
            prefix = (b'{"result":{"module_source":{' if args.command == "module-source"
                      else b'{"result":{"source_batch":{')
            if (type(wire) is not bytes or len(wire) > 2 * 1024**2
                    or not wire.startswith(prefix)
                    or not wire.endswith(b'},"request_id":"' + request_id.encode("ascii") + b'"}\n')
                    or wire.count(b"\n") != 1 or b"\r" in wire):
                raise CoreError("INVALID_SOURCE_BATCH", "Invalid source batch response")
            _proposal_permissions(result.context, frozenset({"project:read"}))
            _write_diff_output(wire)
        elif isinstance(result, _ProposalCommandResult):
            try:
                envelope = {"result": result.value, "request_id": request_id}
                encoded = json.dumps(
                    envelope, ensure_ascii=False, allow_nan=False, separators=(",", ":")
                ).encode("utf-8")
                if len(encoded) > result.output_limit:
                    raise CoreError(
                        "OUTPUT_LIMIT_EXCEEDED", "Command result exceeds its byte limit"
                    )
            except BaseException:
                _proposal_permissions(result.context, result.permissions)
                raise
            _proposal_permissions(result.context, result.permissions)
            # stdout is part of the supported UTF-8 local CLI contract.
            if hasattr(sys.stdout, "buffer"):
                sys.stdout.buffer.write(encoded + b"\n")
                sys.stdout.buffer.flush()
            else:
                print(encoded.decode("utf-8"), flush=True)
        else:
            _emit({"result": result, "request_id": request_id}, plain_source=scope.plain_source)
        return 0
    except CoreError as exc:
        _emit_error(exc.to_dict(request_id), scope, request_id)
    except KeyboardInterrupt:
        _emit_error(
            CoreError(
                "OPERATION_INTERRUPTED",
                "Command interrupted; publication may have committed. Reconcile using the emitted recovery identity",
            ).to_dict(request_id),
            scope,
            request_id,
        )
    except (OSError, sqlite3.Error) as exc:
        code = (
            "STATE_DATABASE_ERROR"
            if isinstance(exc, sqlite3.Error)
            else "LOCAL_IO_ERROR"
        )
        _emit_error(
            CoreError(
                code, "Local operation failed; no success receipt is asserted"
            ).to_dict(request_id),
            scope,
            request_id,
        )
    except Exception:
        _emit_error(
            CoreError(
                "LOCAL_OPERATION_FAILED",
                "Local operation failed; no success receipt is asserted",
            ).to_dict(request_id),
            scope,
            request_id,
        )
    return 2
