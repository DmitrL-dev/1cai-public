"""Explicit local composition; administrative state reads never open sources."""
from dataclasses import dataclass, field
from pathlib import Path
from typing import Callable
from uuid import uuid4

from .context import Explicit, ProjectContext
from .errors import CoreError
from .registry import ProjectRegistry
from .resolver import ContextResolver
from .state import ProjectState


def _semantic_module(path, sha256):
    """An optional native component pinned by a trusted local operator."""
    import hashlib
    import importlib.util
    import sys

    error = CoreError("SEMANTIC_MODULE_UNAVAILABLE", "Expected the pinned Rust semantic module")
    try:
        filename = "_rentgen_semantic.pyd" if sys.platform == "win32" else "_rentgen_semantic.so"
        if (not path.is_absolute() or path.name != filename or path.is_symlink()
                or not path.is_file() or not 0 < path.stat().st_size <= 32 * 1024**2):
            raise error
        with path.open("rb") as stream:
            if hashlib.file_digest(stream, "sha256").hexdigest() != sha256:
                raise error
        spec = importlib.util.spec_from_file_location("_rentgen_semantic", path)
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        if getattr(module, "ABI", None) != 1:
            raise error
        return module
    except (OSError, ImportError) as exc:
        raise error from exc


@dataclass(frozen=True)
class LocalRuntime:
    registry_path: Path
    graph_reader_factory: object = None
    graph_builder: object = None
    diagnostic_provider: object = None
    snapshot_core: tuple[Path, str] | None = field(default=None, repr=False)

    def _checkpoint_reader(self):
        # Loaded only after the resolver has authenticated this project and
        # selected a published snapshot. Older ABI 1 modules may lack the reader.
        pin = self.snapshot_core
        if (type(pin) is not tuple or len(pin) != 2
                or not isinstance(pin[0], Path) or type(pin[1]) is not str):
            raise CoreError("SEMANTIC_MODULE_UNAVAILABLE", "Expected the pinned Rust semantic module")
        return getattr(_semantic_module(*pin), "Checkpoints", None)

    @property
    def registry(self):
        return ProjectRegistry(self.registry_path)

    def state_context(self, principal, project_id, *, permissions=()):
        """Authenticate before administrative payload/root IO; no snapshot lookup."""
        project = self.registry.get(project_id)
        state = ProjectState(project.state_root / "state.sqlite3", project_id)
        with state.transaction(principal) as tx:
            tx.require_all(set(permissions))
        return ProjectContext(
            project_id, principal, str(uuid4()), state, project.source_root
        )

    def head(self, principal, project_id):
        ctx = self.state_context(principal, project_id)
        with ctx.state.transaction(principal) as tx:
            return tx.get_project_head()

    def semantic_query(self, ctx, snapshot, config, args, *, cancelled=lambda: False):
        return self._native_read(ctx, snapshot, config, "semantic-query", args,
                                 cancelled=cancelled)

    def source_batch(self, ctx, snapshot, config, refs, *, mcp=False, cli_id=None, cancelled=lambda: False):
        return self._native_read(ctx, snapshot, config, "source-batch", refs,
                                 mcp=mcp, cli_id=cli_id, cancelled=cancelled)

    def owned_component(self, ctx, snapshot, config, manifest, manifest_sha256, binary_sha256,
                        *, callsite=None, template_pin=None, cancelled=lambda: False):
        """Internal batch projection for an owned fixture. No executable or local file arguments."""
        return self._native_read(ctx, snapshot, config, "source-batch",
                                 (manifest, manifest_sha256, binary_sha256),
                                 cancelled=cancelled, component=True, callsite=callsite, template_pin=template_pin)

    def owned_archive(self, ctx, snapshot, config, archive, archive_sha256, manifest_sha256, binary_sha256,
                      *, callsite, template_pin, cancelled=lambda: False):
        """Inspect an owned template in the same guarded snapshot as its BSL caller."""
        if archive_sha256 is None or callsite is None or template_pin is None:
            raise CoreError("INVALID_QUERY_OPTIONS", "Archive, template and call site are required")
        return self._native_read(ctx, snapshot, config, "source-batch",
                                 (archive, manifest_sha256, binary_sha256), component=True,
                                 cancelled=cancelled, callsite=callsite, template_pin=template_pin,
                                 archive_sha256=archive_sha256)

    def owned_review(self, ctx, config, old, new, *, archive, manifest_sha256, callsite, template_pin,
                     profile, changed, identical, cancelled=lambda: False, explain=False,
                     tool_pins=None, expect_review_id=None):
        """Read two owned archives. Only a trusted local adapter supplies the engine and probe pins."""
        import json
        from .capabilities import require_operation

        require_operation("source-batch")
        left, old_zip, old_binary = old
        right, new_zip, new_binary = new

        def checkpoint():
            if cancelled():
                raise CoreError("OPERATION_INTERRUPTED", "Comparison cancelled")

        def binding():
            checkpoint()
            with ctx.state.transaction(ctx.principal) as tx:
                tx.require_all({"project:read"})
                records = tuple((tx.get_snapshot(key), tx.get_snapshot_layers(key)) for key in (left, right))
                head = tx.get_project_head() if tool_pins is not None else None
                if head is not None and head.snapshot != records[1][0].snapshot:
                    raise CoreError("SOURCE_REF_MISMATCH", "Comparison target is no longer current")
                return records, head

        before = binding()
        if expect_review_id is not None and (tool_pins is None or type(expect_review_id) is not str):
            raise CoreError("INVALID_QUERY_OPTIONS", "Expected pinned tools and a comparison ID")
        if tool_pins is not None and (type(tool_pins) is not tuple or len(tool_pins) != 2
                                      or not all(type(pin) is str for pin in tool_pins)):
            raise CoreError("INVALID_QUERY_OPTIONS", "Expected the trusted comparison tools")
        registration = self.registry.get(ctx.project_id)
        if not self.registry_path.is_absolute() or registration.state_root != ctx.state.path.parent:
            raise CoreError("SOURCE_REF_MISMATCH", "Project registration changed")
        module = _semantic_module(*config[:2])
        if (getattr(module, "OWNED_REVIEW_SCHEMA", None) != 1
                or (explain and getattr(module, "OWNED_EXPLANATION_SCHEMA", None) != 1)
                or (tool_pins is not None and getattr(module, "OWNED_REOPEN_SCHEMA", None) != 1)
                or not callable(getattr(module, "owned_selection", None))
                or not callable(getattr(module, "owned_review", None))):
            raise CoreError("SEMANTIC_MODULE_UNAVAILABLE", "Archive comparison requires a compatible module")

        def reopen(snapshot, payload, binary):
            checkpoint()
            return self._native_read(ctx, snapshot, config, "source-batch",
                                     (archive, manifest_sha256, binary), component=True, cancelled=cancelled,
                                     callsite=callsite, template_pin=template_pin, archive_sha256=payload,
                                     selection_only=True)

        first = reopen(left, old_zip, old_binary)
        second = reopen(right, new_zip, new_binary)
        checkpoint()
        options = {} if explain is False else {"explain": explain}
        if tool_pins is not None:
            head = before[1]
            options["binding"] = (str(self.registry_path), (head.revision, head.source_revision),
                                  (*tool_pins, config[1]), expect_review_id)
        report = json.loads(module.owned_review(first, second, profile, changed, identical, **options))
        if self.registry.get(ctx.project_id) != registration:
            raise CoreError("SOURCE_REF_MISMATCH", "Project registration changed")
        if binding() != before:
            raise CoreError("SNAPSHOT_CORRUPT", "Snapshot catalog binding changed")
        return report

    def module_source(self, ctx, snapshot, config, path, *, mcp=False, cli_id=None, cancelled=lambda: False,
                      verify_inputs=False):
        return self._native_read(ctx, snapshot, config, "module-source", path,
                                 mcp=mcp, cli_id=cli_id, cancelled=cancelled, verify_inputs=verify_inputs)

    def snapshot_git_base(self, ctx, *, base_snapshot, snapshot, base_commit, tip_commit,
                          repository, git_executable, git_sha256, semantic_module, semantic_sha256,
                          _saved_side=None, current_snapshot=None, current_commit=None, plan_cursor=None,
                          plan_module=None, expect_plan_id=None, follow_plan_module=None, plan_descriptor=None,
                          current_module_layer=None, upstream_module_layer=None):
        """Supply typed catalog sessions and the pinned Git policy to the Rust verifier."""
        from contextlib import ExitStack, contextmanager
        import json
        from .capabilities import require_operation
        from .generation_verification import _catalog_session
        from rentgen_graph.snapshot_adapter import RentgenGraphReaderFactory

        require_operation("snapshot-git-base")
        choices = sum(value is not None for value in (plan_module, follow_plan_module, plan_descriptor))
        transfer = current_module_layer is not None or upstream_module_layer is not None
        if transfer and follow_plan_module is None:
            raise CoreError("GIT_BASE_INVALID", "Layer selection requires a module move lookup")
        inspect = choices > 0 or expect_plan_id is not None

        def binding():
            with ctx.state.transaction(ctx.principal) as tx:
                tx.require_all({"project:read", "analysis:run"})
                rows = tx.get_project_head(), tx.get_snapshot(base_snapshot), tx.get_snapshot(snapshot)
                if current_snapshot is not None:
                    rows += (tx.get_snapshot(current_snapshot),)
                    if inspect:
                        rows += (tuple(tuple((layer.layer_id, layer.kind, layer.source_format)
                                             for layer in tx.get_snapshot_layers(pin))
                                       for pin in (base_snapshot, snapshot, current_snapshot)),)
            project = self.registry.get(ctx.project_id)
            if (project.state_root != ctx.state.path.parent or project.source_root != ctx.source_root
                    or repository != project.source_root):
                raise CoreError("GIT_SNAPSHOT_CONTEXT", "Expected the registered project repository")
            return rows

        initial = binding()
        library = _semantic_module(semantic_module, semantic_sha256)
        if not callable(getattr(library, "git_base", None)):
            raise CoreError("SEMANTIC_MODULE_UNAVAILABLE", "Git verification requires a compatible module")
        selection = ()
        if _saved_side is not None:
            if getattr(library, "GIT_MERGE_BASE_SCHEMA", None) != 2:
                raise CoreError("SEMANTIC_MODULE_UNAVAILABLE", "Saved Git sides require schema 2")
            selection = (_saved_side,)
        options = {}
        if current_snapshot is not None or current_commit is not None or plan_cursor is not None:
            if getattr(library, "GIT_PLAN_SCHEMA", None) != 3:
                raise CoreError("SEMANTIC_MODULE_UNAVAILABLE", "A three-snapshot Git plan requires schema 3")
            options["retained"] = (current_snapshot, current_commit, plan_cursor)
        if inspect:
            if getattr(library, "GIT_MODULE_REVIEW_SCHEMA", None) != 1:
                raise CoreError("SEMANTIC_MODULE_UNAVAILABLE", "Git module review requires schema 1")
            if choices > 1:
                raise CoreError("GIT_BASE_INVALID", "Choose one module review mode")
            if plan_descriptor is not None:
                if getattr(library, "GIT_DESCRIPTOR_REVIEW_SCHEMA", None) != 1:
                    raise CoreError("SEMANTIC_MODULE_UNAVAILABLE", "Git descriptor review requires schema 1")
                options["inspection"] = (plan_descriptor, expect_plan_id, "descriptor")
            elif follow_plan_module is not None:
                if getattr(library, "GIT_MODULE_MOVES_SCHEMA", None) != 1:
                    raise CoreError("SEMANTIC_MODULE_UNAVAILABLE", "Git module moves require schema 1")
                if transfer:
                    if getattr(library, "GIT_LAYER_MOVES_SCHEMA", None) != 1:
                        raise CoreError("SEMANTIC_MODULE_UNAVAILABLE", "Git layer selection requires schema 1")
                    options["inspection"] = (follow_plan_module, expect_plan_id, current_module_layer, upstream_module_layer)
                else:
                    options["inspection"] = (follow_plan_module, expect_plan_id, "follow")
            else:
                options["inspection"] = (plan_module, expect_plan_id)
        factory = self.graph_reader_factory or RentgenGraphReaderFactory()

        @contextmanager
        def opened(catalog):
            with ExitStack() as stack:
                reader = getattr(library, "Checkpoints", None)
                checkpoints = reader(ctx.state.path) if reader else None
                if checkpoints is not None:
                    from ._sqlite import close_checkpoints
                    stack.callback(close_checkpoints, checkpoints)
                with _catalog_session(ctx, catalog, factory, lambda: None, checkpoints=checkpoints) as session:
                    yield session

        return json.loads(library.git_base(ctx.project_id, (base_snapshot, snapshot, base_commit, tip_commit),
            (repository, git_executable, git_sha256), initial, binding, opened, *selection, **options))

    def _native_read(self, ctx, snapshot, config, operation, args, *, mcp=False, cli_id=None, cancelled,
                     verify_inputs=False, component=False, callsite=None, template_pin=None, archive_sha256=None,
                     selection_only=False):
        """Own the existing Core session. Rust closes it before any cache commit."""
        from contextlib import ExitStack
        import json
        from .capabilities import require_operation
        from .generation_verification import _catalog_session
        from .context import SnapshotRef
        from rentgen_graph.snapshot_adapter import RentgenGraphReaderFactory

        require_operation(operation)
        library, sha256, cache = config
        if selection_only and (archive_sha256 is None or callsite is None or template_pin is None):
            raise CoreError("INVALID_QUERY_OPTIONS", "Archive, template and call site are required")
        pin = SnapshotRef(ctx.project_id, snapshot, snapshot)
        metadata = operation == "semantic-query" and args["query"] == "metadata"
        compile_inputs = operation == "proposal-platform-result"
        if operation == "semantic-query":
            verify_inputs = args["query"] == "inputs"
        module_identity = verify_inputs or operation == "module-source" or (
            operation == "semantic-query" and args["query"] == "identity")
        if operation == "semantic-query" and (
                metadata and args.get("path") is not None or not metadata and (
                    args.get("layer") is not None or args.get("metadata_type") is not None)):
            raise CoreError("INVALID_QUERY_OPTIONS", "Invalid filters for this query")

        def checkpoint():
            if cancelled():
                raise CoreError("OPERATION_INTERRUPTED", "Semantic query cancelled")

        def binding():
            checkpoint()
            with ctx.state.transaction(ctx.principal) as tx:
                tx.require_all(args["permissions"] if compile_inputs else {"project:read"})
                need_layers = metadata or module_identity or compile_inputs or template_pin is not None
                return tx.get_snapshot(snapshot), tx.get_snapshot_layers(snapshot) if need_layers else ()

        def authorize():
            if binding() != (catalog, layers):
                raise CoreError("SNAPSHOT_CORRUPT", "Snapshot catalog binding changed")

        catalog, layers = binding()
        project = self.registry.get(ctx.project_id)
        if catalog.snapshot != pin or project.state_root != ctx.state.path.parent:
            raise CoreError("SOURCE_REF_MISMATCH", "Snapshot binding changed")
        if not self.registry_path.is_absolute():
            raise CoreError("SOURCE_REF_MISMATCH", "Expected an absolute registry")
        if operation in {"semantic-query", "module-source"} and (cache is None or not cache.is_absolute()
                or cache.is_symlink() or not cache.is_dir()
                or any(cache.resolve(strict=True).is_relative_to(root)
                       for root in (project.source_root, project.state_root))):
            raise CoreError("SEMANTIC_CACHE_UNAVAILABLE", "Expected an external private cache")
        module = _semantic_module(library, sha256)
        if operation == "semantic-query" and args["query"] == "unlinked" and getattr(module, "UNLINKED_SCHEMA", None) != 1:
            raise CoreError("SEMANTIC_MODULE_UNAVAILABLE", "Unlinked form events require a compatible Rust module")
        if compile_inputs and args["expected_save"] is not None and not callable(getattr(module, "bind_compile", None)):
            raise CoreError("SEMANTIC_MODULE_UNAVAILABLE", "A save-aware Rust module is required")
        if compile_inputs and not callable(getattr(module, "compile_inputs", None)):
            raise CoreError("SEMANTIC_MODULE_UNAVAILABLE", "Compiler input verification requires a compatible module")
        if operation == "source-batch" and not callable(getattr(module, "sources", None)):
            raise CoreError("SEMANTIC_MODULE_UNAVAILABLE", "Source batches require a compatible module")
        if component and not callable(getattr(module, "owned_component", None)):
            raise CoreError("SEMANTIC_MODULE_UNAVAILABLE", "Owned component selection requires a compatible module")
        if template_pin is not None and getattr(module, "OWNED_TEMPLATE_SCHEMA", None) != 1:
            raise CoreError("SEMANTIC_MODULE_UNAVAILABLE", "Template verification requires a compatible module")
        if archive_sha256 is not None and (getattr(module, "OWNED_ARCHIVE_SCHEMA", None) != 1
                                           or not callable(getattr(module, "owned_archive", None))):
            raise CoreError("SEMANTIC_MODULE_UNAVAILABLE", "Archive verification requires a compatible module")
        if metadata and not callable(getattr(module, "metadata", None)):
            raise CoreError("SEMANTIC_MODULE_UNAVAILABLE", "Metadata search requires a compatible module")
        if operation == "module-source" and not callable(getattr(module, "module_source", None)):
            raise CoreError("SEMANTIC_MODULE_UNAVAILABLE", "Module source requires a compatible module")
        if operation == "semantic-query" and module_identity and not callable(getattr(module, "identity", None)):
            raise CoreError("SEMANTIC_MODULE_UNAVAILABLE", "Module identity requires a compatible module")
        if verify_inputs and getattr(module, "RETAINED_INPUTS_SCHEMA", None) != 1:
            raise CoreError("SEMANTIC_MODULE_UNAVAILABLE", "Retained input verification requires a compatible module")
        factory = self.graph_reader_factory or RentgenGraphReaderFactory()
        with ExitStack() as stack:
            # Older ABI 1 builds and Windows keep their existing per-check connections.
            reader = getattr(module, "Checkpoints", None)
            options = {}
            if reader is not None:
                from ._sqlite import close_checkpoints
                owned = reader(ctx.state.path)
                stack.callback(close_checkpoints, owned)
                options["checkpoints"] = owned
                if operation == "source-batch":
                    if component and hasattr(owned, "component_retention"):
                        retain = {"include_template": True} if template_pin is not None else {}
                        if archive_sha256 is not None:
                            retain["archived"] = True
                        options["retain_source"] = owned.component_retention(args, callsite, **retain)
                    elif not component and hasattr(owned, "batch_retention"):
                        options["retain_source"] = owned.batch_retention(args)
            session = stack.enter_context(_catalog_session(ctx, catalog, factory, checkpoint, **options))
            hooks = stack.close, authorize, cancelled
            identity = ctx.project_id, snapshot
            if operation == "source-batch" and component:
                opts = {}
                if template_pin is not None:
                    opts["declaration"] = (template_pin, [
                        (layer.layer_id, layer.ordinal, layer.kind, layer.source_format) for layer in layers
                    ])
                if archive_sha256 is not None:
                    if selection_only:
                        return module.owned_selection(identity, args, session, hooks, callsite=callsite,
                                                      archive_sha=archive_sha256, **opts)
                    return json.loads(module.owned_archive(identity, args, session, hooks, callsite=callsite,
                                                           archive_sha=archive_sha256, **opts))
                return json.loads(module.owned_component(identity, args, session, hooks, callsite=callsite, **opts))
            if compile_inputs:
                raw = module.compile_inputs(identity, args["selection"],
                    [(layer.layer_id, layer.kind, layer.source_format) for layer in layers],
                    args["documents"], session, (hooks, args["inspect"]),
                    **({"expected_save": args["expected_save"]} if args["expected_save"] is not None else {}))
                return {"compile_inputs": json.loads(raw)}
            if operation == "source-batch":
                raw = module.sources(str(self.registry_path), identity, args, (mcp, cli_id), session, hooks)
            elif operation == "module-source":
                raw = module.module_source(
                    (str(self.registry_path), str(cache)), identity, (args, mcp, cli_id),
                    [(layer.layer_id, layer.source_format) for layer in layers], session, hooks,
                    **({"verify_inputs": True} if verify_inputs else {}))
            elif module_identity:
                raw = module.identity(
                    (str(self.registry_path), str(cache)), identity,
                    (args["query"], args.get("path"), args.get("name"), args.get("offset", 0)),
                    [(layer.layer_id, layer.source_format) for layer in layers], session, hooks)
            elif metadata:
                raw = module.metadata(
                    (str(self.registry_path), str(cache)), identity,
                    (args.get("name"), args.get("layer"), args.get("metadata_type"), args.get("offset", 0)),
                    [(layer.layer_id, layer.source_format) for layer in layers], session, hooks)
            else:
                raw = module.query(
                    (str(self.registry_path), str(cache)), identity,
                    (args["query"], args.get("path"), args.get("name"), args.get("offset", 0)),
                    session, hooks)
        if operation in {"source-batch", "module-source"} and cli_id is not None:
            return raw
        family = {"source-batch": "source_batch", "module-source": "module_source"}.get(operation, "semantic")
        return {family: json.loads(raw)}

    def _source_request(self, principal, project_id, snapshot_id, *, cancelled=lambda: False, **query):
        def checkpoint():
            if cancelled():
                raise CoreError("OPERATION_INTERRUPTED", "Source read cancelled")

        resolver = ContextResolver(self.registry, graph_reader_factory=self.graph_reader_factory)
        return resolver._source_request(
            principal, Explicit(project_id), snapshot_id, authorize_read=checkpoint,
            loader=self._checkpoint_reader if self.snapshot_core is not None else None, **query,
        )

    def resolve(
        self,
        principal,
        project_id,
        snapshot_id=None,
        *,
        authorize_read: Callable[[], None] | None = None,
    ):
        options = {} if authorize_read is None else {"authorize_read": authorize_read}
        if self.snapshot_core is not None:
            options["posix_checkpoint_loader"] = self._checkpoint_reader
        return ContextResolver(
            self.registry, graph_reader_factory=self.graph_reader_factory
        ).resolve_context(principal, Explicit(project_id), snapshot_id, **options)
