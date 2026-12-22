//! Rebuild the pinned editor module twice, independently of checkout names.
//! Run from a trusted checkout after Cargo has fetched the locked packages.
#![forbid(unsafe_code)]
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    env, fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Instant, SystemTime, UNIX_EPOCH},
};

const TOOLCHAIN: &str = "1.92.0";
const COMPILER: &str = "ded5c06cf21d2b93bffd5d884aa6e96934ee4234";
const TARGET: &str = "wasm32-unknown-unknown";
const LAYOUT: &str =
    "[workspace]\nmembers = [\"workbench-index\", \"workbench-runtime\"]\nresolver = \"2\"\n";
const BUILDER: &str = "workbench-runtime/examples/reproduce_wasm.rs";
const MODULE: &str = "rentgen_workbench_runtime.wasm";
const PROOF: &str = "wasm-build.json";
type Inputs = BTreeMap<String, Vec<u8>>;

fn sha(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn plain(path: &Path) -> fs::Metadata {
    let info = path.symlink_metadata().unwrap();
    assert!(!info.is_symlink(), "A build input is a symbolic link");
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        assert_eq!(
            info.file_attributes() & 0x400,
            0,
            "A build input is a reparse point"
        );
    }
    info
}

fn file(path: &Path, max: u64) -> Vec<u8> {
    let meta = plain(path);
    assert!(meta.is_file() && meta.len() <= max);
    let bytes = fs::read(path).unwrap();
    assert_eq!(bytes.len() as u64, meta.len());
    bytes
}

fn sources(dir: &Path, key: &str, inputs: &mut Inputs) {
    assert!(plain(dir).is_dir() && key.len() < 512);
    for item in fs::read_dir(dir).unwrap() {
        let item = item.unwrap();
        let child = item.path();
        let name = item.file_name().into_string().unwrap();
        let label = format!("{key}/{name}");
        if plain(&child).is_dir() {
            sources(&child, &label, inputs);
        } else {
            assert!(name.ends_with(".rs") && inputs.len() < 512);
            assert!(inputs.insert(label, file(&child, 4 << 20)).is_none());
        }
    }
}

fn inputs(root: &Path) -> Inputs {
    let rust = root.join("rust");
    assert!(plain(&rust).is_dir());
    assert!(plain(&rust.join("workbench-runtime")).is_dir());
    let mut rows = Inputs::new();
    rows.insert("Cargo.toml".into(), LAYOUT.as_bytes().to_vec());
    rows.insert(
        "Cargo.lock".into(),
        file(&rust.join("workbench-runtime/Cargo.lock"), 1 << 20),
    );
    for member in ["workbench-index", "workbench-runtime"] {
        let dir = rust.join(member);
        assert!(plain(&dir).is_dir());
        let manifest = format!("{member}/Cargo.toml");
        rows.insert(manifest.clone(), file(&rust.join(manifest), 1 << 20));
        sources(&dir.join("src"), &format!("{member}/src"), &mut rows);
        assert!(rows.contains_key(&format!("{member}/src/lib.rs")));
    }
    let builder = rust.join(BUILDER);
    assert!(plain(builder.parent().unwrap()).is_dir());
    let recipe = file(&builder, 1 << 20);
    assert!(
        recipe == include_bytes!("reproduce_wasm.rs"),
        "Recompile the build tool from this checkout"
    );
    rows.insert(BUILDER.into(), recipe);
    rows
}

fn fingerprint(files: &Inputs) -> String {
    let mut h = Sha256::new();
    for (name, raw) in files {
        h.update(name.as_bytes());
        h.update([0]);
        h.update(Sha256::digest(raw));
    }
    format!("{:x}", h.finalize())
}

fn put(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut output = fs::File::create_new(path)?;
    output.write_all(bytes)?;
    output.sync_all()
}

struct Scratch(PathBuf);
impl Scratch {
    fn create() -> Self {
        let suffix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        Self::reserve(&env::temp_dir(), suffix)
    }
    fn reserve(root: &Path, suffix: u128) -> Self {
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        #[cfg(not(unix))]
        builder.recursive(false);
        // Concurrent invocations can observe the same coarse wall clock.
        // Only a successful, exclusive directory creation grants ownership.
        for slot in 0..64 {
            let path = root.join(format!("rwb-{}-{suffix}-{slot}", std::process::id()));
            match builder.create(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("Cannot create private Cargo stage: {error}"),
            }
        }
        panic!("No free private Cargo stage")
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        if let Err(err) = fs::remove_dir_all(&self.0) {
            eprintln!("Unable to remove the private Cargo stage: {err}");
        }
    }
}

