"""Resolve explicit project scope before any project source IO."""

from dataclasses import dataclass
import sys
from typing import Callable, TYPE_CHECKING
from uuid import uuid4

from .context import (
    Explicit,
    Principal,
    ProjectContext,
    SnapshotRef,
    UseConfiguredDefault,
    validate_project_id,
)
from .errors import CoreError
from .registry import ProjectRegistry
from .state import ProjectState
from .graph import GraphReaderFactory
from .sources import SnapshotSources, SnapshotGraph, verify_generation

if TYPE_CHECKING:
    from ._posix_snapshot_session import PosixSnapshotLimits
    from ._verified_graph import VerifiedGraphLimits


@dataclass(frozen=True)
class ContextResolver:
    registry: ProjectRegistry
    configured_default: str | None = None
    graph_reader_factory: GraphReaderFactory | None = None
    posix_snapshot_limits: "PosixSnapshotLimits | None" = None
    posix_graph_limits: "VerifiedGraphLimits | None" = None

    def __post_init__(self):
        if self.configured_default is not None:
            validate_project_id(self.configured_default)

    def resolve_context(
        self,
        principal: Principal,
        selection: Explicit | UseConfiguredDefault,
        snapshot_id: str | None = None,
        *,
        request_id: str | None = None,
        authorize_read: Callable[[], None] | None = None,
        posix_checkpoint_loader: Callable[[], type | None] | None = None,
    ) -> ProjectContext:
        """Use only adapter-authenticated principal and explicit selection DTOs.

        Absence is represented by UseConfiguredDefault; blank/unknown selectors
        must never be retried through default. No global current project exists.
        """
        project_id, project, state, catalog = self._select(principal, selection, snapshot_id)
        snapshot, sources, graph = None, None, None
        if posix_checkpoint_loader is not None and sys.platform != "linux":
            raise CoreError("CAPABILITY_UNAVAILABLE", "Native snapshot checkpoints require Linux")
        if catalog is not None:
            if sys.platform == "linux":
                from ._posix_snapshot_facade import PosixSnapshotGraph

                sources = self._posix_sources(principal, state, catalog, authorize_read, posix_checkpoint_loader)
                sources._verify()
                snapshot = catalog.snapshot
                graph = PosixSnapshotGraph(snapshot, sources)
            else:
                path = project.state_root / catalog.generation_relpath
                verification_options = (
                    {} if authorize_read is None else {"authorize_read": authorize_read}
                )
                verify_generation(path, catalog, **verification_options)
                if self.graph_reader_factory is None:
                    raise CoreError(
                        "GRAPH_ADAPTER_UNAVAILABLE",
                        "A graph reader adapter must be explicitly installed",
                    )
                snapshot = catalog.snapshot
                sources = SnapshotSources(snapshot, state, principal, path)
                graph = SnapshotGraph(snapshot, sources, self.graph_reader_factory)
        return ProjectContext(
            project_id,
            principal,
            request_id or str(uuid4()),
            state,
            project.source_root,
            snapshot,
            sources,
            graph,
        )

    def _select(self, principal, selection, snapshot_id):
        if isinstance(selection, Explicit):
            project_id = selection.project_id
        elif (
            isinstance(selection, UseConfiguredDefault)
            and self.configured_default is not None
        ):
            project_id = self.configured_default
        else:
            raise CoreError(
                "PROJECT_REQUIRED", "An explicit or configured project is required"
            )
        project = self.registry.get(project_id)
        state = ProjectState(project.state_root / "state.sqlite3", project_id)
        with state.transaction(principal) as tx:
            if snapshot_id is not None:
                SnapshotRef(project_id, snapshot_id, snapshot_id)
                catalog = tx.get_snapshot(snapshot_id)
            else:
                head = tx.get_project_head()
                catalog = (
                    None
                    if head.snapshot is None
                    else tx.get_snapshot(head.snapshot.snapshot_id)
                )
        return project_id, project, state, catalog

    def _posix_sources(self, principal, state, catalog, authorize_read, loader, *, expected_catalog=None):
        from ._posix_snapshot_facade import PosixSnapshotSources
        from ._posix_snapshot_session import PosixSnapshotLimits
        from ._verified_graph import VerifiedGraphLimits

        return PosixSnapshotSources(
            catalog.snapshot, state, principal, self.graph_reader_factory,
            (PosixSnapshotLimits(copied_byte_budget=2560 * 1024**2,
                                 resident_byte_budget=4 * 1024**3)
             if self.posix_snapshot_limits is None else self.posix_snapshot_limits),
            (VerifiedGraphLimits(image_buffer_budget=2 * 1024**3)
             if self.posix_graph_limits is None else self.posix_graph_limits),
            authorize_read if authorize_read is not None else lambda: None,
            _checkpoint_reader=loader() if loader is not None else None,
            _expected_catalog=expected_catalog,
        )

    def _source_request(self, principal, selection, snapshot_id, *, loader, authorize_read,
                        page=None, ref=None, layer=None, path=None, on_selected=None):
        """Return only the requested data. No unverified context escapes to the caller."""
        def read(sources):
            if page is not None:
                return sources.list_entries(**page)
            if ref is not None:
                return ref, sources.read_source(ref)
            return sources.read_path(layer, path)

        if loader is None and sys.platform != "linux":
            context = self.resolve_context(principal, selection, snapshot_id)
            require_snapshot(context)
            return read(context.sources)

        project_id, project, state, catalog = self._select(principal, selection, snapshot_id)
        if sys.platform != "linux":
            raise CoreError("CAPABILITY_UNAVAILABLE", "Native snapshot checkpoints require Linux")
        if catalog is None:
            raise CoreError("SNAPSHOT_REQUIRED", "A published project snapshot is required")
        authorize_read()
        sources = self._posix_sources(
            principal, state, catalog, authorize_read, loader,
            expected_catalog=catalog if loader is None else None,
        )

        guard_root = loader is None and on_selected is not None

        def current():
            registration = self.registry.get(project_id)
            if guard_root and registration.state_root != project.state_root:
                # The former root may no longer exist or belong to this project.
                raise CoreError("SOURCE_REF_MISMATCH", "Snapshot binding changed")
            with state.transaction(principal) as tx:
                tx.require_all({"project:read"})
                published = tx.get_snapshot(catalog.snapshot.snapshot_id)
            authorize_read()
            return registration, published

        if loader is None:
            # Preserve the exact selection for a later CLI disclosure check.
            # Neither closure holds sources, file handles or a transaction.
            def matches_selection():
                return current() == (project, catalog)

            if on_selected is not None:
                on_selected(matches_selection)
            # The operation itself verifies the whole generation. Recheck the
            # original selection after all descriptors and the graph are closed.
            result = read(sources)
            try:
                if sources._busy or not matches_selection():
                    raise CoreError("SOURCE_REF_MISMATCH", "Snapshot binding changed")
                return result
            finally:
                del result  # Do not retain rejected source bytes in a traceback.

        request = getattr(sources._checkpoint_reader, "source_request", None)
        if request is not None:
            return request(sources, (project, catalog), current, page=page, reference=ref,
                           layer=layer, path=path)
        sources._verify()  # Earlier ABI 1 modules keep the original two sessions.
        return read(sources)


def require_permission(ctx: ProjectContext, permission: str) -> None:
    """Standalone check; mutations must check inside the same write unit of work."""
    if ctx is None:
        raise CoreError("CONTEXT_REQUIRED", "Project context is required")
    with ctx.state.transaction(ctx.principal) as tx:
        tx.require_all({permission})


def require_snapshot(ctx: ProjectContext) -> SnapshotRef:
    if ctx is None:
        raise CoreError("CONTEXT_REQUIRED", "Project context is required")
    if ctx.snapshot is None:
        raise CoreError("SNAPSHOT_REQUIRED", "A published project snapshot is required")
    return ctx.snapshot
