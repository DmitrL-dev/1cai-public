"""OS support is distinct from project authority and installed tool availability.

The adapter allowlists deliberately fail closed: a new command is not portable
until it has an explicit contract here. This module never reads project files.
"""
import sys

from .errors import CoreError

_platform = sys.platform
CONTRACT_VERSION = 1
_MEMBERSHIP_WRITES = ("membership-set", "membership-revoke")

_GROUPS = {
    "runtime.inspect": ("capabilities",),
    "identity.local": ("identity",),
    "identity.bootstrap": ("identity-init",),
    "registry.bootstrap": ("registry-init", "project-register"),
    "project.state.read": (
        "project-list", "project-head", "layers-get", "publication-receipt", "generation-attribution",
        "membership-list", "membership-receipt",
    ),
    "draft.history.read": (
        "draft-get", "draft-list", "draft-history", "draft-receipt", "draft-read",
    ),
    "analysis.submitted.zip": ("export-analyze",),
    "analysis.bytes.plan": (
        "metadata-materialize", "edt-attribute-plan", "edt-inventory-plan",
    ),
    "state.administration.write": (
        "layers-set", "state-migrate", "state-upgrade-access",
        "state-upgrade-workflows", *_MEMBERSHIP_WRITES,
        "draft-archive", "draft-restore",
    ),
    "project.membership.write": _MEMBERSHIP_WRITES,
    "snapshot.retained.read": (
        "source-list", "snapshot-diff", "source-read", "graph-resolve", "impact",
        "proposal-create", "proposal-diff", "draft-save", "draft-start",
        "draft-edit", "edt-inventory", "metadata-plan",
        "metadata-summary", "metadata-search", "metadata-object",
    ),
    # Additive v1 alias: existing Windows consumers retain the broad group;
    # command admission uses the specific groups, regardless of declaration order.
    "snapshot.source.read": (
        "source-list", "source-read", "graph-resolve", "impact",
    ),
    "snapshot.compare.read": ("snapshot-diff",),
    "snapshot.git.base": ("snapshot-git-base",),
    "snapshot.semantic.read": ("semantic-query", "source-batch", "module-source"),
    "snapshot.generation.verify": ("generation-verify",),
    # Read-only metadata navigation is admitted separately from other legacy reads.
    "snapshot.metadata.read": ("metadata-summary", "metadata-search", "metadata-object"),
    # Manual draft authoring: exact retained source -> shared draft history only.
    "draft.authoring": (
        "proposal-create", "proposal-diff", "draft-start", "draft-save", "draft-edit",
    ),
    "source.capture": ("capture",),
    "native.execution": (
        "proposal-check", "proposal-platform-check", "proposal-platform-result",
        "proposal-test", "proposal-test-result", "test-profile-register",
        "test-profile-list", "test-profile-disable", "edt-profile-register",
        "edt-profile-list", "edt-profile-disable", "metadata-preview",
        "metadata-result", "metadata-evidence", "native-archive", "draft-check",
    ),
    # Read-only qualification of retained native evidence; it never executes.
    "native.evidence.read": ("test-run-qualify",),
    "source.live.mutate": (
        "proposal-live-apply", "proposal-live-undo", "proposal-live-recover",
        "metadata-live-apply", "metadata-live-undo", "metadata-live-recover",
    ),
    "source.live.status": ("proposal-live-status", "metadata-live-status"),
    "workspace.managed": (
        "metadata-workspace-create", "metadata-workspace-apply",
        "metadata-workspace-undo", "metadata-workspace-status",
        "metadata-workspace-recover",
    ),
    "owner.report.store": (
        "owner-report-build", "owner-report-save", "owner-report-get",
        "owner-report-list",
    ),
}

def _command_capabilities(groups):
    # Keep both broad v1 groups visible to installed Windows clients.
    # Only the explicit aliases below can supply newer admission rules.
    legacy = "snapshot.retained.read"
    administration = "state.administration.write"
    direct = {"edt-inventory", "metadata-plan"}
    result = {}
    for group, commands in groups.items():
        for command in commands:
            if group == legacy and command not in direct:
                continue
            if group == administration and command in _MEMBERSHIP_WRITES:
                continue
            if command in result:
                raise ValueError(f"Ambiguous operation capability: {command}")
            result[command] = group
    if not set(groups[legacy]) <= result.keys():
        raise ValueError("Missing explicit retained operation capability")
    if not set(groups[administration]) <= result.keys():
        raise ValueError("Missing explicit administrative operation capability")
    return result


