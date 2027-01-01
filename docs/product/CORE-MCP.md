# Local project MCP over stdio

This is a separate, local-only server for the published snapshot core. It uses
the official Python MCP SDK 1.30.0. It does not mount the legacy MCP application,
HTTP routes, portal handlers or a live platform proxy.

Run it in the supported Windows Python 3.11 environment with the MCP dependency
installed and a registry created through the local CLI:

```powershell
python -m rentgen_core.stdio_mcp --registry C:\Rentgen\registry.sqlite3 --scanner C:\Rentgen\bsl-scan.exe
```

The console callable is `rentgen_core.stdio_mcp:main`. Packaging/optional-extra
installation is maintained separately by the product packaging profile. This
module never downloads a scanner or discovers an executable through PATH.
`--scanner` can be omitted for reads and replay of a committed operation. A new
capture without a configured scanner returns `GRAPH_ADAPTER_UNAVAILABLE`.

On Windows, the server authenticates its **process token SID** once at startup.
The experimental Linux subset instead uses the explicit local-account
profile described in [PORTABLE-CORE.md](PORTABLE-CORE.md).
Registry and scanner paths are trusted process arguments. Tool arguments cannot
set actor, permissions, source root, registry, executable, environment or an
output file. Project memberships are checked again on each operation. This local OS
adapter must not be reused as end-user authentication for an HTTP service.

