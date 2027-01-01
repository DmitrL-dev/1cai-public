# Installed Windows workbench acceptance

This verifier executes the installed Companion VSIX in a real pinned Windows
Electron Extension Host with the exact installed Core wheel and actual pinned
BSL Language Server. This automated test covers the editor API. Manual UI
testing, keyboard access, accessibility, execution on the native platform,
AI quality and acceptance of the full IDE require separate checks.
Local Python/Node guard tests do not qualify the editor. A successful exact-source
`native-editor-workbench` CI job and its positive receipt are required.

The `native-editor-workbench` job depends on `windows-artifacts` and uses its
`verified-core-development` artifact. The separate `windows` job runs the full
unit contracts in parallel; the entire Product workflow must succeed before
integration. An early producer artifact does not qualify a failed or incomplete
Product run. The kit receipt must identify the actual
checkout commit (GitHub's test-merge commit on pull requests), and the triggering
PR HEAD is recorded separately. The VSIX must reproduce that same checkout.
Every installed product file is compared with the wheel and bound Git bytes.
No source checkout is placed on the installed interpreter's import path.

The first Windows phase also records `metadata_pick_opened` and
`metadata_pick_cancelled`. The host invokes the command palette entry for
metadata and drives the installed quick input using workbench commands.
It checks the opened source and verifies that cancelling keeps the current
editor. Physical keys and screen reader output require separate verification.

The installed Windows observer also invokes `rentgen.referencesFromSelection`
on a selected `Probe` in the read-only module. It cancels the first picker,
then accepts the declaration and the matching form handler. It compares
the new document URI, source hash, line and persisted selection. The first
phase records `selection_opened` and `selection_cancelled`. Restart requires
`selection_reopened` at the same declaration and `selection_delta` at the
shifted declaration after one module changes. The fixture uses workbench
commands for the two pickers. It does not measure physical keyboard input.

The first phase also requires `snapshot_restore_undone` and
`draft_restore_undone`. In a dirty working copy, the observer accepts the
default cancellation, then selects the second item of the installed
restore picker. It checks the exact text against the source or draft,
issues the editor's ordinary Undo command, and verifies the intervening
input and the unchanged disk bytes. The two checks exercise the original
snapshot and the first confirmed draft revision. They do not authorize
overwriting an externally changed file. They also do not exercise the
native Rust document session used by the separate Linux CLI check.

## Concurrent editor windows and restart

The job builds the locked Rust WebAssembly library with Rust 1.92.0, copies
it to the private trusted profile and records its SHA-256. The VSIX remains
text-only. Independent user-data directories open the same project. Atomic
barriers require both windows to edit version 1 before the CLI commits version
2. Both stale saves must refuse and preserve distinct local buffers. Each
supervisor owns its process tree. Only the first window is restarted.

After verifying recovery, the fresh host opens the base and addon handlers
in two consecutive snapshots. Exactly three scans are expected across four
opens. The unchanged layer must reuse facts and the changed handler must
move to the earlier row. A missing engine or a fallback fails acceptance.
The third layer is an explicit EDT source export. The fresh host expands an
object form after the Designer checks, follows the handler name rather than
the event type and checks the exact BSL bytes and selected row. This tests
source navigation without launching EDT or opening an infobase.

The first window records five consecutive openSelection calls in microseconds,
including Core authorization and the editor command. The first call parses
the module and four reuse the same tree handle. The host dismisses the actual
title prompt before editing and verifies that neither draft nor session was created.

1. Open the owned project; search the retained metadata descriptor and use its
   minted module handle. Create a manual draft, edit a real `TextDocument`, save
   it through the actual command and check the exact committed revision with
   real BSL-LS. Problems must identify that saved revision's URI, bytes and range.
2. An independent installed CLI commits a concurrent revision. Saving the old
   working copy must refuse CAS without retry or overwriting the buffer. Removing
   `source:edit`/`analysis:run` while retaining the fixture administrator's read
   access must block a write through actual Core authorization. A forged UI
   handle is refused separately.
3. The explicit `durable_intent_commit_unobserved` crash-stage fixture writes the
   genuine edit journal intent and commits it with the real installed CLI. Its
   receipt is not delivered to a save presenter. This models the persisted stage
   boundary; it is **not** a TCP-loss or real process-kill experiment.
4. A controlled fixture change publishes a newer snapshot while the extension
   keeps the old snapshot and historical draft revision selected.
5. A fresh Extension Host uses the same workspace URI, profile and user-data
   directory. The extension must restore its own `workspaceState`, revalidate
   the exact old snapshot/revision with Core, and reconcile the unobserved commit
   through `editResult`. Repeated inspection must preserve one history receipt
   without another save. The historical BSL result is presented without a rerun.

Each editor process tree belongs to an installed Core Windows Job Object and
must be closed before acceptance. The editor and its children receive an
explicit environment allowlist without GitHub, model, SSH or cloud credentials.
The fixture keeps its read/admin permissions to restore its temporary permission
change; it does not claim complete membership removal or Windows account isolation.

### Two projects with the same form path

With `[editor-projects]` in the push message, the Windows job passes
`--project-peer`. A second, independent host starts alongside the recovery
host. It has its own profile, workspace, source tree, state directory and
editor user data. Both profiles register their project for the same
synthetic reader in one registry. Both hosts use the same installed VSIX
and pinned WASM. Their forms have the same relative path and different text.

The second host opens its own form, preserves a reversed selection and reads
the form again while the first reader has lost project access. It checks
both the foreign reference (`PROJECT_MISMATCH`) and a foreign snapshot
under its own project ID (`SNAPSHOT_NOT_FOUND`). The first host checks
redaction and its dirty buffer before regaining access. Five barriers place
the other host's reads inside this interval and after recovery. Missing
acknowledgements, changed identities, a missing phase or a shared process
ID fail the run. Only synthetic bindings and checksums go into the extra
project receipt. This does not qualify two different OS accounts.

### Unlinked form events

The extension layer has an extra event on line 2 of `Form.xml`. Its only
matching procedure is a comment on line 5 of the extension's module. The
base layer retains its own same-path module. On first use, after restart
and after changing the base module, request `unlinked` and require exactly
one row with a null definition. Open the XML and the BSL hint separately.
Check the active document bytes, layer and cursor position. Reject a cloned
row and the stale ticket from the previous selection.

The installed SDK and CLI must return the same page on the last snapshot.
The Rust verifier reconstructs the two fixture digests and publishes only
the compact event evidence. Both artifact checks require all three editor
observations. A comment cannot count as a resolved handler. The scenario
does not run the application on the native platform.

### Independent module descriptors

The owned fixture contains two different Document and Form UUID pairs at
the same relative paths in separate layers. The editor compares the module
and descriptors for the original selection, a saved draft, both snapshots
after restart and the embedded EDT form. The acceptance gate requires
`descriptor_identity`, `descriptor_reopened` and `edt_identity`. The installed
SDK also reopens the second snapshot and verifies both declarations.
The packaging gate requires `installed_mcp_identity_matched` in addition to
the earlier comparison records. These synthetic declarations never establish
native platform identity or grant access to a database.

In the development profile `module_source` also requests the BSL bytes from
the same session. The installed verifier compares the SDK reply with the
individual `source-read` and `identity` replies and the complete
`module-source` response. The Windows Job report uses schema 3 and includes
six alternating pairs in `module_source` on the same wheel and warm index.
The counters for that case must show one session, three source reads
(module, form and owner) and one session close. The bundle gate checks all
96 samples and `installed_mcp_module_source_matched`.

## Reading saved compiler reports

The profile opts into `semantic.compile_save`. The installed reader control
uses a second, single-layer Designer source project with three known files.
It captures the source and saves a draft through the installed CLI. The Rust
fixture creates synthetic request and report files for both protocol versions.
It never dispatches a compiler or opens an infobase.

In `semantic.json` the `compile_inputs` block contains six permutations of
three separate processes. The `ordinary` path reads the v2 record. The `legacy`
path verifies all inputs of the v1 record. The `bound` path also checks
the explicit save operation for v2. The bundle verifier reconstructs both
inventories, the proposal digest and the operation binding. It requires
matching source results across versions and `native_executed=false`.
The [native scenario](../../../docs/product/PLATFORM-ACCEPTANCE.md#повторное-сохранение-одинакового-текста)
requires a separate licensed installation.

## BSL update preview after restart

The first host saves two distinct revisions of an owned common module through
the installed CLI. The previous single-file benchmark still uses the first
two snapshots. After the original restart checks, the harness changes only
the common module and takes a third capture. The editor opens each exact
revision from history and runs `rentgen.previewBslUpdate` in the installed VSIX.

The first revision changes a different body from the incoming version.
The test verifies the actual text document on the right, the candidate digest,
the expected diff on both sides and both named actions. The second revision
conflicts with the same incoming body. Its right document must contain the
unmodified incoming version and the receipt must contain no candidate.
The test reopens that draft and passes a stale conflict ID to
`rentgen.resolveBslUpdate`. No document may open. With the original ID it
chooses the incoming `Amount` body and checks that `Shared` still has the
independent draft value. It checks the actual document, both expected diffs,
the choice and all read-only flags. This exercises the installed command API.
Human interaction with the picker still requires an independent check.
The test compares both source files, draft history, pinned selection and
project head across all commands. Packaging requires `bsl_update_preview`,
`bsl_update_conflict`, `bsl_update_resolution` and `bsl_update_read_only`. The setup writes only
owned synthetic inputs. The test does not start the native platform or apply a vendor update.

### Replaying a local Git selection

The Rust `editor_git` fixture verifies all 14 generated files. Before
the normal three captures, record an older snapshot in which the base
form is named `Entry`. The fixture keeps both byte sets and restores the
verified original before capturing the usual start of the editor session.
Only this owned synthetic tree is eligible for `--ancestor` and `--restore`.
The exclusive Git history now has four commits on HEAD and four siblings.
Two siblings hold saved revisions. The other two hold the middle capture
against different merge bases. The host still owns the normal editor edits.

At the tip the host checks the middle snapshot against the tip commit,
rejects the wrong tip without displaying a document and verifies the draft
from the restored snapshot. It checks both the independent edits and the
explicit resolution against the same Git evidence. A separate Rust verifier
reopens both draft revisions and the original and incoming modules through
installed CLI processes, recomputes both plans and replays the observations.
The editor also refuses the wrong saved side before displaying a diff.
For each plan the correct third commit must share precisely the expected
best common ancestor with the tip. All 14 tracked files must match,
including the replacement at the correct path. Packaging requires
`git_verified` and 21 distinct digests in both reports, including the
observation and comparison for each saved side. The two-commit receipt
stays the same across the two decisions. The three-commit receipts differ.
For the file plan, the editor must reject the actual middle commit as the
local side when the requested merge base is the restored commit. Its sibling
must qualify, with 12 unchanged paths, one identical edit and one incoming
edit. The independent CLI replay verifies both file plan and page IDs.

Select the changed form and the common module separately. The editor
must recognize the same identities across all three snapshots and show
the expected owner for the form. A page evidence ID supplied as the plan
ID must fail. The installed CLI repeats both reviews and independently
opens all six inputs via `module-source`. Compare every identity and
module input ID. Include `common_review_id` and `form_review_id` in both
reports. An omitted, duplicated or mismatched ID blocks packaging.
Use the older snapshot and its sibling to repeat the plan on 19 paths.
Expect six unchanged files, twelve identical changes and one conflict.
The base form moves to `Item`. The addon XML and EDT MDO each refer to
one form module absent from the change list. Both sides move a common
module from `addon` to `base`. The incoming side also changes its text.
The old path has a shared deletion and the new path has a conflict.
Request both layer IDs explicitly and compare all three module inputs.
Verify the twelve additional inputs through the installed CLI. Both reports
must also agree on `renamed_plan_id`, `renamed_evidence_id`, `move_review_id`,
`xml_review_id`, `edt_review_id` and `layer_review_id`. A plan from the
other merge base must be rejected.

The POSIX test `tests/unit/test_git_editor_layers.py` reuses this history
with actual snapshots and Git. Linux runs the owned capture backend.
The internal macOS check uses the supplied scanner without the Linux
supervisor. Neither run qualifies an installed Windows editor.
Interactive selection, vendor checks and checks on the native platform remain open.

## Fixed public inputs and licenses

The complete versions, byte sizes and SHA256 pins are in `inputs.py`.
They repeat existing repository runtime pins; no `latest` download is used.

| Input | Version | License / origin |
| --- | --- | --- |
| VSCodium Windowsx64 ZIP | `1.135.06055`, editor API `1.135.0` | [Official release](https://github.com/VSCodium/vscodium/releases/tag/1.135.06055), [MIT](https://github.com/VSCodium/vscodium/blob/1.135.06055/LICENSE); all shipped license and third-party notices remain in the extracted tree |
| Temurin Windowsx64 JDK | `21.0.12.1+1` | [Official release](https://github.com/adoptium/temurin21-binaries/releases/tag/jdk-21.0.12.1%2B1), GPL2 with Classpath Exception; shipped notices retained |
| BSL Language Server | `1.0.5` | [Official release](https://github.com/1c-syntax/bsl-language-server/releases/tag/v1.0.5), LGPL3 or later; runtime metadata also lives in the installed product profile |

The editor ZIP, JDK ZIP and JAR must pass exact size/SHA verification before use.
ZIP extraction preflights all original names, aliases, duplicate/case-folding
collisions and bounds before writing any destination. The installed BSL runtime
also passes the product's own complete runtime pin verifier. Editor, JDK, Core,
scanner, VSIX and installed runtime bytes are checked again after all three hosts.
Automatic editor/extension updates, telemetry and recommendations are disabled
in this owned profile. No installed system editor or runtime is changed.

The launch uses [`--extensionDevelopmentPath`](https://code.visualstudio.com/api/working-with-extensions/testing-extension#advanced-setup-your-own-runner)
and [isolated CLI installation options](https://code.visualstudio.com/docs/configure/command-line#_working-with-extensions)
in a normal owned window. The harness activates on `onStartupFinished`, completes
the same strict API phase and writes its private receipt before requesting
`workbench.action.quit`. Activation itself returns before this asynchronous run,
so normal shutdown does not wait for its own activation. The supervisor still
owns the complete process tree; an exit code of zero without an accepted phase
and cleanup evidence cannot pass.

`--extensionTestsPath` is deliberately absent: the [VSCodium tag metadata](https://github.com/VSCodium/vscodium/blob/1.135.06055/upstream/stable.json)
binds this editor to VS Code commit `08d4889f9ec4a1685d257b9b95de036c8e1ce1e5`,
whose [storage options](https://github.com/microsoft/vscode/blob/08d4889f9ec4a1685d257b9b95de036c8e1ce1e5/src/vs/platform/storage/electron-main/storageMainService.ts#L107-L111)
force in-memory storage during extension tests. Such a launch cannot qualify
persisted workspace restoration across processes. No Memento is injected,
copied from the handoff oracle or repaired by the harness.
The development extension is this small runner. The target Companion is
installed from the exact VSIX, not loaded as a development extension. No mock
`vscode` provider, network model or npm dependency is used.

## Receipts and limits

The attempt must be a new direct child `RUNNER_TEMP/rg-editor-<12 hex>`.
The evidence archive contains only reduced `evidence/acceptance.json`,
`runtime-binding.json`, `semantic.json`, `wasm-build.json` and supervisor receipts.
The Rust `reproduce_wasm` builder compares two clean builds, then its
`editor` mode checks the pinned checkout, build record and saved module
against the accepted installed bytes and process cleanup. A local build
without a source commit cannot pass this step. A separate development
artifact `verified-workbench-wasm-development` contains the exact compiled
module and notices. Its producer checks the accepted source commit, the
installed bytes and cleanup flags, and the module digest before copying
from the verified output. Do not substitute a build made on a different host.
Raw editor logs, source fixtures, full inventories and
private per-profile state stay in the disposable attempt. Receipts contain
reduced metadata and bounded Companion filenames; `full_product_ready` remains false.

An accepted first phase is saved immediately after its supervisor proves owned
process cleanup, even if restart later fails. A failed host contributes only a
closed checkpoint ID, boolean progress flags, finite error code/category/operator
and assertion value types, safe integers, sizes or string hashes. Exception
messages, stacks, object fields, source text and absolute paths are excluded.
Missing, malformed or oversized private phase receipts produce a finite
unavailable diagnostic and preserve the original process failure. Partial phase
success never changes overall `accepted:false`; all three phases and the final byte
and cleanup checks remain mandatory.
Checkpoints update only the attempt's original regular, single-link acceptance
file, with identity checks and a bounded write/flush/fsync. Other input and
receipt creation stays exclusive. A terminal write failure refuses success and
cannot replace an already active host/process exception.

The installed-layout comparison includes `.vsixmanifest` with the exact bytes of
the outer VSIX `extension.vsixmanifest`. This is a source-based correction for
the [pinned editor installer](https://github.com/microsoft/vscode/blob/08d4889f9ec4a1685d257b9b95de036c8e1ce1e5/src/vs/platform/extensionManagement/node/extensionManagementService.ts#L649)
and its [prefix extraction](https://github.com/microsoft/vscode/blob/08d4889f9ec4a1685d257b9b95de036c8e1ce1e5/src/vs/base/node/zip.ts#L320),
not a positive Windows runtime receipt. Unknown files, missing files, changed
manifest bytes and other payload changes still fail. On either installed-file
inspection, `acceptance.json` records bounded relative filenames and hashes for
missing, unexpected and changed entries; it includes no file bodies or absolute
paths. Portable synthetic layout tests qualify this comparison only; actual
Windows acceptance still requires the exact-source CI receipt above.

Guard tests (portable; these do not launch Electron). The new CI job explicitly
installs the pinned tools and runs both paths before its actual runtime attempt;
the repository's default `testpaths=tests/unit` does not collect these files:

```text
python -m pip install -r requirements-test.txt
python -m pytest -q tests/integration/test_editor_workbench_archive.py tests/integration/test_editor_workbench_inputs.py
node --check scripts/verification/editor_workbench/host.cjs
node --test scripts/verification/companion_host/editor-phase.test.cjs
node --test scripts/verification/companion_host/editor-activation.test.cjs
```

Real Windows acceptance (the CI job supplies these exact artifact inputs):

```text
python scripts/verification/editor_workbench/run.py --checkout . --kit <verified-kit.zip> --build-receipt <kit-acceptance.json> --vsix <exact-companion.vsix> --expected-commit <actual-checkout-SHA> --trigger-head <event-HEAD-SHA> --output <new-owned-attempt>
```

Commit `7c5f784` accepted the complete first real Windows phase, then refused the
restored snapshot in the fresh host. Its reduced failure body was preserved.
The source-bound investigation identified the extension-test storage mode above;
the normal-window correction requires its own exact-source Windows run before
restart acceptance can be claimed.
Real kill/reconnect, complete permission revocation, manual UI and accessibility
checks, tests with a licensed platform installation, EDT and YAxUnit, and the
other IDE scenarios remain separate release gates.

The development fixture includes a base and extension with the same document,
attribute synonym and form paths. Searching by the field synonym must yield
both owners. The base event must open its own verified BSL declaration on the
second line. The subsequent manual edit, diagnostics, conflict and restart
operate on that exact module. These are synthetic Designer sources. No database
or running form is needed or qualified.

The first host checks that editing a buffer does not change the ID of the
saved module. Saving the draft must produce a new ID that survives a
conflicting edit and reopening the historical revision. After all timed
samples, `installed` reads that snapshot through the official MCP SDK and
revision 1 via the installed `draft-get` command. It checks the replacement
bytes, replays both IDs in Rust and compares them to the private editor
handoff. The reduced report exports the three distinct input IDs for the
original snapshot, draft and next snapshot. The packaging checks require
these IDs and both editor phases. This fixture does not build the configuration
on the native platform.

## Comparing editor shells without the native platform runtime

On pushes to `main` the same product workflow
also measures the pinned semantic corpus. After installed acceptance,
`compare.ps1` verifies the [Eclipse Windows updater manifest pin](https://download.eclipse.org/theia/ide/1.78.100/windows/latest.yml)
and extracts Theia IDE 1.78.100 without running its installer. VSCodium and
Theia each open a new instance of the same synthetic fixture. Both use the
same installed Companion payload, Core, BSL runtime, WebAssembly bytes and
probe. Theia loads the installed extension directory as a local plugin.
The probe measures startup, search, five opens, edit, save, reopening the
draft, diagnostics and restart. It also tests adding and removing a source
breakpoint in the editor, and counts exposed accessibility command IDs.
These separate observations do not establish DAP or screen reader support.
BSL Language Server runs in analysis mode, without an interactive LSP session.
The supervisor records peak committed memory for the job tree
and guarantees closure even without a VS Code quit command. A negative Theia
checkpoint is a comparison result only. Missing probe evidence or a failed
reference run fails the experiment. This does not qualify another supported
shell, a native debugger or human interaction. No editor binary is redistributed.

The immediate restart is always measured first. A second, isolated Theia
profile repeats the task and stays open for another 75 seconds after
diagnostics. This crosses the 60–70 second timer in
[Theia's plugin state implementation](https://github.com/eclipse-theia/theia/blob/v1.78.0/packages/plugin-ext/src/main/node/plugins-key-value-storage.ts).
The delay belongs only to this experiment. The probe captures the selection
before reading the saved draft and reports the two checks separately.
The delayed result cannot qualify immediate recovery.

After both durable restarts, `window_trial` starts two Windows process
trees with separate editor user data and the same workspace and profile.
Both must restore the prior draft. The first window publishes a source
selection. The peer must refuse both an obsolete save and an explicit reset.
It reloads the saved selection with an active dirty file in the generated
workspace. Check its text, focus and unchanged on-disk bytes before the
fixture saves it. Require a fresh third process to verify the source.
After the first verification, invoke `rentgen.reloadWorkbench` six times.
Check the active binding and text on every return. Count distinct active
document objects using weak references, departures from the initial model
and open virtual documents. Record command time and point samples of host
RSS and heap. The probe does not close tabs or force garbage collection.
Require the same reauthorized model at each step, no displacement and at
most the initial number of open virtual documents. The observation-only
baseline at `eaf1e81` did not enforce these three conditions.

The non-durable comparison also opens a second, pinned CommonModule
from the [Delivery probe](../../../rust/platform-research/fixtures/attached.bsl)
through the installed Core. In each editor the caret starts inside the
method on line 9. The public attachment command must select the connection
keyword at line 2, column 5 in that same clean document. Reopen the original
form module, verify its binding and text and continue to the draft edit.
The Rust evidence projection checks both installations, the fixed fixture
digest and cleanup. Its process peak includes the entire start trial.
This case does not load a native add-in. The durable workspace and the six
reloads use the original source bytes without this extra module.
The supervisor still owns each editor tree and records peak job memory.
Only the reduced results and artifact bindings under `navigation-*.json`
are collected. These checks cover local disk and compatible host adapters.

Both windows record the restored draft selection and whether its comparison
was requested directly, requested with preserved focus, or deferred. The peer
requires the exact active model before the first edit, after one show and at
most 2.5 seconds waiting for activation. It tracks all subsequent active
editor events through reload. A transient switch, even if undone before the
next assertion, invalidates the trial. The receipt includes activation time,
activation mode and focus checks. Keyboard focus at the OS level still needs
a separate interactive test.

For the fresh source window, record `source_layout_ms` separately from the
total `source_activation_us`, which includes that wait. A Theia startup waits
for the initial layout and a quiet interval before the first show. VSCodium
and explicit reloads use no layout wait. Retain the check for the exact active
model across a fresh Core read. Diagnostic output only permits fixed categories,
bounded delays and booleans. Never copy a path, tab title or document text.

### Two archived components in one Windows window

On `8a6e4ed` the installed [Windows editor](../../../docs/product/evidence/editor-windows-8a6e4ed.json)
displayed the same eight comparison lines as the [Linux editor](../../../docs/product/evidence/editor-review-8a6e4ed.json).
Windows used a fresh local project and two independently authorized snapshots.
Both windows returned to the original selection, hid both views on revocation,
and refused the next request. A separate Windows read succeeded after access
was restored. The analyzer ran on Linux only.

On Linux the same reader read identical bytes twice from another project
in the same registry. Both models of the first project stayed concealed.
Core checked the project scope and snapshot separately. Only the first
project was open in the editor.

On `9fff05a` the Linux editor displayed the source and eight comparison lines,
then concealed both after revocation. The [Windows run](https://github.com/DmitrL-dev/1cai-public/actions/runs/52798264177/job/163454887763)
returned `OWNED_BRIDGE_CHILD`. It produced no Windows window receipt.
A WASM replay under Node cannot establish what the Windows editor displayed.

The private `init` process now checks the exact two graph progress lines
for each fresh capture. Other diagnostics fail the check. The parent accepts
one JSON frame of at most 65,536 bytes including LF on success with empty
stderr. On failure it forwards only a known code on its own line with no
stdout. Otherwise it reports the operation and output category. It never
prints raw streams. Require both local snapshots, independent access checks,
selection restoration and two concealed views before accepting a Windows run.

### Paired Companion startup and Theia's visible file

On [`8a6e4ed`](../../../docs/product/evidence/workbench-8a6e4ed.json)
all three series ran with six pairs each. The [visible-file run](../../../docs/product/evidence/visible-theia-8a6e4ed.json)
also covered interrupted recovery and a late unsaved edit.

On [`6839a2d`](../../../docs/product/evidence/workbench-6839a2d.json)
the candidate VSIX digest changed. Only the packaged
`test/owned-review.test.cjs` changed among the 75 entries compared
with `c57655e`. The paired run stopped before the first measurement.
The new digest comes from the verified archive for that commit.
On [`c3c2221`](../../../docs/product/evidence/workbench-c3c2221.json) installed
navigation passed. Paired startup stopped before the first observation.
The candidate was bound to the package from `0871056`. The metadata picker
changed four out of 75 archive entries. This ends the series comparing
ordinary startup with the private Windows review channel inactive against
`3fefeef`.

On a push to `main` with `[editor-pairs]`, Windows runs `window_trial` in
`pairs` mode after navigation. Each of three series runs six alternating
pairs with fresh profiles. VSCodium and Theia start normally, then Theia
starts with a visible file. Compare the installed control from
`35cbba5` with the [package inspected on `78a9417`](../../../docs/product/evidence/selected-vsix-78a9417.json).
Both sides use this job's Core, WASM, editor, durable selection and workspace.
Leave the new selection command idle while measuring startup. The separate
installed phases exercise cancellation, navigation and selection after
a restart and after a source change.

Inspect `reload-pairs-packages.json` even if startup stops at the digest
check. Match each installation against its own archive. The five changed
files are `README.md`, `package.json`, `lib/views.cjs`, `lib/semantic-view.cjs`
and `test/workbench-views.test.cjs`. Ignore only installer metadata.
The manifest adds `rentgen.referencesFromSelection`, its command palette
entry and its editor context menu entry. Compare the eight observer hashes
in order, including the semantic view. Recheck the installed inventories
on every trial. A new package requires an explicit comparison.

Both sides report `source_overlap_ms` and `source_remaining_ms`. VSCodium
requires zero for both. Only the ordinary Theia series records the full
`source_layout_trace` on both sides. Rust replays the read and each layout
round, including the extra quiet interval for an empty editor (`empty_guard`).
Older artifacts with a different `control_source` may omit these observations
on the control side. A missing observation cannot stand in for zero.

Only the visible and interrupted starts load the [startup probe](visible/extension.cjs)
on `*`. It asks Theia to show the clean file saved in `nav-peer` and
observes the real editor events. Companion keeps its normal activation
event. The file must be active, visible and clean before Companion enters
restoration. A late file, a layout change before the saved source opens,
or a loss of focus fails the observation. On both sides require a layout
budget of 1,100 ms and the same verified source through six explicit reloads.
Both sides must credit the exact whole milliseconds of the initial read,
capped at 900 and strictly positive.

Within each series, match `before` and `after` by `pair`. Compare
`companion.contexts_us`, `companion.services_us`, `companion.restore_us`,
`source_activation`, `source_activation_us`, `ready_ms`, `peak_job_bytes`
and `host_rss_bytes`. The visible startup includes the additional probe.
`visible.prepare_ms` is its time until the file is confirmed. The process
group peak spans the entire trial. Host RSS is a point sample.

In one further candidate process, the source document open event triggers
a switch to a second owned file and a real `TextEditor.edit` before the
restore completes. The source must stay out of view. Require uninterrupted
focus on the edited file, the exact unsaved buffer and unchanged disk bytes
across an explicit reload of the original selection. The reload is timed
separately. This exercises the editor API. Physical keyboard input and
automatic restoration of a previous Theia session remain separate checks.

The `paired-editor-reloads` artifact includes `reload-pairs-theia-visible.json`
and `reload-pairs-theia-switch.json` on success. A rejected observation
can also produce `reload-pairs-theia-visible-failure.json` with
`accepted:false`. The job retains completed controls on failure. Partial
results cannot qualify the additional series.

An additional process starts with an empty window. The [late action](visible/late-action.cjs)
waits for the source model to open, then leaves the window empty for more
than 1,100 ms. It makes a different file active and visible before editing.
The write may start before `showTextDocument` resolves. The probe checks
the show result as well as the write, drains both before recovery and
rejects a displaced editor. Only the known Theia show rejection may be
followed by publication of the same editor. Both editor states must be observable.

The witness and independent publication recorder must both place the edit
strictly before 1,300 ms from the source open. Confirm the reversed
selection, unsaved text, original disk bytes and uninterrupted focus
through reload. Inspect `reload-pairs-theia-late-edit.json` on success or
`reload-pairs-theia-late-edit-failure.json` on rejection. The latter
can report `LATE_EDIT_WINDOW_EXCEEDED` with `edited_us`, `publication_edit_us`
and `edit_deadline_us`. A missing observation stays null. Never use a
completed host checkpoint or a normal reload as evidence of a timed edit.

### Access changes after restart

At the end of the installed Companion restart, the CLI grants a temporary
fixture principal reader and administrator permissions for the generated
project. The isolated installed library exercises that principal against the
same project state. The editor keeps its actual OS identity. This tests
membership enforcement within one test account. It does not qualify
cross-account filesystem isolation.

Require a denied historical read to invalidate source, draft, history and
document handles. Both reload and reset must refuse access. Restore membership,
read back both receipts and compare the original membership list and project
head. Reload once with a dirty file and once after explicitly saving it.
The first reload must preserve the buffer, disk bytes and focus. The second
must bind the same historical bytes to new handles. The retained module
selection must survive both denied commands.

## Reading the same 32 files through the installed Companion

A push to main with `[batch-inventory]` enables `--batch-inventory`. The
[supervisor](run.py) prepares a separate 1,024-file snapshot in the copied
runtime and pins its inputs before launching any editor. The source directory
is detached. Only two BSL modules are indexed. Both lookups around the timed
reads must reuse those two modules without rescanning.

In the restarted Windows Extension Host, the [observer](batch.cjs) loads the
client and runner from the installed extension. Six alternating pairs compare
four calls of eight XML documents with one call of 32. The timer covers the
installed `sourceBatch` call through response validation. Check every returned
text in order, reject a stale final hash and repeat a good request.

After exit, [batch.py](batch.py) rebuilds all 30 argument vectors from the
pinned inputs. Match each digest to the timed call before running any replay.
Run each call in a fresh Windows Job. Wait for the entire process tree to
exit and record the positive process count returned by the Job. The launcher
and interpreter can both contribute to that count. Check the entire response
and the immutable index. Schema 2 of `editor-batch.json` records the Host
durations, each replay's Job peak and process count, the maximum peak per
arm and the total processes per arm. These peaks exclude the editor and
describe only the replay. The public error identifies the failed stage.
Keep private profiles, commands and raw replies local.