fn rust(tool: &str) -> Command {
    let mut cmd = Command::new("rustup");
    cmd.args(["run", TOOLCHAIN, tool]);
    for key in [
        "RUSTFLAGS",
        "RUSTC",
        "RUSTC_WRAPPER",
        "RUSTC_WORKSPACE_WRAPPER",
        "RUSTUP_TOOLCHAIN",
        "CARGO_BUILD_RUSTC",
        "CARGO_BUILD_RUSTC_WRAPPER",
        "CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER",
        "CARGO_BUILD_TARGET_DIR",
        "CARGO_BUILD_BUILD_DIR",
        "CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS",
    ] {
        cmd.env_remove(key);
    }
    cmd
}

fn host() -> String {
    let result = rust("rustc").arg("-vV").output().unwrap();
    assert!(result.status.success());
    let info = String::from_utf8(result.stdout).unwrap();
    let value = |key: &str| {
        info.lines()
            .find_map(|l| l.strip_prefix(key))
            .unwrap()
            .to_owned()
    };
    assert_eq!(value("release: "), TOOLCHAIN);
    assert_eq!(value("commit-hash: "), COMPILER);
    value("host: ")
}

fn cargo_home() -> PathBuf {
    let home = env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).unwrap())
                .join(".cargo")
        });
    assert!(home.is_absolute() && home.is_dir());
    home
}

fn portable(bytes: &[u8], roots: &[&Path]) -> bool {
    bytes.starts_with(b"\0asm\x01\0\0\0")
        && roots.iter().all(|root| {
            let text = root.to_str().unwrap();
            [text.to_string(), text.replace('\\', "/")]
                .iter()
                .all(|token| {
                    !token.is_empty() && memchr::memmem::find(bytes, token.as_bytes()).is_none()
                })
        })
}

fn compile(inputs: &Inputs, root: &Path) -> (Vec<u8>, u64) {
    fs::create_dir(root).unwrap();
    for (name, data) in inputs {
        if name == BUILDER {
            continue;
        }
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        put(&path, data).unwrap();
    }
    let cargo = cargo_home();
    let prefix = cargo.to_str().unwrap();
    assert!(!prefix.contains('\x1f'));
    let target = root.join("target");
    assert!(!target.try_exists().unwrap());
    let start = Instant::now();
    // One workspace keeps the sibling dependency's crate ID independent of
    // the physical source path. No target directory is shared by the pair.
    let ok = rust("cargo")
        .current_dir(root)
        .env(
            "CARGO_ENCODED_RUSTFLAGS",
            format!("-Ctarget-feature=+simd128\x1f--remap-path-prefix={prefix}=/cargo"),
        )
        .env("CARGO_HOME", &cargo)
        .env("CARGO_TARGET_DIR", &target)
        .env("CARGO_INCREMENTAL", "0")
        .env("CARGO_PROFILE_RELEASE_LTO", "thin")
        .env("CARGO_PROFILE_RELEASE_CODEGEN_UNITS", "1")
        .args([
            "build",
            "--quiet",
            "--locked",
            "--offline",
            "--release",
            "--target",
            TARGET,
            "--lib",
            "-p",
            "rentgen-workbench-runtime",
        ])
        .status()
        .unwrap();
    assert!(ok.success(), "Clean Cargo build failed");
    let us = u64::try_from(start.elapsed().as_micros()).unwrap();
    let raw = file(
        &target
            .join(TARGET)
            .join("release/rentgen_workbench_runtime.wasm"),
        32 << 20,
    );
    assert!(
        portable(&raw, &[&cargo, root]),
        "Invalid WASM header or embedded local path"
    );
    for (name, source) in inputs {
        if name != BUILDER {
            assert!(
                file(&root.join(name), 4 << 20) == *source,
                "Staged source changed"
            );
        }
    }
    (raw, us)
}

#[derive(Serialize, Deserialize, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
struct Proof {
    schema: u8,
    scope: String,
    source_commit: Option<String>,
    source_files: usize,
    input_sha256: String,
    host: String,
    target: String,
    compiler_commit: String,
    module_bytes: usize,
    module_sha256: String,
    clean_builds: [String; 2],
    cargo_elapsed_us: [u64; 2],
}

