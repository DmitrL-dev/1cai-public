# BSL text three-way materialization

`rentgen_core.materialize_bsl_three_way(base, current, upstream, *,
max_bytes=16*1024*1024, max_lines=200_000)` is a pure function over exact
immutable `bytes`. It returns a complete candidate or raises `CoreError`.
It does not access the filesystem, invoke the native platform or EDT, or call
a BSL parser.
Owner identity, module path binding and native BSL validation are outside this
primitive. `ready` means a text candidate was materialized, not that its BSL
syntax or behavior was validated.

All three inputs must be UTF-8 (an initial BOM is allowed), contain no NUL,
and fit the limits. Limits are positive integers and may only decrease the
16 MiB / 200,000-line ceilings. Each physical LF-delimited line, including its
terminator, is capped at 1 MiB. A final terminator does not create a phantom
line; an empty input or BOM-only input contains zero lines.

When `current == upstream`, `current == base`, or `upstream == base`, the
function selects the appropriate complete branch bytes after input validation.
This preserves one-sided BOM, newline style and final-newline changes exactly,
including a branch that already contains mixed line endings. No diff is needed.

When both branches differ, their BOMs must agree. Their line endings must use a
single common LF or CRLF style; lone CR, mixed styles and style changes are
rejected. Inputs without any terminator do not establish a competing style.
Lines retain their original bytes and terminators, including an unterminated
last line. No decoding/re-encoding or newline normalization creates the
candidate.

For a composite merge, each branch is compared with base using deterministic
`difflib.SequenceMatcher` with `autojunk=False`. Equal leading/trailing lines
are removed first; the product of the two remaining span lengths may not exceed
4,000,000 per comparison. Larger spans fail closed with `diff_work_limit`, even
if an unrestricted diff might succeed. This is a line comparison, not semantic
BSL reconciliation.

Distinct edits may combine only when their base intervals do not overlap or
touch. An unchanged line between branch edits separates them. Identical
replacements/deletions over the same nonempty interval are applied once.
Insertions at the same anchor conflict, including identical insertions inside
otherwise different branches. Deletion versus modification, overlapping edits
and touching boundaries also conflict. Exact whole-branch selection precedes
these rules.

The result has `schema: 1`, `scope: bsl-text-v1`, `status: ready`, a `mode`,
`base_digest`, `current_digest`, `upstream_digest`, `candidate_digest`, and
`candidate` bytes. Digests are lowercase SHA-256 of exact bytes. `merged_hunks`
contains at most 256 deterministic evidence rows with fixed kinds/sources and
zero-based half-open line intervals; insertions use empty base intervals.
`counts` includes input/candidate line counts, total `merged_hunks` and
`merged_hunks_omitted`. Exact selection uses at most one `exact_selection` row
covering the complete inputs; it does not claim to have calculated line edits.
Evidence contains no source snippets.

Failures use `BSL_THREE_WAY_INVALID`, `BSL_THREE_WAY_LIMIT`, or
`BSL_THREE_WAY_CONFLICT`. Error details contain fixed reason codes, counts and
bounded intervals only, without candidate bytes or source payload. A conflict
reports the first conflicting pair, not a complete conflict inventory. The
combined candidate must also satisfy byte, line-count and line-byte limits;
no partial candidate is exposed on failure.

## Saved draft preview

