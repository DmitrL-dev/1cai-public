//! Build one ABI3 module in a new directory on a hosted Linux runner.
//! The control is used only by the two-checkout measurement.
#![forbid(unsafe_code)]

use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

const SOURCE: &str = "/rentgen/rust";
const REGISTRY: &str = "/cargo/registry";
const MANIFEST: &str = "rust/semantic-core/Cargo.toml";
const MODULE: &str = "release/lib_rentgen_semantic.so";
// Cargo hashes a path dependency relative to its workspace only when the
// package lives below that root. Keep the four dependencies as non-members
// so their optional and development dependencies do not alter Cargo.lock.
const WORKSPACE: &str = r#"[workspace]
members = ["semantic-core"]
exclude = ["input-core", "platform-research", "workbench-index", "workbench-runtime"]
resolver = "2"
"#;
const CRATES: [&str; 5] = [
    "semantic-core",
    "input-core",
    "platform-research",
    "workbench-index",
    "workbench-runtime",
];

fn copy_file(from: &Path, to: &Path) -> io::Result<()> {
    let info = from.symlink_metadata()?;
    if !info.is_file() || info.len() > 4 * 1024 * 1024 {
        return Err(io::Error::other("invalid source file"));
    }
    let raw = fs::read(from)?;
    fs::write(to, &raw)?;
    if raw != fs::read(to)? {
        return Err(io::Error::other("source copy mismatch"));
    }
    Ok(())
}

fn copy_sources(from: &Path, to: &Path) -> io::Result<()> {
    if !from.symlink_metadata()?.is_dir() {
        return Err(io::Error::other("invalid source directory"));
    }
    fs::create_dir(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let out = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_sources(&entry.path(), &out)?;
        } else if entry.path().extension().is_some_and(|ext| ext == "rs") {
            copy_file(&entry.path(), &out)?;
        } else {
            return Err(io::Error::other("unexpected input in crate source"));
        }
    }
    Ok(())
}

fn prepare_workspace(root: &Path, target: &Path) -> io::Result<PathBuf> {
    let stage = target.join("sources");
    fs::create_dir(&stage)?;
    for name in CRATES {
        let from = root.join(name);
        if !from.symlink_metadata()?.is_dir() {
            return Err(io::Error::other("invalid crate directory"));
        }
        let to = stage.join(name);
        fs::create_dir(&to)?;
        copy_file(&from.join("Cargo.toml"), &to.join("Cargo.toml"))?;
        copy_sources(&from.join("src"), &to.join("src"))?;
    }
    copy_file(
        &root.join("semantic-core/build.rs"),
        &stage.join("semantic-core/build.rs"),
    )?;
    copy_file(
        &root.join("semantic-core/Cargo.lock"),
        &stage.join("Cargo.lock"),
    )?;
    fs::write(stage.join("Cargo.toml"), WORKSPACE)?;
    stage.canonicalize()
}

fn prefix(path: &Path) -> Result<&str, &'static str> {
    let text = path.to_str().ok_or("non-UTF8 build path")?;
    if !path.is_absolute() || text.contains('=') || text.chars().any(char::is_control) {
        return Err("invalid build path");
    }
    Ok(text)
}

fn flags(source: &str, registry: &str) -> String {
    format!("--remap-path-prefix={source}={SOURCE}\x1f--remap-path-prefix={registry}={REGISTRY}")
}

fn occurrences(bytes: &[u8], path: &str) -> usize {
    let mut needle = path.as_bytes().to_vec();
    needle.push(b'/');
    bytes.windows(needle.len()).filter(|s| *s == needle).count()
}