fn receipt(
    files: &Inputs,
    commit: Option<String>,
    host: String,
    a: &[u8],
    b: &[u8],
    times: [u64; 2],
) -> Proof {
    assert!(a == b, "The clean build bytes differ");
    assert!(times.iter().all(|&t| t > 0));
    Proof {
        schema: 1,
        scope: "workbench-wasm-local-rebuild-v1".into(),
        source_commit: commit,
        source_files: files.len(),
        input_sha256: fingerprint(files),
        host,
        target: TARGET.into(),
        compiler_commit: COMPILER.into(),
        module_bytes: a.len(),
        module_sha256: sha(a),
        clean_builds: [sha(a), sha(b)],
        cargo_elapsed_us: times,
    }
}

fn verify(files: &Inputs, commit: Option<String>, host: String, output: &Path) -> Proof {
    assert!(plain(output).is_dir());
    let raw = file(&output.join(MODULE), 32 << 20);
    let proof: Proof = serde_json::from_slice(&file(&output.join(PROOF), 8192)).unwrap();
    assert!(portable(&raw, &[&cargo_home()]));
    let expected = receipt(files, commit, host, &raw, &raw, proof.cargo_elapsed_us);
    assert!(
        expected == proof,
        "Build evidence does not match the module or source"
    );
    proof
}

fn editor_matches(receipt: &Value, proof: &Proof) -> bool {
    proof
        .source_commit
        .as_deref()
        .is_some_and(|sha| receipt["source_commit"] == sha)
        && receipt["artifact_bindings"]["workbench_wasm_sha256"] == proof.module_sha256
        && receipt["accepted"] == true
        && receipt["exact_source_and_installed_bytes_verified"] == true
        && receipt["all_editor_process_trees_closed"] == true
}

fn git(root: &Path) -> Command {
    let mut command = Command::new("git");
    command
        .current_dir(root)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_NO_LAZY_FETCH", "1")
        .args([
            "--no-pager",
            "--no-replace-objects",
            "-c",
            "core.fsmonitor=false",
        ]);
    command
}

