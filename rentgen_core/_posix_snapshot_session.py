"""Internal copied POSIX generation owner; no capture or public OS admission."""
from contextlib import ExitStack
from dataclasses import asdict, dataclass
import errno
import os
from pathlib import PurePosixPath
import stat
import sys
from threading import get_ident
from time import monotonic

from . import _posix_source_tree as retained, _sqlite
from ._read_operation_budget import ReadOperationBudget
from ._verified_graph import VerifiedGraphLimits
from .context import Principal, SnapshotRef
from .errors import CoreError
from .graph import open_verified_graph
from .manifests import parse_manifest, sha256
from .sources import SourceEntry, SourceRef, _corrupt, _MAX_MANIFEST, _MAX_DERIVED, _retained_layers
from .state import ProjectState


@dataclass(frozen=True)
class PosixSnapshotLimits:
    """Explicit byte-image accounting, not a process RSS or filesystem lease cap."""
    copied_byte_budget: int
    resident_byte_budget: int
    max_source_entries: int = 20_000
    max_inventory_items: int = 200_000
    max_retained_descriptors: int = 1024
    max_relative_components: int = 128
    max_manifest_bytes: int = _MAX_MANIFEST
    deadline_seconds: int = 30

    def __post_init__(self):
        maxima = (2560 * 1024**2, 4 * 1024**3, 20_000, 200_000,
                  65_536, 256, _MAX_MANIFEST, 30)
        if any(type(value) is not int or not 1 <= value <= maximum
               for value, maximum in zip(asdict(self).values(), maxima)):
            raise CoreError("INVALID_QUERY_OPTIONS", "Typed bounded POSIX session budgets required")


def _invalid():
    return CoreError("SNAPSHOT_READ_SESSION_INVALID", "POSIX session is not active on its owner")


def _limit():
    return CoreError("SNAPSHOT_READ_LIMIT_EXCEEDED", "POSIX session resource budget exceeded")


def open_posix_snapshot_session(*, state, principal, snapshot, graph_reader_factory,
                                limits, graph_limits, authorize_read, operation_budget=None,
                                expected_catalog=None, checkpoints=None, retain_source=None):
    """Trusted internal factory; derive the retained root from the state locator."""
    return _PosixSnapshotSession(state, principal, snapshot, graph_reader_factory,
                                 limits, graph_limits, authorize_read, operation_budget,
                                 expected_catalog, checkpoints, retain_source)