COMMAND_CAPABILITIES = _command_capabilities(_GROUPS)
_PORTABLE = frozenset({
    "identity.local", "registry.bootstrap", "project.state.read",
    "draft.history.read", "analysis.bytes.plan", "project.membership.write",
})


def capability_status(capability):
    if capability not in _GROUPS:
        return {"supported": False, "reason": "No reviewed OS contract exists"}
    if capability == "analysis.submitted.zip":
        return {"supported": _platform == "linux", "reason": None if _platform == "linux" else "Experimental imported-byte sidecar is qualified only on Linux"}
    if capability == "identity.bootstrap":
        return {"supported": _platform == "linux", "reason": None if _platform == "linux" else "Local profile bootstrap is Linux-only; Windows uses its process token"}
    if capability == "runtime.inspect" or _platform == "win32":
        return {"supported": True, "reason": None}
    if _platform == "linux" and capability in _PORTABLE:
        return {"supported": True, "reason": None}
    if _platform == "linux" and capability in {
        "snapshot.source.read", "snapshot.compare.read", "snapshot.metadata.read",
        "snapshot.semantic.read", "snapshot.git.base",
        "snapshot.generation.verify",
        "draft.authoring", "source.capture",
    }:
        return {"supported": True, "reason": None}
    reason = (
        "Local identity adapter has not been qualified for this OS"
        if capability in _PORTABLE
        else "Requires the Windows adapter; no equivalent retained IO/process contract is enabled"
    )
    return {"supported": False, "reason": reason}


def operation_name(name):
    """Normalize only the fixed local MCP tool naming convention."""
    return name.removeprefix("rentgen_").replace("_", "-")


def operation_supported(name):
    return capability_status(COMMAND_CAPABILITIES.get(operation_name(name)))["supported"]


def require_operation(name):
    capability = COMMAND_CAPABILITIES.get(operation_name(name))
    status = capability_status(capability)
    if not status["supported"]:
        raise CoreError(
            "CAPABILITY_UNAVAILABLE",
            "This operation is unavailable on the current OS",
            details={
                "operation": name, "capability": capability,
                "platform": _platform, "contract_version": CONTRACT_VERSION,
                "reason": status["reason"],
            },
        )


# Long-running or host-integrated components, separate from per-operation groups.
# Each entry mirrors the platform gate of its entry point; nothing is inferred.
_COMPONENTS = {
    "local_gui": (
        frozenset({"linux"}),
        "The experimental local ZIP GUI is qualified only on Linux",
    ),
    "observer_service": (
        frozenset({"win32"}),
        "Observer and the source service require the Windows SCM and retained IO",
    ),
    "native_execution": (
        frozenset({"win32"}),
        "Native platform and EDT execution requires the Windows process and retained IO adapter",
    ),
    "companion_editor": (
        frozenset({"win32"}),
        "The Companion editor profile is accepted only for Windows Core installations",
    ),
}


def component_status(name):
    if name not in _COMPONENTS:
        return {"supported": False, "reason": "No reviewed component contract exists"}
    platforms, reason = _COMPONENTS[name]
    supported = _platform in platforms
    return {"supported": supported, "reason": None if supported else reason}


def capability_report():
    """Support matrix only: this grants no membership or installed-runtime claim."""
    return {
        "contract_version": CONTRACT_VERSION,
        "platform": _platform,
        "scope": "os-adapter-support",
        "capabilities": {
            capability: {**capability_status(capability), "operations": list(commands)}
            for capability, commands in _GROUPS.items()
        },
        # CLI and stdio MCP processes start on every OS; each operation above is
        # admitted or refused before identity, project or payload access.
        "components": {name: component_status(name) for name in _COMPONENTS},
        "permissions": "Current project membership is checked independently on every operation",
        "dependencies": "Installed native runtimes and profiles are checked by their adapters",
    }