fn inspect(
    bytes: &[u8],
    source: &str,
    registry: &str,
    control: bool,
) -> Result<[usize; 4], &'static str> {
    let counts = [source, registry, SOURCE, REGISTRY].map(|p| occurrences(bytes, p));
    let [raw_src, raw_deps, mapped_src, mapped_deps] = counts;
    let valid = if control {
        raw_src > 0 && raw_deps > 0 && mapped_src == 0 && mapped_deps == 0
    } else {
        raw_src == 0
            && raw_deps == 0
            && mapped_deps > 0
            && (mapped_src > 0 || occurrences(bytes, "workbench-runtime/src") > 0)
    };
    if valid {
        Ok(counts)
    } else {
        Err("unexpected checkout or dependency path in the Linux module")
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = env::args_os().skip(1);
    let target = PathBuf::from(args.next().ok_or("missing target directory")?);
    let (control, stage) = match args.next() {
        None => (false, true),
        Some(arg) if arg == "--measure-control" => (true, false),
        Some(arg) if arg == "--measure-prefixes" => (false, false),
        _ => return Err("unknown build option".into()),
    };
    if args.next().is_some() || !target.is_absolute() || !Path::new(MANIFEST).is_file() {
        return Err("expected an absolute target and checkout root".into());
    }
    for key in [
        "RUSTFLAGS",
        "CARGO_BUILD_RUSTFLAGS",
        "CARGO_ENCODED_RUSTFLAGS",
        "CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS",
    ] {
        if env::var_os(key).is_some_and(|v| !v.is_empty()) {
            return Err(format!("unexpected compiler flags in {key}").into());
        }
    }
    let home = match env::var_os("CARGO_HOME") {
        Some(p) => PathBuf::from(p),
        None => PathBuf::from(env::var_os("HOME").ok_or("missing HOME")?).join(".cargo"),
    };
    let root = env::current_dir()?.join("rust").canonicalize()?;
    let crates = home.canonicalize()?.join("registry");
    fs::create_dir(&target)?;
    let sources = if stage {
        prepare_workspace(&root, &target)?
    } else {
        root.clone()
    };
    let source = prefix(&sources)?;
    let registry = prefix(&crates)?;
    let mut command = Command::new("cargo");
    command
        .args([
            "+1.92.0",
            "build",
            "--release",
            "--locked",
            "--manifest-path",
        ])
        .arg(sources.join("semantic-core/Cargo.toml"))
        .arg("--target-dir")
        .arg(&target)
        .env("PYO3_BUILD_EXTENSION_MODULE", "1");
    if !control {
        command.env("CARGO_ENCODED_RUSTFLAGS", flags(source, registry));
    }
    if !command.status()?.success() {
        return Err("cargo build failed".into());
    }
    let path = target.join(MODULE);
    let meta = path.symlink_metadata()?;
    if !meta.is_file() || !(1..=32 * 1024 * 1024).contains(&meta.len()) {
        return Err("invalid Linux module".into());
    }
    let bytes = fs::read(path)?;
    if stage
        && (occurrences(&bytes, prefix(&root)?) > 0 || occurrences(&bytes, prefix(&target)?) > 0)
    {
        return Err("absolute checkout or staging path in the rebuilt module".into());
    }
    let [checkout, cargo, mapped_source, mapped_registry] =
        inspect(&bytes, source, registry, control)?;
    println!(
        concat!(
            "{{\"control\":{},\"workspace\":{},\"local_sources\":{},\"bytes\":{},\"checkout\":{},\"cargo\":{},",
            "\"mapped_source\":{},\"mapped_registry\":{}}}"
        ),
        control,
        stage,
        occurrences(&bytes, "workbench-runtime/src"),
        bytes.len(),
        checkout,
        cargo,
        mapped_source,
        mapped_registry
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn separate_arguments_with_spaces_and_reject_ambiguous_prefixes() {
        let source = prefix(Path::new("/long name/рентген/rust")).unwrap();
        let roots = flags(source, "/other folder/registry");
        assert_eq!(
            roots.split('\x1f').collect::<Vec<_>>(),
            [
                "--remap-path-prefix=/long name/рентген/rust=/rentgen/rust",
                "--remap-path-prefix=/other folder/registry=/cargo/registry",
            ]
        );
        for invalid in ["relative", "/new\nline", "/a\x1fb", "/with=equals"] {
            assert!(prefix(Path::new(invalid)).is_err());
        }
    }

    #[test]
    fn distinguish_raw_and_normalized_paths_in_binary_data() {
        let a = b"\0/a/rust/mod.rs\xff/a/rust/sub/file.rs\0/b/registry/x.rs";
        let b = b"\0/rentgen/rust/mod.rs\xff/cargo/registry/x.rs\0/a/rust-other/mod.rs";
        let check = |bytes: &[u8], raw| inspect(bytes, "/a/rust", "/b/registry", raw);
        assert_eq!(check(a, true), Ok([2, 1, 0, 0]));
        assert_eq!(check(b, false), Ok([0, 0, 1, 1]));
        assert!(check(a, false).is_err());
        assert!(check(b, true).is_err());
    }

    #[test]
    fn relative_position_of_all_local_dependencies_is_fixed_and_locked() {
        let root = Path::new("rust");
        let target = env::temp_dir();
        let target = target.join(format!("rentgen-fixture-{}", std::process::id()));
        fs::create_dir(&target).unwrap();
        let stage = prepare_workspace(root, &target).unwrap();
        assert!(prepare_workspace(root, &target).is_err());
        for name in CRATES {
            let file = format!("{name}/src/lib.rs");
            assert_eq!(
                fs::read(root.join(&file)).unwrap(),
                fs::read(stage.join(&file)).unwrap()
            );
        }
        assert_eq!(
            fs::read(root.join("semantic-core/Cargo.lock")).unwrap(),
            fs::read(stage.join("Cargo.lock")).unwrap()
        );
        let bytes = b"workbench-runtime/src/a.rs\0/cargo/registry/b.rs";
        assert!(inspect(bytes, "/checkout", "/home/registry", false).is_ok());
    }

    #[test]
    fn refuse_partial_mapping_and_missing_evidence() {
        for suffix in ["/a/rust/leak.rs", "/b/registry/leak.rs"] {
            let bytes = format!("/rentgen/rust/a.rs\0/cargo/registry/b.rs\0{suffix}");
            assert!(inspect(bytes.as_bytes(), "/a/rust", "/b/registry", false).is_err());
        }
        for control in [false, true] {
            assert!(inspect(b"", "/a/rust", "/b/registry", control).is_err());
        }
    }
}