class _PosixSnapshotSession:
    def __init__(self, state, principal, snapshot, factory, limits, graph_limits, authorize,
                 operation_budget=None, expected_catalog=None, checkpoints=None, retain_source=None):
        if (type(state) is not ProjectState or type(principal) is not Principal
                or type(snapshot) is not SnapshotRef or state.project_id != snapshot.project_id
                or type(limits) is not PosixSnapshotLimits
                or type(graph_limits) is not VerifiedGraphLimits or not callable(authorize)
                or (operation_budget is not None and type(operation_budget) is not ReadOperationBudget)):
            raise CoreError("INVALID_QUERY_OPTIONS", "Typed trusted POSIX session inputs required")
        self._state, self._principal, self.snapshot = state, principal, snapshot
        self._checkpoints = checkpoints
        self._retain_source = retain_source
        self._same_catalog = None
        if expected_catalog is not None:
            self._catalog = expected_catalog
        self._factory, self._limits, self._graph_limits = factory, limits, graph_limits
        self._authorize_read = authorize
        self._phase, self._owner, self._busy = "new", None, False
        self._stack, self._graph_context, self._reader = None, None, None
        self._directories, self._buffers = {}, {}
        self._stamps = getattr(checkpoints, "snapshot_inventory", dict)()
        self._observe = getattr(self._stamps, "observe", None)
        self._split_leaf = getattr(self._stamps, "split_leaf", None)
        self._path_depth = getattr(self._stamps, "path_depth", None)
        self._inventory_dirs = None
        self._manifest = self._document = None
        self._entries, self._index = (), {}
        self._used, self._resident_peak = 0, 0
        self._source_bytes = 0
        self._summary = None
        self._operation_budget = operation_budget
        self._budget_leases = []
        self._budget_registered = False
        self._descriptor_caps = []
        self._retained_open_started = False

    def _owner_check(self):
        if self._owner != (os.getpid(), get_ident()):
            raise _invalid()

    def _checkpoint(self):
        # N invokes this callback during an already-busy graph operation.
        self._owner_check()
        if self._phase not in {"entering", "active"}:
            raise _invalid()
        self._deadline_check()
        self._authorize_read()
        self._deadline_check()
        if self._checkpoints is None:
            context = self._state.transaction(self._principal)
        else:
            unit = _sqlite.transaction(self._state.path, checkpoints=self._checkpoints)
            context = self._state._checked_transaction(self._principal, False, unit)
        with context as tx:
            tx.require_all({"project:read"})
            if self._same_catalog is None:
                catalog = tx.get_snapshot(self.snapshot.snapshot_id)
            else:
                catalog = tx._read_snapshot(self.snapshot.snapshot_id, self._catalog, self._same_catalog)
        if catalog.snapshot != self.snapshot or (
            hasattr(self, "_catalog") and catalog != self._catalog
        ):
            raise _corrupt("POSIX session catalog binding changed")
        self._deadline_check()
        return catalog

    def _deadline_check(self):
        if self._operation_budget is not None:
            self._operation_budget.checkpoint()
        if monotonic() >= self._deadline:
            raise CoreError("SNAPSHOT_READ_DEADLINE_EXCEEDED", "POSIX session deadline exceeded")

    def _reserve_resident(self, size):
        if size > self._limits.resident_byte_budget:
            raise _limit()
        self._resident_peak = max(self._resident_peak, size)

    def _unchanged(self, path, stamp):
        if self._observe is not None:
            return self._observe(path, stamp)
        return self._stamps.setdefault(path, stamp) == stamp

    def _copy(self, relative, maximum, *, exact=None, digest=None):
        raw = None
        try:
            self._checkpoint()
            parts = self._split_leaf(relative) if self._split_leaf is not None else None
            if parts is None:
                path = PurePosixPath(relative)
                parent, name = str(path.parent), path.name
                if parent == ".":
                    parent = ""
            else:
                parent, name = parts
            directory = self._directories[parent]
            with directory.file(name) as stream:
                before = os.fstat(stream.fileno())
                stamp = retained._stamp(before)
                if not self._unchanged(relative, stamp):
                    raise _corrupt("Retained file changed before copying")
                size = before.st_size
                if size > maximum or (exact is not None and size != exact):
                    raise _corrupt("Retained file size does not match its bound")
                if self._used + size > self._limits.copied_byte_budget:
                    raise _limit()
                # read(size + 1) bounds even a concurrent grow; no whole-file bytearray.
                # Derived inputs count towards _used but are discarded after verification.
                held = len(self._manifest or b"") + self._source_bytes
                self._reserve_resident(held + size + 1)
                if self._operation_budget is not None:
                    # Charge the entire possible read, including its grow/probe
                    # byte and derived copies later discarded after verification.
                    # The legacy per-session _used remains verified payload size.
                    self._operation_budget.charge_copy(size + 1)
                    self._budget_leases.append(self._operation_budget.reserve_images(size + 1))
                raw = stream.read(size + 1)
                if len(raw) != size or (digest is not None and sha256(raw) != digest):
                    raise _corrupt("Retained artifact bytes do not match manifest")
                self._used += size
            self._checkpoint()
            return raw
        except BaseException:
            raw = None  # Retained tracebacks must not keep an undisclosed image.
            raise

    def _prepare(self):
        document = self._document
        if (document["project_id"] != self.snapshot.project_id
                or document["source_digest"] != self._catalog.source_digest
                or document["graph"]["raw_sha256"] != self._catalog.graph_hash):
            raise _corrupt("Catalog content binding does not match manifest")
        entries = document["source"]["entries"]
        if (len(entries) > self._limits.max_source_entries
                or any(entry["size_bytes"] > 64 * 1024**2 for entry in entries)
                or sum(entry["size_bytes"] for entry in entries) > 1024**3
                or any(entry["size_bytes"] > _MAX_DERIVED for entry in document["derived_inputs"])):
            raise _limit()
        if self._operation_budget is not None:
            self._operation_budget.charge_entries(len(entries))
        # The optional Rust table can own the exact names and the first
        # stamps together. Older modules use the original two Python sets.
        register = getattr(self._stamps, "expect_file", None)
        self._expected = set() if register is None else None

        def paths():
            yield "manifest.json"
            yield "graph.sqlite3"
            for entry in document["derived_inputs"]:
                yield entry["relative_path"]
            for entry in entries:
                yield "sources/" + entry["layer_id"] + "/" + entry["relative_path"]

        self._required_dirs = set()
        for path in paths():
            parts = PurePosixPath(path).parts
            if len(parts) > self._limits.max_relative_components:
                raise _limit()
            if register is None:
                self._expected.add(path)
            elif not register(path):
                raise _corrupt("Generation inventory registration failed")
            self._required_dirs.update("/".join(parts[:index]) for index in range(1, len(parts)))
        self._file_count = len(self._expected) if register is None else self._stamps.file_count()
        # Published manifests list files, not these potentially empty directories.
        self._allowed_dirs = self._required_dirs | {"sources", "inputs", "build-work"}
        self._allowed_dirs.update("sources/" + layer["layer_id"] for layer in document["source"]["layers"])
        self._entries = tuple(SourceEntry(SourceRef(self.snapshot, entry["layer_id"],
            entry["relative_path"], entry["raw_sha256"]), entry["size_bytes"], entry["encoding"]) for entry in entries)
        self._index = {(entry.ref.layer_id, entry.ref.relative_path): entry for entry in self._entries}
        # The typed entries now own the references. Keep the complete verified
        # bytes for the graph and manifest_bytes().
        del document["source"]["entries"]

    def _inventory(self, *, entering):
        if self._operation_budget is None:
            return self._inventory_impl(entering=entering)
        # names() eagerly collects/sorts. Reserve its complete conservative pass
        # before the first scandir, including one unlisted-item refusal sentinel.
        slots = min(self._limits.max_inventory_items, self._file_count + len(self._allowed_dirs) + 1)
        self._operation_budget.charge_inventory(slots + 1)
        with self._operation_budget.reserve_images((slots + 1) * 1280):
            return self._inventory_impl(entering=entering, maximum=slots)

    def _inventory_impl(self, *, entering, maximum=None):
        visit = self._stamps.visit_file if self._expected is None else None
        if visit is not None and not self._stamps.begin_files():
            raise _corrupt("Generation inventory already active or incomplete")
        found = set() if visit is None else None
        directories, count = {""}, 0
        pending = [""]
        while pending:
            self._checkpoint()
            relative = pending.pop()
            directory = self._directories[relative]
            directory.verify()
            current = retained._stamp(os.fstat(directory._fd))
            if not self._unchanged(relative, current):
                raise _corrupt("Generation directory changed during session")
            remaining = (self._limits.max_inventory_items if maximum is None else maximum) - count
            names_limit = remaining + 1 if maximum is None else remaining
            for name in directory.names(maximum=min(retained.MAX_ENTRIES, names_limit)):
                self._deadline_check()
                count += 1
                if count > (self._limits.max_inventory_items if maximum is None else maximum):
                    raise _limit()
                child = relative + "/" + name if relative else name
                try:
                    depth = self._path_depth(child) if self._path_depth is not None else None
                except UnicodeEncodeError:
                    # scandir on POSIX can return a surrogate-escaped name.
                    # Keep the original order of the depth and inventory checks.
                    depth = None
                if depth is None:
                    depth = len(PurePosixPath(child).parts)
                if depth > self._limits.max_relative_components:
                    raise _limit()
                info = directory.stat(name)
                stamp = retained._stamp(info)
                # A native True covers only this visit and stamp. The host
                # still checks file type, link count and all directory rules.
                observed = visit(child, stamp) if visit is not None else None
                if observed is False:
                    raise _corrupt("Generation object changed during session")
                if observed is True or (visit is None and child in self._expected):
                    if not stat.S_ISREG(info.st_mode) or info.st_nlink != 1:
                        raise _corrupt("Generation leaf must be a single-link regular file")
                    if found is not None:
                        found.add(child)
                elif child in self._allowed_dirs and stat.S_ISDIR(info.st_mode):
                    directories.add(child)
                    if child not in self._directories:
                        if not entering:
                            raise _corrupt("Generation directory inventory changed")
                        self._check_descriptors(extra=1)
                        if self._operation_budget is not None:
                            self._budget_leases.append(self._operation_budget.reserve_descriptors(1))
                        cap = self._stack.enter_context(directory.child(name, private=True))
                        self._descriptor_caps.append(cap)
                        self._directories[child] = cap
                    if retained._stamp(os.fstat(self._directories[child]._fd)) != stamp:
                        raise _corrupt("Generation directory changed during inventory")
                    pending.append(child)
                else:
                    raise _corrupt("Generation contains an unlisted or unsafe object")
                if observed is None and not self._unchanged(child, stamp):
                    raise _corrupt("Generation object changed during session")
        complete = self._stamps.finish_files() if visit is not None else found == self._expected
        if not complete or not self._required_dirs <= directories:
            raise _corrupt("Generation inventory does not match manifest")
        # The exact file set is already checked against the manifest on every
        # pass. Only optional directories need a separate baseline.
        if self._inventory_dirs is not None and directories != self._inventory_dirs:
            raise _corrupt("Generation inventory changed during session")
        self._inventory_dirs = directories

    def _check_descriptors(self, *, extra):
        # Root's absolute ancestor chain, generations/selected, held descendants,
        # plus one transient leaf. Charge before the descriptor is opened.
        if self._base_descriptors + max(0, len(self._directories) - 1) + extra + 1 > self._limits.max_retained_descriptors:
            raise _limit()

    def __enter__(self):
        if self._phase != "new":
            raise _invalid()
        self._owner, self._phase, self._busy = (os.getpid(), get_ident()), "entering", True
        self._deadline = monotonic() + self._limits.deadline_seconds
        graph = None
        try:
            if sys.platform not in {"linux", "darwin"}:
                raise CoreError("CAPTURE_PLATFORM_UNSUPPORTED", "No POSIX generation session")
            root_path = self._state.path.parent
            self._base_descriptors = len(root_path.parts) + 2
            if self._operation_budget is not None:
                self._operation_budget.owner_opened(self)
                self._budget_registered = True
                # Ancestor/selected directories, one leaf/scandir transient and
                # conservative SQLite state db/WAL/SHM authorization allowance.
                self._budget_leases.append(self._operation_budget.reserve_descriptors(self._base_descriptors + 5))
            self._catalog = self._checkpoint()
            # Only a fully decoded row from this session can serve as its reference.
            self._same_catalog = getattr(self._checkpoints, "same_catalog", None)
            self._check_descriptors(extra=0)
            self._stack = ExitStack()
            self._retained_open_started = True
            bind = getattr(self._checkpoints, "bind_snapshot_directory", None)
            if bind is None:
                bind = getattr(self._checkpoints, "bind_directory", None)
            root = self._stack.enter_context(retained.open_directory(
                root_path, private=True, bind_directory=bind,
            ))
            self._descriptor_caps.append(root)
            generations = self._stack.enter_context(root.child("generations", private=True))
            self._descriptor_caps.append(generations)
            selected = self._catalog.generation_relpath.removeprefix("generations/")
            self._directories[""] = self._stack.enter_context(generations.child(selected, private=True))
            self._descriptor_caps.append(self._directories[""])
            if not self._unchanged("", retained._stamp(os.fstat(self._directories[""]._fd))):
                raise _corrupt("Generation directory changed during session")
            self._manifest = self._copy("manifest.json", self._limits.max_manifest_bytes,
                                        digest=self.snapshot.manifest_hash)
            if self._operation_budget is not None:
                # Covers eager canonical JSON validation plus SourceEntry/path/
                # index construction, before parse_manifest allocates any of it.
                self._budget_leases.append(self._operation_budget.reserve_images(256 * len(self._manifest) + 131072))
            self._document = parse_manifest(self._manifest)
            self._prepare()
            self._inventory(entering=True)
            graph_size = self._directories[""].stat("graph.sqlite3").st_size
            if graph_size > self._graph_limits.max_graph_bytes or 2 * graph_size > self._graph_limits.image_buffer_budget:
                raise _limit()
            source_size = sum(entry.size_bytes for entry in self._entries)
            derived = self._document["derived_inputs"]
            if self._used + source_size + sum(entry["size_bytes"] for entry in derived) + graph_size > self._limits.copied_byte_budget:
                raise _limit()
            held = len(self._manifest) + source_size
            self._reserve_resident(held + max(2 * graph_size, max((entry["size_bytes"] + 1 for entry in derived), default=0)))
            for entry in self._entries:
                relative = "sources/" + entry.ref.layer_id + "/" + entry.ref.relative_path
                keep = self._retain_source is None or self._retain_source(
                    entry.ref.layer_id, entry.ref.relative_path, entry.ref.raw_sha256)
                raw = self._copy(relative, entry.size_bytes, exact=entry.size_bytes, digest=entry.ref.raw_sha256)
                try:
                    if keep:
                        self._buffers[entry.ref] = raw
                        self._source_bytes += entry.size_bytes
                finally:
                    del raw
            for entry in derived:
                self._copy(entry["relative_path"], entry["size_bytes"], exact=entry["size_bytes"], digest=entry["raw_sha256"])
            graph = self._copy("graph.sqlite3", self._graph_limits.max_graph_bytes, digest=self._catalog.graph_hash)
            options = ({} if self._operation_budget is None else
                       {"operation_budget": self._operation_budget})
            self._graph_context = open_verified_graph(self._factory, graph_bytes=graph,
                manifest_bytes=self._manifest, snapshot=self.snapshot,
                authorize_read=self._checkpoint, limits=self._graph_limits, **options)
            self._reader = self._graph_context.__enter__()
            del graph
            self._inventory(entering=False)
            self._checkpoint()
            self._phase = "active"
            return self
        except BaseException:
            self._cleanup(sys.exc_info())
            raise
        finally:
            graph = None
            self._busy = False

    def _call(self, operation):
        self._owner_check()
        if self._phase != "active" or self._busy:
            raise _invalid()
        self._busy = True
        result = None
        try:
            self._checkpoint()
            result = operation()
            self._checkpoint()
            return result
        except BaseException:
            result = None
            self._cleanup(sys.exc_info())
            raise
        finally:
            self._busy = False

    def checkpoint(self):
        return self._call(lambda: None)

    def entries(self):
        return self._call(lambda: self._entries)

    def layer_roots(self):
        """Expose the same verified manifest projection as SnapshotReadSession."""
        return self._call(lambda: {
            layer["layer_id"]: layer["root_relative_path"]
            for layer in self._document["source"]["layers"]
        })

    def retained_layers(self):
        return self._call(lambda: _retained_layers(self._document))

    def manifest_bytes(self):
        return self._call(lambda: self._manifest)

    def _entry(self, ref):
        if type(ref) is not SourceRef or ref.snapshot != self.snapshot:
            raise CoreError("SOURCE_REF_MISMATCH", "Source belongs to another snapshot")
        entry = self._index.get((ref.layer_id, ref.relative_path))
        if entry is None:
            raise CoreError("SOURCE_NOT_FOUND", "Source is absent from selected snapshot")
        if ref != entry.ref:
            raise CoreError("SOURCE_REF_MISMATCH", "Exact retained source reference required")
        return entry

    def read_source(self, ref):
        def read():
            key = self._entry(ref).ref
            if key not in self._buffers:
                raise _invalid()
            return self._buffers[key]
        return self._call(read)

    def resolve_module(self, ref):
        def query():
            entry = self._entry(ref)
            return self._reader.resolve_module(entry.ref.layer_id + "/" + entry.ref.relative_path)
        return self._call(query)

    def module_impact(self, ref, *, max_depth, max_edges):
        def query():
            entry = self._entry(ref)
            return self._reader.module_impact(entry.ref.layer_id + "/" + entry.ref.relative_path,
                max_depth=max_depth, max_edges=max_edges)
        return self._call(query)

    def _cleanup(self, exception):
        failure = None
        descriptors = ({fd for cap in self._descriptor_caps for fd, *_ in cap._chain}
                       if self._operation_budget is not None else set())
        context, self._graph_context = self._graph_context, None
        self._reader = None
        if context is not None:
            try:
                context.__exit__(*exception)
            except BaseException:
                failure = sys.exc_info()
        stack, self._stack = self._stack, None
        if stack is not None:
            try:
                stack.__exit__(*(exception if exception[0] is not None else failure or exception))
            except BaseException:
                failure = failure or sys.exc_info()
        if self._operation_budget is not None:
            # Retained cleanup preserves an existing body exception. Independently
            # observe native descriptor closure before refunding its reservations.
            for fd in descriptors:
                try:
                    os.fstat(fd)
                except OSError as exc:
                    if exc.errno == errno.EBADF:
                        continue
                try:
                    raise _corrupt("POSIX descriptor close was not acknowledged")
                except CoreError:
                    failure = failure or sys.exc_info()
            if self._retained_open_started and not descriptors:
                try:
                    raise _corrupt("POSIX initial descriptor close was not observable")
                except CoreError:
                    failure = failure or sys.exc_info()
        self._phase = "closed"
        self._directories.clear()
        self._descriptor_caps.clear()
        self._stamps.clear()
        self._observe = self._inventory_dirs = None
        self._expected = self._required_dirs = self._allowed_dirs = None
        self._file_count = 0
        self._buffers.clear()
        self._retain_source = None
        self._source_bytes = 0
        self._manifest = self._document = self._authorize_read = None
        self._factory = self._state = self._principal = self._checkpoints = self._same_catalog = None
        self._entries, self._index = (), {}
        # A failed native close is not an acknowledgement of zero resources.
        # Keep reservations outstanding on that failed operation; preserve its
        # first cause and make any attempted successful budget.close refuse.
        if failure is None and self._operation_budget is not None:
            for lease in reversed(self._budget_leases):
                lease.close()
            self._budget_leases.clear()
            if self._budget_registered:
                self._operation_budget.owner_closed(self)
                self._budget_registered = False
        if failure is not None and exception[0] is None:
            raise failure[1].with_traceback(failure[2])

    def __exit__(self, kind, value, traceback):
        self._owner_check()  # Before advancing any private generator or SQLite call.
        if self._busy or self._phase not in {"active", "closed"}:
            raise _invalid()
        if self._phase == "closed":
            return False
        self._busy = True
        try:
            if kind is None:
                try:
                    self._inventory(entering=False)
                    self._checkpoint()
                    summary = {**asdict(self.snapshot), "source_digest": self._catalog.source_digest,
                        "graph_hash": self._catalog.graph_hash, "verified_source_files": len(self._entries),
                        "verified_derived_files": len(self._document["derived_inputs"]),
                        "verified_total_bytes": self._used, "resident_image_accounting": self._resident_peak,
                        "inventory_checks": "entry_postcopy_exit", "expected_bytes_protected": "private_verified_copies",
                        "temporal_atomicity": "not_proven"}
                except BaseException:
                    self._cleanup(sys.exc_info())
                    raise
            self._cleanup((kind, value, traceback))
            if kind is None:
                self._deadline_check()
                self._summary = summary
            return False
        finally:
            self._busy = False

    @property
    def validation_summary(self):
        self._owner_check()
        if self._summary is None or self._busy:
            raise _invalid()
        return dict(self._summary)
