//! Collect the project notice and the original notices for every locked crate,
//! including build tools, proc macros and platform-specific libraries.
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::process::Command;

fn notice_name(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    ["LICENSE", "LICENCE", "COPYRIGHT", "NOTICE", "NOTICES"]
        .iter()
        .any(|prefix| {
            upper
                .strip_prefix(*prefix)
                .is_some_and(|tail| tail.is_empty() || tail.starts_with(['.', '-', '_']))
        })
}

fn notices() -> String {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let output = Command::new(env!("CARGO"))
        .current_dir(manifest)
        .args(["metadata", "--locked", "--offline", "--format-version=1"])
        .output()
        .expect("cargo metadata");
    assert!(output.status.success(), "offline metadata unavailable");
    let graph: Value = serde_json::from_slice(&output.stdout).unwrap();
    let mut crates = BTreeMap::new();
    for package in graph["packages"].as_array().unwrap() {
        let name = package["name"].as_str().unwrap();
        if package["source"].is_null() {
            assert_eq!(name, env!("CARGO_PKG_NAME"));
            continue;
        }
        let version = package["version"].as_str().unwrap();
        let root = Path::new(package["manifest_path"].as_str().unwrap())
            .parent()
            .unwrap();
        let mut files = BTreeMap::new();
        for entry in fs::read_dir(root).unwrap() {
            let entry = entry.unwrap();
            let filename = entry.file_name().into_string().unwrap();
            if notice_name(&filename) && entry.file_type().unwrap().is_file() {
                let contents = fs::read_to_string(entry.path()).unwrap();
                assert!(!contents.trim().is_empty());
                assert!(files.insert(filename, contents).is_none());
            }
        }
        assert!(!files.is_empty(), "missing notices for {name} {version}");
        assert!(crates.insert((name, version), files).is_none());
    }
    assert!(!crates.is_empty());
    let mut text = fs::read_to_string(manifest.join("../../LICENSE")).unwrap();
    for ((name, version), files) in crates {
        text.push_str(&format!("\n--- {name} {version} ---\n"));
        for (file, contents) in files {
            text.push_str(&format!("\n[{file}]\n{contents}\n"));
        }
    }
    text
}

fn main() {
    let [path]: [_; 1] = std::env::args_os()
        .skip(1)
        .collect::<Vec<_>>()
        .try_into()
        .expect("output path for NOTICES.txt");
    let text = notices();
    let mut out = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .unwrap();
    out.write_all(text.as_bytes()).unwrap();
    out.sync_all().unwrap();
}

#[test]
fn notice_files_are_separate_from_source_and_manifests() {
    for name in [
        "LICENSE",
        "LICENSE-MIT",
        "LICENSE-UNICODE",
        "COPYRIGHT",
        "NOTICE.txt",
    ] {
        assert!(notice_name(name));
    }
    for name in ["Cargo.toml", "LICENSED.rs", "README.md", "build.rs"] {
        assert!(!notice_name(name));
    }
}