// Status alone can hide changed or missing files (e.g. assume-unchanged).
// Compare the captured bytes and the full set of names to the pinned tree.
fn tracked(root: &Path, files: &Inputs, tree: &[u8]) -> bool {
    let mut expected: BTreeMap<_, _> = files
        .iter()
        .filter(|(path, _)| path.as_str() != "Cargo.toml")
        .map(|(path, data)| {
            let path = match path.as_str() {
                "Cargo.lock" => "workbench-runtime/Cargo.lock",
                other => other,
            };
            (format!("rust/{path}"), data)
        })
        .collect();
    let mut child = git(root)
        .args(["cat-file", "--batch"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut request = child.stdin.take().unwrap();
    let mut response = child.stdout.take().unwrap();
    let matches = tree
        .split(|&b| b == 0)
        .filter(|s| !s.is_empty())
        .all(|row| {
            let Some((info, name)) = std::str::from_utf8(row)
                .ok()
                .and_then(|s| s.split_once('\t'))
            else {
                return false;
            };
            let (Some(oid), Some(data)) =
                (info.strip_prefix("100644 blob "), expected.remove(name))
            else {
                return false;
            };
            if oid.len() != 40 || !oid.bytes().all(|b| b.is_ascii_hexdigit()) {
                return false;
            }
            writeln!(request, "{oid}").unwrap();
            let header = format!("{oid} blob {}\n", data.len());
            let mut buf = vec![0; header.len()];
            if response.read_exact(&mut buf).is_err() || buf != header.as_bytes() {
                return false;
            }
            buf.resize(data.len() + 1, 0);
            response.read_exact(&mut buf).is_ok() && buf.pop() == Some(b'\n') && &buf == data
        });
    drop(request);
    drop(response);
    child.wait().unwrap().success() && matches && expected.is_empty()
}

// Only a clean, tracked checkout can bind a source revision. A local test
// can exercise the same two builds with the literal "local" and no SHA.
fn revision(root: &Path, pin: &str, files: &Inputs) -> Option<String> {
    if pin == "local" {
        return None;
    }
    assert!(
        pin.len() == 40
            && pin
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    );
    let paths = [
        "rust/workbench-index/src",
        "rust/workbench-index/Cargo.toml",
        "rust/workbench-runtime/src",
        "rust/workbench-runtime/Cargo.toml",
        "rust/workbench-runtime/Cargo.lock",
        "rust/workbench-runtime/examples/reproduce_wasm.rs",
    ];
    let read = |args: &[&str], paths: &[&str]| {
        let o = git(root).args(args).args(paths).output().unwrap();
        assert!(o.status.success());
        o.stdout
    };
    assert!(
        String::from_utf8(read(&["rev-parse", "--verify", "HEAD"], &[]))
            .unwrap()
            .trim()
            == pin
    );
    assert!(
        read(
            &[
                "status",
                "--porcelain",
                "--untracked-files=all",
                "--ignored=matching",
                "--",
            ],
            &paths
        )
        .is_empty(),
        "Uncommitted workbench sources"
    );
    let tree = read(&["ls-tree", "-rz", pin, "--"], &paths);
    assert!(
        tracked(root, files, &tree),
        "Build inputs differ from the pinned Git tree"
    );
    Some(pin.to_owned())
}

fn main() {
    let args = env::args().skip(1).collect::<Vec<_>>();
    assert!(
        matches!(args.as_slice(), [_, _, _] | [_, _, _, _, _]),
        "build <pin|local> <new-output> or editor <pin> <output> <acceptance.json> <new-proof>"
    );
    let (action, pin, output) = (&args[0], &args[1], Path::new(&args[2]));
    let root = env::current_dir().unwrap();
    let original = inputs(&root);
    let commit = revision(&root, pin, &original);
    let host = host();
    match (action.as_str(), args.len()) {
        ("build", 3) => {
            assert!(!output.try_exists().unwrap());
            let scratch = Scratch::create();
            let (a, first) = compile(&original, &scratch.0.join("one"));
            let (b, second) = compile(&original, &scratch.0.join("independent two"));
            assert!(portable(&a, &[&root, &scratch.0]));
            let proof = receipt(
                &original,
                commit.clone(),
                host.clone(),
                &a,
                &b,
                [first, second],
            );
            assert!(
                inputs(&root) == original && revision(&root, pin, &original) == commit,
                "Build input changed"
            );
            fs::create_dir(output).unwrap();
            put(&output.join(MODULE), &a).unwrap();
            put(&output.join(PROOF), &serde_json::to_vec(&proof).unwrap()).unwrap();
            assert!(proof == verify(&original, commit, host, output));
            println!("{}", serde_json::to_string(&proof).unwrap());
        }
        ("editor", 5) => {
            let proof = verify(&original, commit, host, output);
            let accepted: Value =
                serde_json::from_slice(&file(Path::new(&args[3]), 2 << 20)).unwrap();
            assert!(
                editor_matches(&accepted, &proof),
                "Installed editor did not qualify this WASM"
            );
            put(Path::new(&args[4]), &serde_json::to_vec(&proof).unwrap()).unwrap();
            println!("Accepted workbench module {}", proof.module_sha256);
        }
        _ => panic!("Invalid rebuild mode"),
    }
}

#[cfg(test)]
#[path = "support/fixture_history.rs"]
mod fixture_history;

#[cfg(test)]
mod tests {
    use super::*;
    const HEADER: &[u8] = b"\0asm\x01\0\0\0";
    #[test]
    fn checkout_and_registry_paths_must_not_be_embedded() {
        for token in [r"C:\stage\one", "C:/stage/one", "/fixture/build/.cargo"] {
            let raw = [HEADER, token.as_bytes(), b"/src/lib.rs"].concat();
            assert!(!portable(
                &raw,
                &[
                    Path::new(r"C:\stage\one"),
                    Path::new("/fixture/build/.cargo")
                ]
            ));
        }
        assert!(!portable(b"wrong header", &[]));
        assert!(portable(HEADER, &[Path::new("/fixture/build/.cargo")]));
    }
    #[test]
    fn identical_clock_ticks_never_share_or_remove_another_stage() {
        let root = Scratch::create();
        let occupied = root.0.join(format!("rwb-{}-7-0", std::process::id()));
        fs::create_dir(&occupied).unwrap();
        let marker = occupied.join("marker");
        fs::write(&marker, b"retain").unwrap();
        let first = Scratch::reserve(&root.0, 7);
        let second = Scratch::reserve(&root.0, 7);
        assert_ne!(first.0, second.0);
        drop(first);
        assert!(second.0.is_dir());
        drop(second);
        assert_eq!(fs::read(marker).unwrap(), b"retain");
        assert_eq!(fs::read_dir(&root.0).unwrap().count(), 1);
    }
    #[test]
    fn a_clean_status_does_not_prove_committed_build_inputs() {
        let tmp = Scratch::create();
        let git = env::split_paths(&env::var_os("PATH").unwrap())
            .map(|p| p.join(format!("git{}", env::consts::EXE_SUFFIX)))
            .find(|p| p.is_absolute() && p.is_file())
            .unwrap();
        let repo = fixture_history::Fixture {
            root: tmp.0.clone(),
            git,
        };
        repo.init();
        let name = "rust/workbench-runtime/Cargo.lock";
        fs::create_dir_all(tmp.0.join("rust/workbench-runtime")).unwrap();
        let lock = tmp.0.join(name);
        put(&lock, b"one").unwrap();
        repo.stage(name, b"one");
        let pin = repo.commit(None);
        repo.finish(&pin);
        let mut files = Inputs::from([("Cargo.lock".into(), b"one".to_vec())]);
        let check = |src: &Inputs| revision(&tmp.0, &pin, src);
        assert_eq!(check(&files).as_deref(), Some(pin.as_str()));
        assert!(std::panic::catch_unwind(|| check(&Inputs::new())).is_err());
        repo.run(&["update-index", "--assume-unchanged", name], &[]);
        fs::write(&lock, b"two").unwrap();
        assert_eq!(repo.run(&["status", "--porcelain"], &[]), "");
        files.insert("Cargo.lock".into(), b"two".to_vec());
        assert!(std::panic::catch_unwind(|| check(&files)).is_err());
        let extra = tmp.0.join("rust/workbench-runtime/src");
        fs::create_dir(&extra).unwrap();
        fs::create_dir_all(tmp.0.join(".git/info")).unwrap();
        put(&tmp.0.join(".git/info/exclude"), b"*.rs\n").unwrap();
        put(&extra.join("ignored.rs"), b"extra").unwrap();
        files.insert("Cargo.lock".into(), b"one".to_vec());
        assert!(std::panic::catch_unwind(|| check(&files)).is_err());
    }
    #[test]
    fn source_names_and_bytes_both_matter() {
        let a = Inputs::from([("a.rs".into(), b"hello".to_vec())]);
        let b = Inputs::from([("b.rs".into(), b"hello".to_vec())]);
        let c = Inputs::from([("a.rs".into(), b"Hello".to_vec())]);
        assert_ne!(fingerprint(&a), fingerprint(&b));
        assert_ne!(fingerprint(&a), fingerprint(&c));
    }
    #[test]
    #[should_panic(expected = "The clean build bytes differ")]
    fn unequal_outputs_never_get_a_receipt() {
        receipt(
            &Inputs::new(),
            None,
            "host".into(),
            HEADER,
            b"other",
            [1, 2],
        );
    }
    #[test]
    fn reject_stale_artifacts_and_unbound_editor_receipts() {
        let tmp = Scratch::create();
        let src = Inputs::new();
        let pin = Some("c".repeat(40));
        let mut proof = receipt(&src, pin.clone(), "host".into(), HEADER, HEADER, [1, 2]);
        let module = tmp.0.join(MODULE);
        put(&module, HEADER).unwrap();
        assert_eq!(
            put(&module, b"wrong").unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        let record = tmp.0.join(PROOF);
        put(&record, &serde_json::to_vec(&proof).unwrap()).unwrap();
        let check = || verify(&src, pin.clone(), "host".into(), &tmp.0);
        assert_eq!(check(), proof);
        let ok = serde_json::json!({"source_commit":pin,"accepted":true,"exact_source_and_installed_bytes_verified":true,
            "all_editor_process_trees_closed":true,"artifact_bindings":{"workbench_wasm_sha256":sha(HEADER)}});
        assert!(editor_matches(&ok, &proof));
        for field in [
            "source_commit",
            "accepted",
            "all_editor_process_trees_closed",
            "exact_source_and_installed_bytes_verified",
            "artifact_bindings",
        ] {
            let mut bad = ok.clone();
            bad[field] = Value::Null;
            assert!(!editor_matches(&bad, &proof));
        }
        let mut other = ok.clone();
        other["artifact_bindings"]["workbench_wasm_sha256"] = Value::String("0".repeat(64));
        assert!(!editor_matches(&other, &proof));
        fs::write(&module, [HEADER, b"changed"].concat()).unwrap();
        assert!(std::panic::catch_unwind(check).is_err());
        fs::write(&module, HEADER).unwrap();
        proof.clean_builds[1] = "f".repeat(64);
        fs::write(&record, serde_json::to_vec(&proof).unwrap()).unwrap();
        assert!(std::panic::catch_unwind(check).is_err());
        proof.source_commit = None;
        assert!(!editor_matches(&ok, &proof));
    }
    #[test]
    #[cfg(unix)]
    fn reads_never_follow_a_link() {
        let tmp = Scratch::create();
        let other = tmp.0.join("other");
        put(&other, b"input").unwrap();
        let alias = tmp.0.join("alias");
        std::os::unix::fs::symlink(&other, &alias).unwrap();
        assert!(std::panic::catch_unwind(|| file(&alias, 1024)).is_err());
        assert_eq!(fs::read(other).unwrap(), b"input");
    }
}
