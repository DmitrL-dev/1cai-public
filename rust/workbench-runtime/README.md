# Rust workbench runtime

Development code. The Rust library scans UTF-8 BSL, binds static calls with
[workbench-index](../workbench-index/README.md) and joins literal Designer
events from Core to declarations. For EDT object forms the verified
`Form.form` is read on expansion. A bounded Rust XML reader accepts the
`http://g5.1c.ru/v8/dt/form` root and direct event/name pairs in handlers.
The name selects the sibling Module.bsl declaration. The reader rejects DTD,
invalid pairs, cross-layer references and files over 1 MiB. It reports
truncation after 200 distinct handler names. See the [EDT source fixture](https://github.com/1C-Company/v8-code-style/tree/30b346d367df6718a27e8aac06c5edc38f4b862a/tests/com.e1c.v8codestyle.bsl.itests/workspace/EventHandlerBooleanParam/src/Catalogs/Products/Forms/ItemForm).
The runtime uses one-based Unicode coordinates for
graph facts and zero-based editor rows. The [native Core snapshot index](SEMANTIC.md)
persists declarations, call sites, dynamic observations and form handlers.
Preprocessing, runtime dispatch and type inference remain outside the lexical model.
Rust recognizes Async and
Асинх declarations, including their call sites. The original Go lexical
scanner skips these declarations. Compare asynchronous routines separately
when using that older scanner as a reference. Ambiguous names never choose
a target. The installed Core remains responsible for access, capture and its
persistent SQLite graph.

## Unsaved common modules

[Buffers](src/buffers.rs) owns one in-memory index for a fixed snapshot.
Open an existing module with its current revision, relative path, version,
digest and UTF-8 text. Each successful change returns a new handle. Other
open documents keep their handles. Every query still needs the latest
index revision, even when the bytes match.

The native [document session](src/semantic/documents.rs) holds one admitted
project and snapshot. For `discard`, supply a callback that reads the exact
module again with `source-read --base64` under the current user's grant.
A stale document handle fails before any read. The response must match the
full source reference, length, encoding, digest and bytes. A bad response
or cancellation keeps the open edits. An access denial retires the session,
even if cancellation arrives at the same time. On a snapshot change, call
`retire`. A later grant requires a new session. The host controls permissions.

[Retained source checks](examples/paired_sources/access/documents.rs) exercise
the installed Linux reader under revocation, re-grant and a snapshot switch.
[Unit cases](tests/retained_documents.rs) cover a stale handle and invalid
responses with a second edited module still open.

The [two-module check](../../docs/product/WORKBENCH.md#закрытие-одного-модуля)
runs `bsl_symbols JAVA JAR EMPTY_WORK_PATH --closed` with synthetic files.
It records links queried from an open document after its peer closes.
Only the runner creates or reads the files. Wiring the editor to this API
and validating it in an installed extension remain separate tasks.

## Comparing a draft with a new head

The optional exports `reserve_update` and `preview_bsl_update` accept a
header and three adjacent byte slices. Rust checks the reference, draft,
head, descriptor bindings, exact content and lexical boundaries. The
[saved draft contract](../../docs/product/BSL-THREE-WAY.md#saved-draft-preview)
describes the inputs, limits, conflict report and replayable diff.
The editor command requires the descriptor profile. Existing index clients
still have the original 2 MiB reservation limit.

For [explicit decisions](../../docs/product/BSL-THREE-WAY.md#explicit-conflict-decisions),
`reserve_resolution` reserves space for the header, decision JSON and the
same three inputs in that order. `resolve_bsl_update(offset, decisions_len)`
uses the header length as the offset. Both lengths are in bytes. The new
exports are optional. Replaying a selection requires a fresh read by the
caller and a matching conflict plan rebuilt in Rust.

Run `cargo +1.92.0 test --locked --manifest-path rust/workbench-runtime/Cargo.toml --test bsl_update`
from the repository root. For an offline [benchmark](examples/block_preview.rs)
build `--release --example block_preview` with the same manifest. Run
`block_preview fixture NEW_DIRECTORY` once and `block_preview measure NEW_DIRECTORY`
in fresh processes. `block_preview corpus DATA` separately counts modules
whose body layout is recognized, including those with only one method.
Only synthetic inputs have fixtures for all three revisions.

Use `block_preview conflict-fixture NEW_DIRECTORY` followed by
`block_preview resolve NEW_DIRECTORY` to check a choice affecting one body
while preserving a separate incoming change. The [Node driver](../../scripts/verification/benchmark_bsl_resolution.cjs)
takes the directory containing `lib/` and `workbench.wasm`, this fixture
directory and either `conflict` or `resolve`.

The [paired CLI verifier](examples/paired_sources/preview.rs) uses the same
inputs and validates every returned identity, digest, saved revision and
head. On Linux, `paired_sources --preview-installed PYTHON MODULE MODULE_SHA256 NEW_DIR SCANNER SCANNER_SHA256`
requires an isolated installed Core and the verified owned scanner.
Use absolute paths. The [fixture](examples/paired_sources/capture.rs) creates
a private project, performs two actual captures and retains one draft.
It moves the generated source tree and its scanner copy before measuring.
Only the read processes are timed. The verifier recomputes the candidate
outside the timer. Each sample sums elapsed time and takes the maximum RSS
of the sequential processes.

## Comparing a saved revision

The optional WASM export `compare_revision` accepts two adjacent frames.
The first is the freshly authorized selection (32 KiB maximum). The second
is either empty or the original UTF-8 bytes of the pinned
[observations file](tests/fixtures/revision-observations.json) (64 KiB maximum).
The companion loads these bytes once per activation. The caller supplies
the expected database ID independently. A missing observation yields
`unobserved`. An unconfirmed save or a dirty editor disqualifies the overall
match even if the receipts for the saved version agree.

[Rust](src/revision.rs) checks the Core receipt identifiers against compact,
sorted UTF-8 JSON and compares the actual project, snapshot, layer, path
and saved bytes with the observation. In a legacy profile the object UUID
and source format come only from that observation. With `semantic.module_identity`
enabled, the selection also has to carry [independent descriptor evidence](../semantic-core/README.md#объект-модуля)
from the selected Core snapshot. For a form module the subject is the
form itself and the containing object is reported separately. The WASM
checks the original module reference, descriptor paths, types and names.
A different UUID or source format invalidates alignment with a build or
readback. A malformed or mismatched source binding rejects the comparison.
The command cannot verify live provenance.
`live_verified` is always false. There is no execution or retry.
Run `cargo test --locked --test revision`, then run
`tests/unit/test_workbench_state.py` from the root for Core interoperability.
Set `RENTGEN_TEST_WORKBENCH_WASM` to the built binary when running
`node --test integrations/vscode-rentgen/test/revision.test.cjs`.

### Binding one saved module

An extension can check `revision_receipt_schema() == 2`. A schema 1
observation still supports snapshots. It cannot distinguish an unchanged
snapshot from a draft or two saves of identical text. For a draft a previously
matching legacy receipt now yields `stale` with `draft_binding_missing`.
With an old runtime the adapter refuses to report such a match.

For a [schema 2 observation](tests/fixtures/revision-bound-draft.json),
the build artifact also has schema 2. It contains `module_input_id` before
computing `artifact_id` and `transition_id`. The apply record retains schema
1 and cites that exact artifact. All IDs below are lowercase SHA-256 of
compact UTF-8 JSON with recursively sorted keys. Preserve original hashes,
letter case and Unicode. The type of each value is part of the input.

* Snapshot input keys are `schema` (integer 1), `kind` (`rentgen.snapshot-module`)
  and `identity` (the complete typed binding, including `owner` or explicit null).
  A supplied `snapshot_input_id` must agree with the recomputed ID.
* Draft input keys are `schema` (integer 1), `kind` (`rentgen.draft-module`),
  `snapshot_input_id`, `proposal_content_id` and `draft`. The last object holds
  `draft_id`, integer `revision`, `operation_id` and `sha256` of the replacement.
  The CLI verifies the saved proposal. The adapter checks the exact receipt
  and replacement before invoking WASM.

An absent binding or missing proposal proof cannot confirm a schema 2 draft.
The comparison reports `receipt_binding` independently of editor state,
check status, the expected database and readback. An ID covers one module.
It does not authenticate the producer or describe other build inputs.
The [test fixture](tests/fixtures/revision-bound-draft.json) is synthetic.
The earlier Python producer continues emitting schema 1.

### Binding the retained source set

`retained_source_set_schema() == 1` enables an additive `source_set` on a
selection. The module ABI remains 2. The [Core reader](src/semantic/identity.rs)
computes `other_sha256` over the following byte stream in a single traversal.
A field is its byte length as little-endian u32 followed by the original
UTF-8 bytes. No character folding, BOM stripping or path substitution is used.

1. Literal ASCII `rentgen.retained-sources-v1`, a zero byte and the number
   of layers as little-endian u32.
2. Two fields per layer, ID and source format, in manifest order.
3. Every retained entry except the selected slot in ascending byte order
   of its full logical path. Append a field containing `layer/path`, the
   size as little-endian u64 and 32 raw SHA-256 bytes from the inventory.
   Sorting path components independently can produce a different order.

`source_set_id` uses the same sorted JSON convention as the module ID.
The keys are `schema` (1), `scope` (`retained-sources-v1`), `layers`, `files`
(including the selected module), `other_bytes`, `other_sha256` and
`snapshot_input_id`. `build_inputs_id` binds `schema` (1), `kind`
(`rentgen.build-inputs`), `source_set_id` and the **saved** `module_input_id`.
An exact draft replaces only the selected slot. The reported IDs do not
include the editor buffer or the database. They cover the retained inventory
only. Ordinary identity queries use the digests recorded for peer files.
They do not establish that a compiler consumed these inputs.

With schema 3 on the observation and artifact, include both `module_input_id`
and `build_inputs_id` before computing the artifact and transition IDs.
The application still references that artifact using schema 1. A missing
or changed set prevents confirmation. Older receipts can still match in
their original scope with `build_inputs_binding: "not_recorded"` when the
reader supplies the additional information.

`compare_retained_inputs(offset)` accepts two adjacent JSON frames of up
to 32 KiB each. The selection uses the existing revision schema. The second
frame contains `head`, `source_ref`, `identity`, `snapshot_input_id` and
`source_set`. The [Rust comparator](src/revision/retained.rs) requires
the same project, layer and path. It reports equality of saved bytes,
UUIDs, descriptors and other files separately. Identical contents can have
different input IDs after a save or capture. `inputs_match` refers only
to saved inputs. Display `editor` and `save_unresolved` even for a match.
The result never grants write or execution authority.

### Verifying the retained bytes

The explicit [Core requests](../semantic-core/README.md#проверка-всех-сохранённых-файлов)
use a single authorized capture, bypass the UUID directory and compare
length and SHA-256 for every entry. `Capture::with_bytes` can borrow the
reader's immutable bytes. The default implementation works with existing
owned readers. The receipt is issued after exit and authorization checks.
It contains no source text and carries no rights to write or apply.

`verify_retained_inputs(offset)` reads a 32 KiB maximum JSON header
containing `selection` and `verification`. The remainder is the exact
snapshot module, followed only for a draft by the saved replacement
(up to 1 MiB per part). Use `reserve_update`. The split comes from
`verification.module_bytes`. Rust checks both digests and the full receipt
against the selected source set. `verification.bytes` counts original
bytes, `saved_bytes` substitutes the saved draft. Editor state does not
change either count. The client must read the authorized inputs afresh.
Passing a copied receipt to this pure function only checks consistency.

Run the `identity` example in `identity-verify` mode with the same arguments
as `identity-full` to include peer file reads. For the private macOS
comparison, use the existing `RENTGEN_SEMANTIC_MODULE` and
`RENTGEN_TEST_PAIRED_SOURCES` paths and set `RENTGEN_TEST_PRIOR_CORE` and
`RENTGEN_TEST_PRIOR_MODULE` to the checkout and library under comparison.
Run `python -m pytest -s tests/unit/test_semantic_core.py::test_internal_input_pairs`.
The baseline needs support for `source_set`. The fixture covers empty and
32 MiB binary entries. Each arm runs in a fresh process, with six pairs
in alternating order. The split arm sums elapsed time and uses the higher
of the two child RSS readings.

### Checking a retained compiler report

On native hosts `revision::compile::Check` takes a pinned catalogue and
canonical Core documents. It derives two sorted file inventories while
walking the catalogue. The candidate substitutes one saved BSL module.
The projection stays private until every retained byte has been checked
and the source reader has closed. The Windows adapter independently checks
the retained trees, compiler logs and both module roundtrips. Core rereads
the records and checks access before returning the reduced result.

The [CLI contract](../../docs/product/PROPOSAL-PLATFORM-CHECK.md#сверка-файлов-и-отчёта)
supports historical content-only `native-compile-v1` records.
For `native-compile-v2`, `revision::compile::bind_launch` and the WASM
`bind_compile` command compute the same digest over the project, run,
source, proposal, draft, revision, save operation and executable hash.
Both the request and the report must match that digest. An explicit
save operation forbids a fallback to v1. Identical text can belong
to distinct saves. Build, runtime and application remain unobserved.

### An installed draft in an owned executable

The Linux 3.11 job runs [the saved module experiment](../../scripts/verification/expense_saved_build.py)
on a push to `main`. The `paired_sources --saved-expense` mode uses
a fresh installed wheel and a four-file fixture. The owner declaration
is synthetic. The form XML and BSL come from the teaching application.
The reader captures one snapshot, saves two equal revisions, detaches
the source and scanner and reads both revisions by number. For each
input, `module-source --verify-inputs` and `revision::verify_inputs`
check the module and all three peers. Keep the private directory and
helper output off the artifact list.

The driver reconstructs the input IDs independently and places only
the selected bytes in an isolated copy of the Cargo inputs. The last
good build changes only the build binding. It must reject the first
save's ID at launch, on the source and on the model acknowledgement.
The [DAP check](../../docs/product/BREAKPOINTS.md#от-сохранения-до-стека) also
compares two stack frames and the first stock balance. A fourth build
intentionally pairs the edited module with the original hash. Its DAP
process must fail before handling requests. The result is limited to
these Rust debug binaries. It cannot qualify a native compiler or update
the status of an external database.

The [Linux 3.11 run on `ed3e296`](../../docs/product/evidence/saved-expense-ed3e296.json)
recorded three distinct executable and transcript hashes. Both edits changed
the balance from 107500 to 107498 thousandths. The two saved modules have
the same SHA-256. Each adapter rejected the other save's ID. The fourth
process returned 2 with empty stdout.

With `--compare-editor` the Linux 3.11 job also installs the two
saved builds in a private VSCodium extension. They share a module hash
and use different build input IDs. The [editor check](../../docs/product/BREAKPOINTS.md#два-сохранения-в-одном-окне)
expects the ID on the initial source model, both stack frames and the
editor's breakpoint request. It exercises the sixth command in each session.
The two binaries and the private VSIX stay in the runner's temporary area.
The installed check is pending.

## Replaying a recorded debug session

[Rust replay](src/revision/breakpoint.rs) binds the exact saved module and
its peer inputs to a schema 3 build and a confirmed apply receipt. Matching
these records cannot establish that a particular process is running. A separate
target identifies the selected session, connection and process instance.
The [wire format and native checks](../../docs/product/BREAKPOINTS.md) distinguish
requested and mapped locations. A new save can invalidate a mapping without
changing the text. A delayed reply cannot revive a revoked point.

For WASM, call `reserve_update` with the total byte length. Pass the header,
unmodified receipt and event frames, then the source bytes in the layout of
`verify_retained_inputs`. `compare_breakpoints(header_len, receipts_len, trace_len)`
returns a read-only summary. Prior exports and the legacy receipt ABI stay
unchanged. Run `cargo test --locked --test breakpoint --test revision` and
`cargo test --locked --lib positions_count_utf16`. The installed Windows
and Linux probes replay synthetic events over the draft independently read
from Core. Neither the compiler nor a real adapter is invoked by this probe.

## Durable navigation

`workbench_storage` encodes and validates a bounded selection record for
the optional `durable-v1` mode. The adapter supplies a workspace hash,
handles private file I/O and synchronizes each replacement before rename.
The [Rust codec](src/persistence.rs) accepts only the schema 1 profile binding,
snapshot, query and selection. It checks that a source belongs to that
snapshot. A historical draft retains its own identity and revision.
A checksum covers the workspace and complete canonical state. A reset
writes a tombstone to prevent restoring a stale host memento. The checksum
detects accidental changes and grants no access.

`workbench_version` binds each window to the last observed bytes, file ID,
modification time, size and workspace, including a missing record. The host
presents the previous version for both save and reset. It checks the actual
file while holding an exclusive nonempty publication directory. Renaming the
uniquely named proposal into place consumes the claim. The host can remove
only an empty directory or its own file. An explicit reload after contention
can quarantine the observed unfinished proposal. A delayed owner then loses
its rename. Reopening a selected document does not write the record again.

The on-disk schema remains unchanged. An older pinned runtime uses the host's
byte and file identity check. Concurrent protection requires the updated host
adapter in every writer. Network filesystems and power loss remain unqualified.

Run `cargo test --locked --test persistence` and the WASM tests above.
The Windows [comparison](../../scripts/verification/editor_workbench/compare.ps1)
retains the previous host-storage trials including the delayed control.
Two additional trials require immediate reopen with fresh editor processes.
The [two-window trial](examples/window_trial.rs) reuses these installed
profiles, requires a stale save and reset to fail, verifies a dirty document
across reload and checks the published source in a fresh process.

An old active editor can outlive the reply to `showTextDocument`.
`workbench_wait_for_focus` allows one extra observation only on initial
restore when the host returned the requested model, the tab is selected
and visible, the previous editor is still clean and unchanged, and no
focus events intervened. It cannot issue another show. Only the actual
active document with the same live handle can confirm success. A failed
trial reports fixed categories without document text, paths or tab titles.

## Interrupted checks

`run_operation` receives a bounded command plus the synchronized bytes of
the original request. [Rust](src/operation.rs) binds each local interruption
to the run ID, kind and SHA-256 of that request. It refuses a cancellation
before dispatch if a backend request or terminal result is present. Once
dispatch was attempted, recovery remains unknown until the host supplies
a checked result. No path permits a retry or authorizes execution.
The checksum detects accidental damage. A writer with control over the
local profile can also replace the checksum.

Run `cargo test --locked --test operation`. With `RENTGEN_TEST_WORKBENCH_WASM`
set to the exact binary, run
`node --test integrations/vscode-rentgen/test/run-lifecycle.test.cjs`.
The tests cover the local journal and binding to recorded inputs. Exercise
actual platform compilation and YAxUnit separately in a licensed environment.

## Updating a working copy

Use a fresh Runtime scope for each project, working copy, source format and
analyzer version. Supply an admitted change set against the exact Revision.
Pass the full layer/path and the SHA-256 of the original bytes. Supply text
for a new digest, omit text for a confirmed unchanged digest, and omit
content for a deletion. Moves are deletion and addition in the same batch.
Omitted paths are unchanged. Failures leave the previous revision readable.
The caller must supply the complete delta. There is no filesystem watcher.
A checkpoint can cancel between modules and during graph binding.

In the editor each open goes through Core source-read. The profile opts in
to WebAssembly. Core supplies metadata-object references, including the event
list. For a new handle the decoder hands the original UTF-8 buffer and its
computed SHA-256 to the pinned WASM module before document normalization.
A single-use handle is valid only inside that synchronous callback. The digest
does not come from request JSON. Rust compares it to the selected reference.
The string ABI still hashes unverified bytes in Rust. For local editor lookups
Rust reads declaration lines, tracks comments, quotes and parameter lists,
and falls back to the full lexer on split names, nested or incomplete
signatures, or input of at least 1,000,000 bytes. The installed build uses
WebAssembly SIMD for line boundaries and UTF-8 validation. A scalar build
remains available without the SIMD flag. Editor lookups omit export flags,
call sites and graph binding.
The complete graph is available via Runtime::apply for analysis and updates.
The Rust session holds a bounded active index and the preceding snapshot of
the same project. A fresh authorized reference for the same normalized path
and exact digest can reuse facts. Owner, form and event bindings are checked again.
A frozen tree handle can reuse a reply until the selection changes. No
source text, snapshot index or permission is persisted by the editor WASM session.
The editor indexes opened event modules on demand. The offline project
benchmark indexes all BSL modules. The two measurements have different scope.

## Reproduce

From the repository root, use the test dependencies and the pinned toolchains
from CI. The Go scanner and fixture are independent reference paths.

~~~sh
export CARGO_TARGET_DIR="$(mktemp -d)"
manifest=rust/workbench-runtime/Cargo.toml
go -C go build -o "$CARGO_TARGET_DIR/bsl-scan" ./cmd/bsl-scan
cargo +1.92.0 test --locked --all-targets --manifest-path "$manifest"
cargo +1.92.0 build --locked --release --examples --manifest-path "$manifest"
cargo +1.92.0 build --locked --release --example fixture --manifest-path rust/workbench-index/Cargo.toml
examples="$CARGO_TARGET_DIR/release/examples"
python rust/workbench-index/verify.py "$CARGO_TARGET_DIR/bsl-scan" "$examples/fixture" "$examples/oracle"
rustup target add --toolchain 1.92.0 wasm32-unknown-unknown
cargo +1.92.0 fetch --locked --target wasm32-unknown-unknown --manifest-path "$manifest"
"$examples/reproduce_wasm" build "$(git rev-parse HEAD)" "$CARGO_TARGET_DIR/rebuilt-wasm"
node scripts/verification/benchmark_rust_editor.cjs "$CARGO_TARGET_DIR/rebuilt-wasm/rentgen_workbench_runtime.wasm"
~~~

Run the builder from the checkout root. It checks the pinned commit, file
set and bytes against Git, including the build recipe. For experiments
with uncommitted inputs use `local` in place of the commit. The resulting
`source_commit` is null and cannot qualify an editor. Use a fresh output
directory for each attempt.

Each invocation stages the two library crates and runtime lockfile in two
private Cargo workspaces, one with a space in the path. It runs Rust 1.92.0
offline with SIMD128, thin LTO, one codegen unit, a remapped Cargo home
and separate empty targets. A shared workspace layout stabilizes the path
dependency's crate identity. Different output bytes or embedded build paths
fail the check. `wasm-build.json` records the input digest, host, compiler
commit, build times and module hashes. This measures reproducibility on one
host with its existing toolchain and registry. It does not establish that
different host toolchains, native modules or distribution archives match.

The editor benchmark alternates 32 measured batches of 48 handlers after one
warm-up. Compare `verified_full` with `js_full` for lookup alone and
`verified_decode` with `js_decode` for validation plus lookup. The
`rust_full` control uses the older string transport. Compilation, IPC and
rendering are excluded. No elapsed time threshold is used in CI.

For an offline load test use a trusted extracted Designer tree under
<code>$DATA/base/</code> with module files, Form.xml and owner descriptors.
The reference dataset is [BlizD/Tasks, src/cf](https://github.com/BlizD/Tasks/tree/8c2a054484eb243989825f74d56b6855c3618dfb/src/cf).
Run <code>"$examples/project" "$DATA"</code>. The example reads local files,
counts XML events, chooses the common module with the most incoming bound
cross-module calls, and alternates a one-line edit and restoration in memory.
Before timing edits it compares local names, rows and duplicate markers
with the complete graph in every module. It also groups unresolved event
names by textual evidence. A comment or a substring is never a target.
Eight paired samples alternate execution order. Timings include hashing,
scanning and binding. File loading, XML projection, index destruction and
the comparison of every module and binding are outside the timed updates.
RSS for the process includes both indices and the input. This is a source
benchmark. It does not run the native platform or raise installed product limits.
