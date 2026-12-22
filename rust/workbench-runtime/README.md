# Rust workbench runtime

Development code. The Rust library scans UTF-8 BSL, binds static calls with
[workbench-index](../workbench-index/README.md) and joins literal Designer
events from Core to declarations. It uses one-based Unicode coordinates for
graph facts and zero-based editor rows. Dynamic dispatch, preprocessing and
type inference remain outside the lexical model. Rust recognizes Async and
Асинх declarations, including their call sites. The original Go lexical
scanner skips these declarations. Compare asynchronous routines separately
when using that older scanner as a reference. Ambiguous names never choose
a target. The installed Core remains responsible for access, capture and its
persistent SQLite graph.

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
list. The adapter sends UTF-8 before document normalization, only on a miss.
The Rust session holds a bounded active index and the preceding snapshot of
the same project. A fresh authorized reference for the same normalized path
and exact digest can reuse facts. Bindings are recomputed in the new scope.
A frozen tree handle can reuse a reply until the selection changes. No
source text, snapshot index or permission is persisted by this runtime.
The editor indexes opened event modules on demand. The offline project
benchmark indexes all BSL modules. The two measurements have different scope.

## Reproduce

From the repository root, use the test dependencies and the pinned toolchains
from CI. The Go scanner and fixture are independent reference paths.

~~~sh
export CARGO_TARGET_DIR="$(mktemp -d)"
manifest=rust/workbench-runtime/Cargo.toml
go -C go build -o "$CARGO_TARGET_DIR/bsl-scan" ./cmd/bsl-scan
cargo +1.92.0 test --locked --manifest-path "$manifest"
cargo +1.92.0 build --locked --release --examples --manifest-path "$manifest"
cargo +1.92.0 build --locked --release --example fixture --manifest-path rust/workbench-index/Cargo.toml
examples="$CARGO_TARGET_DIR/release/examples"
python rust/workbench-index/verify.py "$CARGO_TARGET_DIR/bsl-scan" "$examples/fixture" "$examples/oracle"
rustup target add --toolchain 1.92.0 wasm32-unknown-unknown
cargo +1.92.0 build --locked --release --lib --target wasm32-unknown-unknown --manifest-path "$manifest"
node scripts/verification/benchmark_rust_editor.cjs "$CARGO_TARGET_DIR/wasm32-unknown-unknown/release/rentgen_workbench_runtime.wasm"
~~~

For an offline load test use a trusted extracted Designer tree under
<code>$DATA/base/</code> with module files, Form.xml and owner descriptors.
The reference dataset is [BlizD/Tasks, src/cf](https://github.com/BlizD/Tasks/tree/8c2a054484eb243989825f74d56b6855c3618dfb/src/cf).
Run <code>"$examples/project" "$DATA"</code>. The example reads local files,
counts XML events, chooses the common module with the most incoming bound
cross-module calls, and alternates a one-line edit and restoration in memory.
Eight paired samples alternate execution order. Timings include hashing,
scanning and binding. File loading, XML projection, index destruction and
the comparison of every module and binding are outside the timed updates.
RSS for the process includes both indices and the input. This is a source
benchmark. It neither runs 1C nor increases installed product limits.
