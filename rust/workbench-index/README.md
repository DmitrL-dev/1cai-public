# Incremental workbench bindings

Development library for the static BSL call graph and separate dynamic
candidates. No external dependencies,
disk access, shell or runtime service. The installed Core still uses the full
SQLite graph. This library has no authority to admit files or grant access.

## Contract

* Supply **complete, already validated** module facts. Use the existing
  `source_key` and `identifier_key` normalization and the common receiver from
  `source_metadata`. A module key includes the layer and the entire path.
  The digest covers the exact source bytes. Never infer identity from a display
  name. The wrapper must limit raw bytes, identifiers and scanner input before
  allocation. Library limits count modules and normalized definitions plus
  call sites and dynamic observations. Peak bytes are measured separately.
* Allocate a fresh scope for each index lifetime, binding the project, working
  copy, format, analyzer and normalization versions. A new owner or changed
  context requires rebuilding. The caller binds each returned generation to the
  corresponding snapshot. A generation alone is not a persistent snapshot ID.
* Apply a complete change set with the exact prior revision. A move removes
  the old key and supplies the new one in the same change set. Missing keys in
  the change set mean unchanged. A module with zero declarations is still a
  module. Unknown deletions and changed facts under an identical source digest
  at the same path are refused.
* Each answer corresponds by ordinal to a site of the same module. Local calls
  bind within the module. Qualified calls need a unique common module and a
  unique exported declaration. Missing, duplicate, non-exported, computed and
  unsupported targets stay distinct. No type inference or preprocessing is
  claimed. The reverse map includes currently unresolved qualified calls.
* One shared origin per module revision records its path and digest. An
  unchanged caller can reuse bindings outside the set of changed receivers.
  Single providers and single readers are stored inline. A second distinct
  path creates an ordered set that shrinks back on removal. Each module
  owns its binding array alongside the facts.
  Update.sites counts visited sites, including Update.reused_bindings.
  Index::candidate checks the current revision and resolves an observation on
  demand. A candidate never becomes a static edge. See the [native snapshot
  client](../workbench-runtime/SEMANTIC.md) for persistence and query semantics.
* The single writer resolves edits and affected callers against an overlay,
  checks cancellation before commit and swaps in the changed records under
  exclusive access. Validation, version mismatch, limit or cancellation errors
  leave the prior view intact. Callers must recheck rights and freshness when
  disclosing results. This is an in-memory update, with no crash recovery or
  durable publication. Lookup is valid only at the current revision.

## Reproduction

From the repository root with test dependencies, pinned Rust and Go installed,
set OUT to a dedicated absolute directory. Use the repository's Go scanner.

```sh
go -C go build -o "$OUT/bsl-scan" ./cmd/bsl-scan
export CARGO_TARGET_DIR="$OUT/index-target"
cargo +1.92.0 test --locked --offline --manifest-path rust/workbench-index/Cargo.toml
cargo +1.92.0 build --locked --offline --release --examples --manifest-path rust/workbench-index/Cargo.toml
python rust/workbench-index/verify.py "$OUT/bsl-scan" "$CARGO_TARGET_DIR/release/examples/fixture"
"$CARGO_TARGET_DIR/release/examples/measure"
```

The fixture driver is for trusted, synthetic test data only. It runs strict Go
scanning, validates coverage and physical spans, and compares each call's source,
line, column, resolved path and line or unresolved reason against a fresh Core
SQLite graph at each edit. The fixture still scans the entire project. The
incremental step starts after the changed facts have been identified.

The separate measurement uses 4,000, 20,000 and 36,000 synthetic modules. In a ring,
each module calls its neighbor. In a hub, all modules call the same method.
One method toggles visibility. Each row records graph shape, module count,
sample, full build ns, incremental update ns, rebound modules and rebound sites.
One warmup, ten alternating pairs. Setup, assembly of facts, comparison, and
destruction of the full index are outside the timers. The output must agree for
every module on every pass. This benchmark does not change capture limits or
measure end-to-end editor latency or real ERP data.