The bounded Linux/amd64 capture/read route was qualified at
[PR #102, HEAD `366db69`](evidence/development-ci-366db69-20261016.json): actual Linux,
installed CLI and separate source SDK MCP tests. It is absent from published
dev19; it does not qualify the separate exact-source offline installed SDK receipt below.
Main `2e2dd4f` has the same tree; its fresh push CI is a separate qualification.
For a new capture, trusted startup must provide both an
absolute static CGO-disabled Go scanner and its trusted lowercase SHA-256:

```sh
python -m rentgen_core.stdio_mcp --registry /absolute/registry.sqlite3 \
  --identity-profile /absolute/identity.json \
  --scanner /absolute/bsl-scan-owned-linux --scanner-sha256 TRUSTED_SHA256
```

Replace the paths and digest with your reviewed installation inputs. Requests
cannot select or change the executable/hash. Reads and exact committed-operation
replay may omit both scanner options. The Linux source route admits only capture,
source-list/read and graph-resolve/impact in addition to the existing portable
state/history subset. Its defaults are 64 MiB total source, 16 MiB per file and
4096 source entries; metadata/draft writes, diff, native and live tools stay
closed. See [PORTABLE-CORE.md](PORTABLE-CORE.md) for the qualified source scope,
bounds and remaining gates.

For an offline Linux SDK installation there is a separate source/build contract:
[owned Linux kit](../../scripts/release/OWNED-LINUX-KIT.md), with
[29 locked original wheels](../../requirements/locks/LINUX-MCP-LOCK.md).
Its exact interpreter target is CPython 3.11.15 on GNU/Linux x86_64 with glibc ≥ 2.34
and kernel ≥ 5.9. The Windows MCP lock is not a Linux dependency profile; Python
3.12 source/CLI CI does not qualify SDK offline closure. The new verifier exercises
installed CLI and official-SDK stdio history/replay plus controlled pre-CAS
cancellation. Its actual result is determined by a separately verified
`acceptance.json` bound to the exact source and delivered bytes. PR #102 capture
CI and a successful exporter build do not provide that evidence.
[PR #103 c9](evidence/development-ci-c9cb31e-20261016.json) and independently
[fresh main 8e](evidence/development-ci-8e7346e-20261016.json) accepted their exact
synthetic installed CLI/SDK scenarios. Their observed CPython 3.11.15 / glibc 2.39 /
kernel 6.17 does not qualify the minimum platform or the later SNAP-DIFF extension.
The candidate leaves published dev19 / Companion 0.1.20 unchanged.

## Startup scope (dev6)

Trusted startup arguments can further restrict a connection:

```powershell
python -m rentgen_core.stdio_mcp --registry C:\Rentgen\registry.sqlite3 --project PROJECT_UUID --allow-tool rentgen_project_head --allow-tool rentgen_source_list
```

`--project` accepts one canonical UUID. Every structured project selector,
including nested SourceRef, proposal and expected head selectors, must match it.
There is no replacement of caller selectors or fallback to another project.
`--allow-tool` may repeat with distinct registered names; only these tools appear
in `tools/list` and execute. A known excluded tool returns `MCP_TOOL_FORBIDDEN`;
a different project returns `MCP_PROJECT_FORBIDDEN`. Checks precede dispatch and
registry/source access. Unknown names still return `UNKNOWN_TOOL`. Requests cannot
set or widen startup scope. Current membership/permission checks remain in force.

Without either option the published Windows dev19 server exposes all 33 registered tools.
Project-only startup exposes the 31 tools with explicit project selectors,
excluding `rentgen_project_list` and `rentgen_capabilities`. Explicitly combining
project scope with either registry-wide tool is a startup error. Tool-only scope may access the local principal's authorized projects.
Unknown/duplicate tool names, invalid/repeated project selectors and incompatible
combinations exit with code 2 before runtime initialization. Scope is immutable
for the connection; changing it requires restarting with trusted arguments.

This limits this MCP process, not other processes running as the same OS
account. It is separate from Cline's UI approval settings and from protected
output permission checks. State schema 4 is unchanged.

## Development capture checkpoints on Linux

For a dedicated Linux x64 development process, enable the Rust reader
only for creating a snapshot. The operator must supply both trusted hashes,
an absolute scanner path, an absolute module path and a single project.
The SDK client cannot select these values. This example allows the client
to read the current head and request publication.

~~~sh
python -I -B -X utf8 -m rentgen_core.stdio_mcp \
  --registry "$REGISTRY" --identity-profile "$PROFILE" --project "$PROJECT" \
  --allow-tool rentgen_project_head --allow-tool rentgen_capture \
  --scanner "$SCANNER" --scanner-sha256 "$SCANNER_SHA256" \
  --native-capture-checkpoints --semantic-module "$MODULE" --semantic-sha256 "$MODULE_SHA256"
~~~

`rentgen_capture` is required in this mode. `rentgen_project_head` is the
only optional tool. Other tools, `--semantic-cache` and `--native-snapshot-reads`
require a separate process. The operator still grants `analysis:run` through
project membership. [Each check reads the current state](../../rentgen_core/LINUX-CAPTURE-BACKEND.md#optional-rust-reader-for-linux-x64-development-captures)
before publication. Omit the new switch and module settings to use the
original capture backend. The offline kit omits the development module.

## Development snapshot reads on Linux

For a process dedicated to one project, the administrator can enable Rust
checkpoints for `rentgen_source_list`, `rentgen_source_read`,
`rentgen_draft_start`, `rentgen_draft_edit` and `rentgen_draft_save`.
Only explicitly allowed tools are exposed. For example, use a trusted Linux
profile with the [matching shared library](../../rust/semantic-core/README.md#чтение-исходника-и-сохранение-черновика-на-linux)
and its SHA-256 to serve a read-only client.

~~~sh
python -I -B -X utf8 -m rentgen_core.stdio_mcp \
  --registry "$REGISTRY" --identity-profile "$PROFILE" --project "$PROJECT" \
  --allow-tool rentgen_source_list --allow-tool rentgen_source_read \
  --native-snapshot-reads --semantic-module "$MODULE" --semantic-sha256 "$MODULE_SHA256"
~~~

The switch requires at least one of these five tools. The module path must
be absolute. Client arguments cannot supply the switch, path or hash.
These tools do not need a semantic cache. If the server also exposes index
queries or module sources, their cache requirements still apply.
Each session checks the selected snapshot and current permissions again
before returning data. Drafts retain their usual revision and operation IDs.
Omit the switch and the module settings for the original source-only mode.

With `Checkpoints.source_request`, a list or direct read verifies one complete
snapshot in a single session. The SDK worker can observe cancellation during
that session. Once the reader has closed, the host rechecks access and catalog
identity. The stdio writer checks the two serialized representations, request
ID and project binding, removes its private metadata and reauthorizes the
snapshot immediately before writing. Direct file reads keep the 1 MiB raw
limit. The 2 MiB JSON limit applies before the SDK adds its second copy.
An older pinned module still verifies twice. No new client fields are needed.

## Development generation diagnostics

After dev19, Windows/Linux additionally expose `rentgen_generation_attribution`
and `rentgen_generation_verify`. Both take only `project_id` and
`generation_relpath`, require current `project:read`, and obey startup scope.
Attribution reports catalog/head/receipt state without reading retained files;
verification checks one catalog-referenced generation, including history, without
live sources. Both return `removal_permitted=false`; neither grants cleanup.

Success uses `result.generation_attribution` or `result.generation_verification`.
Scoped diagnostic errors use the standard error envelope plus
`error.details.operation`. Text and structured output must agree. The server
rechecks permissions after final serialization, strips private authority metadata
and caps the SDK response at 128 KiB. Verification additionally rechecks its exact
catalog binding. See [the contract and installed SDK gates](SNAPSHOT-PUBLICATION-ADR.md#mcp-generation-diagnostics-development-gate)
for bounds and receipt locations. These tools do not expand public macOS support
or the published dev19 inventory below.

## Tool contract

Published dev19 exposes thirty-three tools on Windows, including the
read-only `rentgen_capabilities` report. Historical dev15 exposes thirty-two; the
previous dev2 artifacts expose ten. Linux exposes only its supported subset,
documented in [PORTABLE-CORE.md](PORTABLE-CORE.md). All tools return MCP text content containing JSON and equivalent
`structuredContent`. Success uses `{result, request_id}`; operational errors use
the core `{error: {code, message, request_id, details}}` envelope and `isError=true`.
Unknown tools return `UNKNOWN_TOOL`. Schemas reject unknown fields, null or blank
selectors, out-of-range options and numeric type coercion.

Since dev7, schema failures retain `INVALID_ARGUMENT` and add bounded `details`:
`path` is a JSON Pointer (empty string for the root), `rule` identifies the failed
constraint, and expected types/ranges/patterns or allowed/required fields explain
how to correct the request. For example, omitting draft `title` reports
`missing_fields: ["title"]`; a misplaced `manifest_hash` reports it under
`unexpected_fields` and lists the allowed fields for that object. Only names
already declared in published schemas are reflected. Arbitrary field names are
counted as `unrecognized_field_count`; argument values/source text are never
included. This feedback does not weaken validation, startup scope or membership.
Semantic failures after schema validation keep their existing core error codes.

| Tool | Required arguments | Optional arguments |
|---|---|---|
| `rentgen_capabilities` (since dev17) | none | none |
| `rentgen_project_list` | none | none |
| `rentgen_project_head` | `project_id` | none |
| `rentgen_publication_receipt` | `project_id`, `operation_id` | none |
| `rentgen_capture` | `project_id`, `operation_id`, `expected_head` | none |
| `rentgen_source_list` | `project_id`, `snapshot_id` | `limit` (1–200, default 100), `cursor`, `query`, `kind`, `layer` |
| `rentgen_source_read` | `project_id`, `snapshot_id`, `layer_id`, `relative_path` | none |
| `rentgen_graph_resolve` | `project_id`, `snapshot_id`, `layer_id`, `relative_path` | none |
| `rentgen_impact` | `project_id`, `snapshot_id`, `layer_id`, `relative_path` | `depth` (1–5, default 1) |
| `rentgen_proposal_create` | `project_id`, `snapshot_id`, `source_ref`, `replacement_base64` | none |
| `rentgen_proposal_check` | `project_id`, `snapshot_id`, `proposal`, `diagnostics_profile` | none |
| `rentgen_native_archive` | `project_id`, `snapshot_id`, `operation_id`, `namespace` | `profile_id` for `test-runs` and `metadata-runs` |
| `rentgen_owner_report_get` | `project_id`, `snapshot_id`, `report_id` | `max_age_seconds` (integer 1–31622400) |
| `rentgen_owner_report_list` | `project_id`, `snapshot_id` | `limit` (1–1000, default 100), `max_age_seconds` (integer 1–31622400) |
| `rentgen_metadata_live_apply` | `project_id`, `snapshot_id`, `operation_id` | none |
| `rentgen_metadata_live_undo` | `project_id`, `snapshot_id`, `operation_id` | none |
| `rentgen_metadata_live_status` | `project_id`, `snapshot_id`, `operation_id` | none |
| `rentgen_metadata_live_recover` | `project_id`, `snapshot_id`, `operation_id`, `target=original` | none |
| `rentgen_proposal_live_apply` | `project_id`, `snapshot_id`, `operation_id`, `expected_head`, `proposal` | none |
| `rentgen_proposal_live_undo` | `project_id`, `operation_id` | none |
| `rentgen_proposal_live_status` | `project_id`, `operation_id` | none |
| `rentgen_proposal_live_recover` | `project_id`, `operation_id`, `target=original` | none |

Project and operation IDs are canonical lowercase UUIDs. Snapshot IDs are
lowercase SHA-256 digests. Every source/graph request requires an explicit
snapshot; there is no default/latest fallback. Layer and source paths are the
exact locators returned by `rentgen_source_list`, not display aliases.

The published Windows core supports [whole-snapshot source discovery](SOURCE-DISCOVERY.md):
path substring `query`, `kind=all|module`, and exact `layer`, applied before pagination.
Filtered cursors bind all three options; installed dev2 artifacts do not include this change.

Seven [shared draft tools](DRAFT-MCP.md) add save/get/list/history/archive/restore/
receipt through the same core state. They return `result.draft`, use explicit
revision and operation IDs, and preserve history across server sessions. Their
actual SDK response cap is 2 MiB; inline candidates remain bounded to 8 KiB.

Four more [large saved-draft tools](LARGE-DRAFT-MCP.md) start a candidate from an
exact retained source, edit unique text spans, read immutable chunks and check a
saved revision. Complete candidates up to 1 MiB stay in project state; callers
do not resend the whole module. No source apply or platform tests are asserted.

`rentgen_project_list` discloses authorized stable IDs and labels only. Bootstrap,
layer configuration, membership administration and schema migration remain CLI
operations; they are not tools in this server.

`expected_head` is the exact head returned by `rentgen_project_head`:

```json
{
  "project_id": "<registered project UUID>",
  "revision": 0,
  "snapshot": null,
  "source_revision": 1
}
```

For a published head, `snapshot` is its complete
`{project_id, snapshot_id, manifest_hash}` object. The client chooses one operation
UUID and saves it with this head before calling capture. A conflict returns an
error; the server never fetches a new head and silently retries. Repeating an
already committed operation with its original head returns the exact durable
receipt even after a later publication.

Source reads return `ref`, `raw_sha256`, `size_bytes`, `encoding: "base64"` and
`data`. Base64 decodes to the exact captured bytes, including BOM, line endings
and opaque/invalid-UTF-8 payloads. Graph methods return the core pinned
project/snapshot/manifest/capability envelope. Quality remains `unavailable`;
source-path locators do not become verified platform metadata UUIDs.

## Source/build: bounded snapshot-pair comparison

The development `rentgen_snapshot_diff` tool implements the narrow
[SNAP-DIFF-01 contract](SNAPSHOT-DIFF.md). It is not an added tool in the
published dev19 artifacts or an extension of their accepted platform scope.

| Required arguments | Optional arguments |
| --- | --- |
| `project_id`, `before_snapshot_id`, `after_snapshot_id` | `limit` (integer 1–100, default 100), `cursor` (opaque nonempty string) |

Both snapshots are explicit, ordered, authorized members of one project.
The cursor binds that pair, project and page size; a later head does not select
another pair. Success is `result.snapshot_diff` inside the usual
`{result, request_id}` document. Counts cover the whole pair; changes cover
one page. No source content, semantic object identity or rename inference is
added. Registry/identity/scanner remain trusted server startup inputs, and
operation limits are not request options.

Linux starts the shared owner before either side's state/catalog/retained
validation. [Defaults](SNAPSHOT-DIFF.md#лимиты-одного-сравнения) are bounded read
allowance and conservative accounting, not hard RSS. Windows MCP keeps its
per-session resource contract with the new common deadline/final pair guard;
Windows CLI retains its legacy route. Public macOS entrypoints remain denied.

The page has a 1 MiB JSON ceiling. This tool's 2 MiB limit covers the **complete
emitted SDK wire response**, including JSON-RPC ID, newline, emitted metadata and both
text/structured JSON representations. Missing or unequal representations,
duplicate JSON keys, changed scope/pair metadata or another response ID are
refused. Final output rechecks current permission, exact catalog pair and
the original deadline after serialization. Private authorization scope is removed
before emission. Oversize is never truncated success.

Actual Linux/installed SDK evidence belongs to the exact source/build candidate
and its separate acceptance receipt; old main CI or a source-only SDK test
cannot qualify this extension. Published versions and native/model/human gates
are unchanged.

## Proposals and real BSL diagnostics

Proposal creation requires `project:read` and `source:edit`; checking also requires
`analysis:run`. Supply the complete `SourceRef` from `rentgen_source_read`, not a
reconstructed path. Proposals bind the original captured bytes and replacement to
one explicit snapshot. Neither tool writes the live source. `proposal_create`
returns a bounded diff; `proposal_check` verifies the original from the same
snapshot and runs the separately installed fixed BSL profile. Results explicitly
say `ephemeral_unattested`, `tests: not_run` and `apply: unavailable`.

`rentgen_native_archive` requires `project:read` and `project:admin`. It
re-resolves the explicit snapshot before creating the validated logical archive
and returns the durable archive receipt. `namespace` is one of
`platform-checks`, `test-runs` or `metadata-runs`; the latter two also require
the exact 64-character `profile_id`. Evidence remains readable and counted
against the disk budget, and the tool never deletes or moves retained files.

`rentgen_owner_report_get` and `rentgen_owner_report_list` read only the
authenticated project's derived `owner-reports` store. They require
`project:read`, bind every receipt to the selected snapshot, return bounded
sealed receipts and recheck access at the final output boundary. The MCP
adapter never accepts a report-store path from the caller.

In current source, optional `max_age_seconds` adds a `freshness` read view to
the get receipt or each list summary; list still omits the full `report`.
The server evaluates age from retained `report.generated_at` using its own
clock (one value for the whole list); callers cannot supply `as_of`.
Older-than-policy or future-dated reports are marked historical. This view
does not change stored bytes or receipt hashes and is not evidence of live platform
data freshness. Omitting the policy preserves the previous response shape.
Invalid policies fail with `INVALID_ARGUMENT` before project state access.
Public owner-report CLI/MCP admission remains Windows-only; details and fields
are in [OWNER-REPORT-STORE](OWNER-REPORT-STORE.md).

The four `rentgen_metadata_live_*` tools expose the bounded direct writer from
[`METADATA-LIVE-APPLY.md`](METADATA-LIVE-APPLY.md). They require the full
`project:read`, `source:edit` and `analysis:run` set, re-resolve the explicit
snapshot, and return the same sealed apply/undo/recovery receipts as the CLI.
They support only the retained `rename_catalog_attribute` candidate in one
base Designer XML layer; a foreign source edit, unsupported normalization or
unknown operation state fails closed and is never replayed.

Only the documented profile ID is selectable. A tool cannot choose Java, JAR,
working directory, environment or analyzer options. Permissions are checked before
source/runtime IO, throughout the run and at the actual SDK output boundary.
`serve()` installs the guarded stdout writer; integrations using `create_server()`
with their own transport must provide an equivalent final output boundary.
Internal authorization metadata is removed before output. The final check and OS
write are not claimed to be atomic with a concurrent membership transaction.

Installation, CLI equivalents and result interpretation: [PROPOSAL-CHECK.md](PROPOSAL-CHECK.md).

## Limits and lifecycle

- Each input wire frame is at most 64 KiB, including its newline. Invalid UTF-8,
  duplicate JSON keys, non-finite numbers, malformed JSON and larger frames end
  the transport before SDK tool dispatch. Diagnostics go to stderr; stdout
  contains only MCP protocol messages.
- Source responses permit at most 1 MiB of raw bytes. Larger sources return
  `SOURCE_OUTPUT_LIMIT_EXCEEDED`; use local CLI export. The Windows retained
  reader may read up to its 64 MiB capture file limit before the response-size
  check; new Linux capture defaults to 16 MiB per file. Complete retained-byte
  verification still precedes disclosure. The MCP adapter does not expose a
  private raw file reader or weaken verification to avoid this read.
- Each serialized tool result is at most 2 MiB. Larger results return
  `OUTPUT_LIMIT_EXCEEDED`, never a truncated successful result. Text and structured
  content contain the same JSON, so the complete MCP response can be approximately
  twice the result bound plus protocol overhead.
- Proposal tools have stricter limits: 8 KiB replacement, 16 KiB canonical
  proposal, 24 KiB arguments and diff, 128 KiB complete output frame including
  duplicate text/structured content, request ID and newline. Original module
  limit is 1 MiB. Oversize results fail; no partial successful diagnostic is sent.
- Owner-report tools use the general 2 MiB complete output-frame limit because
  the sealed report is duplicated in text and structured content. A valid
  receipt that exceeds this MCP frame bound returns `OUTPUT_LIMIT_EXCEEDED`;
  use the local CLI for a larger full receipt while the bounded list remains
  available through MCP.
- One tool worker runs at a time, with at most eight running/queued tool calls.
  Excess calls return `SERVER_BUSY`. SDK initialize/list/ping/cancellation handling
  remains on the event loop and is responsive while capture runs in the worker.
- A queued cancelled request can be discarded before work starts. An already
  started worker is shielded until completion. On client cancellation, the SDK
  returns its protocol cancellation response; that response is **not evidence of
  rollback**. The worker may commit. On stdin EOF, the server waits for an active
  worker before exiting and may be unable to deliver its response.
- Development Windows capture now observes the request cancellation flag
  between publication phases, including immediately before the write transaction.
  It does not interrupt a running scanner, source copy, fsync or validation;
  the worker drains cooperatively. A cancellation sampled before the write
  transaction leaves the attempt unreferenced; late cancellation can still commit.
  Exact durable receipt replay wins over cancellation. The
  [Windows cancellation contract and installed SDK gate](SNAPSHOT-PUBLICATION-ADR.md#windows-cooperative-publication-cancellation-development-source)
  describe the retained-attempt/retry limits. Linux owned-scanner cancellation
  keeps its existing contract.
- Repeated cancellation notifications for an admitted active tool call are
  suppressed before SDK dispatch, so SDK 1.30 emits only one cancellation response
  while its shielded worker finishes. Tracking is limited to the eight admitted
  calls and is released when each handler exits; there is no session-long ID cache.
- After cancellation, disconnect, timeout or lost response, use
  `rentgen_publication_receipt` with the original project/operation ID. If no
  receipt exists and a retry is appropriate, reuse the operation with its
  **original** expected head. `PUBLICATION_OUTCOME_UNKNOWN` remains unknown; it
  never becomes `committed=false`. A client that forcibly terminates the process
  can interrupt it before commit or lose a committed reply; the same durable
  core receipt protocol applies. No automatic garbage collection or orphan
  promotion is performed.

## Local metadata materialization summary

The local CLI exposes `materialize_metadata_three_way` through a bounded,
read-only command. This is a CLI-only surface; it does not add an MCP tool.

```powershell
rentgen metadata-materialize --registry C:\project\registry.sqlite3 --project PROJECT_ID --base-json C:\inputs\base.json --current-json C:\inputs\current.json --upstream-json C:\inputs\upstream.json
```

Each explicitly selected UTF-8 input file uses exactly this JSON schema:

```json
{"schema":1,"encoding":"base64","files":{"notes.txt":"aGVsbG8="}}
```

`files` maps canonical repository-relative paths to canonical padded base64
strings representing bytes. Empty trees and empty byte strings are valid.
Duplicate keys, case/Unicode path collisions, unsafe paths, additional fields,
non-string content, non-finite numbers and invalid base64 fail closed. Paths
inside `files` are logical names only and are never opened on the filesystem.

Windows identity and `project:read`, `analysis:run` are required
before payload IO. Permissions are checked again before each input read and
immediately before successful or failed output. `source:edit` is not required
for this stateless summary command. The command reads no retained
snapshot, live source tree or native executable and accepts no snapshot,
operation, profile, workspace, output, write or apply options.

Every input JSON file is capped at 1 MiB. Defaults and hard ceilings are 1,024
files in each tree and their union, 256 KiB decoded bytes per file, and 512 KiB
decoded bytes per tree (including the in-memory candidate). Optional positive
integer `--max-files`, `--max-file-bytes`, `--max-total-bytes` limits may only
lower these ceilings and are checked before reading inputs. Encoded content is
bounded before base64 decoding. The complete success envelope is capped at
2 MiB. Larger inputs require the Python API with its separate limits.

The usual stdout envelope contains a deterministic `result` with `schema`,
`scope`, `status`, input/candidate digests, `counts`, bounded `merged_objects`
evidence and `merged_objects_truncated`; only the envelope's `request_id` varies
between equivalent calls. Qualified BSL composite merges additionally include
`counts.merged_bsl_scopes`, `merged_bsl_scopes` (at most 256 evidence rows), and
`merged_bsl_scopes_truncated`. Each row identifies the owner type/UUID, recognized
scope, candidate path, SHA-256 digest and byte size. These optional fields are
absent when no BSL composite was merged, preserving the previous result shape.
See [qualified BSL materialization semantics](METADATA-THREE-WAY-SEMANTICS.md#qualified-bsl-materialization)
for the supported owner bindings, byte contract and merge limitations.
The candidate byte tree is never emitted or saved.
Engine failures retain their error code with a generic message and omit engine
details, candidate bytes, XML and BSL payloads. A successful `ready` summary
qualifies only the existing `metadata-properties-v1` merge scope; it is not
native validation or apply acceptance.

## Evidence and remaining scope

Tests exercise the official SDK client over a real subprocess, actual Go capture,
raw byte fidelity, S1/S2 pinning, revoked membership, concurrent request bounds,
wire rejection, cancellation during a paused real publication, graceful EOF
before/after commit, and process termination after commit followed by replay.
These are tests of this new stdio entrypoint. They do not prove migration of the
two older MCP families, HTTP consumers, enrichers or portal E1–E4. Clean-wheel and
offline installation remain separate packaging gates. Capture temporal atomicity
is `not_proven`; static graph coverage is not full BSL semantic analysis or
release/apply acceptance.

Implementation references: [official SDK low-level server](https://github.com/modelcontextprotocol/python-sdk/blob/v1.30.0/docs/low-level-server.md),
[MCP cancellation](https://modelcontextprotocol.io/specification/2025-11-25/basic/utilities/cancellation),
and [AnyIO worker cancellation](https://anyio.readthedocs.io/en/stable/threads.html).