The [development Companion](../../integrations/vscode-rentgen/README.md#сравнение-черновика-bsl-с-двумя-снимками)
uses a separate `bsl-body-preview-v1` contract. The existing Python API and
its line-based semantics are unchanged. The new [Rust operation](../../rust/workbench-runtime/src/bsl_update.rs)
is available in memory and through a pinned WASM export. It cannot save,
apply or run a result.

The base is the retained `source_ref` in the exact saved draft receipt.
The current version is the replacement from that revision, including its
operation ID, revision and proposal content ID. The incoming version is the
same path and layer in the current retained project head, read independently.
The host rereads the head before opening the preview. A different head
revision, even at the same snapshot, invalidates the operation. The starting
point of the draft is known. The head's vendor lineage or Git ancestry has
not been verified. This contract grants no authority to update a tree.

Both retained modules require independent [descriptor observations](../../rust/semantic-core/README.md#объект-модуля).
The path, layer, project, source format, descriptor format, name, type, UUID
and digest of each description must agree. For form modules this also
applies to the owner. All three input byte digests are recomputed in Rust.
Unavailable descriptions, another object with identical BSL, mismatched
bytes, a missing current file or a moved module prevent the preview.

The optional `semantic.module_source` profile combines each pair of reads.
The client still checks the original SourceRef against the draft receipt.
Only the selected new snapshot may supply a new digest at the same layer
and path. Both versions use the same Rust verifier and the same five
logical inputs from Core. The two head checks bracket the operation.
There is no fallback after an authorization or identity failure.

The Rust result includes `module_inputs` next to the existing `plan`.
Its `base`, `draft` and `upstream` fields use the [revision comparison
contract](../../rust/workbench-runtime/README.md#binding-one-saved-module).
Both success and conflict carry the same three types of ID. The projections
are computed from the inputs already covered by `plan_id`. The comparison
checks any supplied Core input IDs before presenting the diff. An older
runtime must be upgraded when it cannot check IDs provided by a newer Core.

### Atomic decisions

The [lexical reader](../../rust/workbench-runtime/src/scan/blocks.rs)
requires unique procedure and function names under the workbench's Unicode
comparison rules. A body spans whole lines after the signature through
the start of the closing keyword's line. Signatures, end keywords, ordering,
annotations and all intervening text must remain byte-identical. It accepts
stable nested regions and conditional directives with balanced boundaries.
Branches cannot enter or leave a method midway. The sequence and exact
bytes of directive lines within each body must agree in all versions.
All arms are considered together. No preprocessor condition is evaluated.

| Current and incoming bodies relative to base | Decision |
| --- | --- |
| Both original | Omit unchanged block from evidence |
| Both changed to identical bytes | `same_change` |
| Only current changed | `keep_current` |
| Only incoming changed | `take_upstream` |
| Both changed differently, including on distinct lines of one body | `conflict` |

A conflict reports the conflicting names, ranges and hashes without a
candidate, partial diff or snippets. The editor shows the saved draft and
the actual incoming version. A successful preview is parsed again and
compared with both inputs before returning candidate bytes. `changes`
lists the changed bodies in source order. Each row gives SHA-256 and
half-open ranges in all four versions. Byte offsets start at zero including
the BOM, physical lines at one. `expected_diff.current` and
`expected_diff.upstream` are zero-based indices into `changes`. Applying the
listed replacements backwards to the specified version must reproduce
the complete candidate byte for byte, including empty bodies. `plan_id`
is SHA-256 of the compact sorted UTF-8 plan without `plan_id`. It covers
the inputs and the candidate digest. It confers no permission or signature.

The module accepts at most 32 KiB of typed header data, 1 MiB per UTF-8 input
and candidate, 200,000 lines, 100,000 tokens, 2,048 bodies, 64 levels of
directives and 256 changed bodies. NUL, interior BOM, lone CR, mixed newline
styles or a changed BOM are rejected. A bound failure produces no truncated
preview. The host supplies a one-time read-only URI and returns just the plan
to callers. Its comparison does not modify the draft, files or project head.

[Rust tests](../../rust/workbench-runtime/tests/bsl_update.rs) replay both
diffs, exercise the limits and reject ambiguous, altered or incomplete inputs.
[Editor tests](../../integrations/vscode-rentgen/test/bsl-update.test.cjs)
exercise the WASM transport, permissions and selection changes.
See the [measurements](INDEX-MEASUREMENTS.md#сравнение-тел-процедур-и-функций).
Compilation, semantic equivalence, whole-project conflicts, vendor rules,
native diff, application and rollback remain separate checks.

### Explicit conflict decisions

`rentgen.resolveBslUpdate` is available with the optional Rust resolution
exports. From the saved draft, the editor first reads the three inputs
and asks for each conflicting body in source order. A separate array
`common_prefix_lines` contains the length of the shared line prefix of
each pair of conflicting bodies. The picker can show the first distinct
line of each version or the end of its body. The excerpt is bounded to
88 Unicode characters and stays outside the plan and command result.
Read the entire diff before choosing. The choice covers the entire body.
Cancellation returns no candidate, even after several choices.

The editor then obtains all inputs again through Core. It verifies the
active editor, permissions, saved receipt, both bindings and current head.
A caller already holding a plan may provide the complete request directly.
That path still requires a fresh authorized read of all three versions.

```json
{"schema":1,"conflict_plan_id":"2357a8a0228995b7253fd1882072c430ad0443d0949c633576c471dabc37dcc2","choices":[{"index":0,"side":"current"}]}
```

Rust reconstructs the original conflict plan. It requires the exact digest
and one choice per conflict, in order from zero. Valid sides are `current`
(saved draft) and `upstream` (retained head). The 16 KiB request ceiling
fits all 256 choices. A changed plan yields `BSL_UPDATE_STALE_DECISION`.
No choice can override an unrelated edit. The resulting
`bsl-body-resolution-v1` plan includes the complete `resolution` and a
`conflict_index` on each manually selected change. Both expected diffs
and the candidate are checked as for an automatic preview. All write,
ancestry and live verification flags stay false. These choices authorize
no later operation. See the [paired measurements](INDEX-MEASUREMENTS.md#разбор-конфликтов-bsl).

### Optional Git verification

The development profile can request a [local Git observation](../../rust/semantic-core/README.md#проверка-предка-git)
for two specific snapshots. The earlier commit must be an ancestor of the
current Git HEAD. Core compares the retained sources with regular Git blobs
and reports omissions separately. Neither working files nor index entries
stand in for those blobs. The observation makes no claim about capture time,
vendor identity, unrecorded files, the complete tree or a running database.

`rentgen.verifyGitBase` uses the selected snapshot. `rentgen.previewBslWithGit`
and `rentgen.resolveBslWithGit` use the saved draft's source snapshot. They
use the same read-only plans as their ordinary counterparts. The interactive
picker checks Git before asking for decisions and again on the refreshed
inputs. A caller supplying choices directly must provide the conflict plan
ID and the complete decisions object. Core still checks the two commits.

Rust accepts a plan association only with the complete plan and verifies
its digest, project, snapshots, head, source bindings and read-only scope.
The reply has separate `plan`, `git_base` and `correlation` records. The
`git-selection-v1` record binds `evidence_id` and `plan_id`, which is null
for a selection alone. SHA-256 of the compact sorted UTF-8 record without
`comparison_id` yields that ID. The receipt correlates a fresh trusted
reply. A digest alone cannot authenticate a third-party report.
`git_ancestry_verified` applies only to the named commits. Even a verified
resolution leaves `plan.ancestry_verified` and `write_allowed` false.

### Saved side in Git

Pass `{base_commit, tip_commit, draft_commit}` to
`rentgen.previewBslWithGit` or `rentgen.resolveBslWithGit`. The third
prompt in the interactive path takes the full commit ID for the saved
side. An empty answer deliberately selects the two-commit observation.
Cancelling any prompt stops the operation. The command gets the draft ID
and revision from the active saved document. The independent snapshot
selection command still takes only two commits.

[Core](../../rust/semantic-core/README.md#общий-предок-и-сохранённый-черновик)
reads the historical save, checks the exact source reference against the
retained base, substitutes one blob in that listing, then compares it with
the complete list of tracked files in the saved commit. The incoming tree
must match its own retained snapshot. Extra tracked paths on either side,
an edited peer, a mode change on the saved side, a mismatched revision
or multiple best merge bases prevent verification. The selected base must
be the unique best common ancestor of `draft_commit` and `tip_commit`.

`retained-git-merge-base-v2` binds both catalogs, all three commit and tree
IDs, the saved operation, content ID and SHA-256 of the canonical source
reference. `tracked_files_verified` covers all regular tracked files under
these conditions. It excludes empty subtrees, untracked files, local
permissions, capture time and vendor provenance. `full_tree_verified`
remains false. The Git command never checks out a file or uses the
working index as evidence. It does not write to the repository.

The pinned editor runtime reconstructs `git-merge-selection-v2` from
the observation and the exact plan. It rejects a two-commit reply for
a three-commit selection, a missing plan or a substituted save, even
when both replacements have identical bytes. Reopening the picker reloads
the evidence and keeps the original conflict plan ID. The editable result,
native comparison, application and rollback require additional checks.
