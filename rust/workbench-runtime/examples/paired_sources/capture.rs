//! Build a fresh, private Linux fixture exclusively through the installed CLI.
//! The parent verifier owns the process group and the offline venv.
use super::{
    digest, fs, hex, json,
    preview_fixture::{self, declaration, reference, DECLARATION, DRAFT_ID, MODULE, OPERATION_ID},
    Command, Path, Stdio, Value,
};

fn cli(python: &str, root: &Path, command: &str, args: &[&str], recovery: Option<&Value>) -> Value {
    installed(python, root, "profile", command, args, recovery, None)
}

pub(super) fn installed(
    python: &str,
    root: &Path,
    profile: &str,
    command: &str,
    args: &[&str],
    recovery: Option<&Value>,
    denial: Option<&str>,
) -> Value {
    assert!(matches!(profile, "profile" | "reader"));
    assert!(denial.is_none() || recovery.is_none());
    let result = Command::new(python)
        .current_dir(root)
        .args([
            "-I",
            "-B",
            "-X",
            "utf8",
            "-m",
            "rentgen_core",
            command,
            "--identity-profile",
        ])
        .arg(root.join(profile).join("identity.json"))
        .args(args)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    if let Some(code) = denial {
        assert!(
            result.status.code() == Some(2)
                && result.stderr.is_empty()
                && super::access::denied(&result.stdout, code),
            "Expected {code} at {command}"
        );
        return Value::Null;
    }
    assert!(
        result.status.success() && result.stdout.len() <= 2 * 1024 * 1024 + 1,
        "Installed fixture failed at {command}"
    );
    if let Some(expected) = recovery {
        assert!(result.stderr.len() <= 16384);
        let mut lines = std::str::from_utf8(&result.stderr).unwrap().lines();
        let doc: Value = serde_json::from_str(lines.next().unwrap()).unwrap();
        assert!(doc["recovery"] == *expected);
        assert!(lines.eq([
            "[stage] reading source identity and declarations ...",
            "[bind] retaining calls and resolving bounded static targets ..."
        ]));
    } else {
        assert!(
            result.stderr.is_empty(),
            "Unexpected fixture diagnostic from {command}"
        );
    }
    let mut envelope: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert!(
        envelope["result"].is_object()
            && envelope["request_id"].is_string()
            && envelope.as_object().unwrap().len() == 2
    );
    envelope["result"].take()
}

pub(super) fn prepare(
    python: &str,
    root: &Path,
    scanner: &str,
    sha: &str,
    three: bool,
) -> Option<Value> {
    assert!(cfg!(target_os = "linux") && root.is_absolute() && Path::new(python).is_absolute());
    let scanner = Path::new(scanner);
    assert!(
        scanner.is_absolute()
            && !scanner.is_symlink()
            && hex(digest(&fs::read(scanner).unwrap())) == sha
    );
    let mut builder = fs::DirBuilder::new();
    builder.recursive(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(root).unwrap();
    let owned = root.join("bsl-scan");
    fs::copy(scanner, &owned).unwrap();
    assert_eq!(hex(digest(&fs::read(&owned).unwrap())), sha);
    let folder = root.join("preview");
    fs::create_dir(&folder).unwrap();
    let source = root.join("source");
    fs::create_dir_all(source.join(MODULE).parent().unwrap()).unwrap();
    fs::write(source.join(DECLARATION), declaration()).unwrap();
    let texts = preview_fixture::texts();
    for (name, text) in ["base", "current", "upstream"].into_iter().zip(&texts) {
        fs::write(folder.join(name), text).unwrap();
    }
    let registry = root.join("registry.sqlite3");
    let registry = registry.to_str().unwrap();
    let invoke = |name: &str, args: &[&str]| cli(python, root, name, args, None);
    invoke("identity-init", &[]);
    invoke("registry-init", &["--registry", registry]);
    let registration = invoke(
        "project-register",
        &[
            "--registry",
            registry,
            "--source-root",
            source.to_str().unwrap(),
            "--state-root",
            root.join("state").to_str().unwrap(),
            "--name",
            "Preview fixture",
            "--source-format",
            "designer_xml",
        ],
    );
    let project = registration["project_id"].as_str().unwrap();
    let selected = ["--registry", registry, "--project", project];
    let layer = invoke("layers-get", &selected);
    assert!(layer["revision"] == 1 && layer["layers"][0]["source_format"] == "designer_xml");
    let initial = invoke("project-head", &selected);
    assert!(
        initial["snapshot"].is_null()
            && initial["revision"] == 0
            && initial["source_revision"] == 1
    );
    let capture = |text: &str, head: &Value, operation: &str| {
        fs::write(source.join(MODULE), text).unwrap();
        let file = folder.join(format!("head-{operation}.json"));
        fs::write(&file, head.to_string()).unwrap();
        let mut args = selected.to_vec();
        args.extend([
            "--operation-id",
            operation,
            "--expected-head-json",
            file.to_str().unwrap(),
            "--scanner",
            owned.to_str().unwrap(),
            "--scanner-sha256",
            sha,
        ]);
        let publication = cli(
            python,
            root,
            "capture",
            &args,
            Some(&json!({"operation_id":operation,"expected_head":head})),
        );
        assert!(
            publication["publication"] == "committed"
                && publication["operation_id"] == operation
                && publication["head"]["snapshot"] == publication["snapshot"]
                && publication["head"] == invoke("project-head", &selected)
        );
        let mut receipt = selected.to_vec();
        receipt.extend(["--operation-id", operation]);
        assert!(publication == invoke("publication-receipt", &receipt));
        publication
    };
    let first = capture(&texts[0], &initial, "76868ff9-2e2b-486e-81ec-67532fad7902");
    let original = reference(&first["snapshot"], &texts[0]);
    let file = folder.join("ref.json");
    fs::write(&file, original.to_string()).unwrap();
    let snapshot = first["snapshot"]["snapshot_id"].as_str().unwrap();
    let mut create = selected.to_vec();
    let current = folder.join("current");
    create.extend([
        "--snapshot",
        snapshot,
        "--source-ref-json",
        file.to_str().unwrap(),
        "--replacement-file",
        current.to_str().unwrap(),
    ]);
    let proposal = invoke("proposal-create", &create);
    let file = folder.join("proposal.json");
    fs::write(&file, proposal["proposal"].to_string()).unwrap();
    let mut save = selected.to_vec();
    save.extend([
        "--snapshot",
        snapshot,
        "--draft-id",
        DRAFT_ID,
        "--operation-id",
        OPERATION_ID,
        "--expected-revision",
        "0",
        "--proposal-json",
        file.to_str().unwrap(),
        "--title",
        "Two edits",
    ]);
    let receipt = invoke("draft-save", &save);
    assert!(
        receipt["source_ref"] == original
            && receipt["revision"] == 1
            && receipt["draft_id"] == DRAFT_ID
            && receipt["operation_id"] == OPERATION_ID
            && receipt["proposal_content_id"] == proposal["proposal"]["content_id"]
    );
    // Capture exactly the saved bytes in a separate immutable generation.
    // The draft remains bound to the first capture, including its original receipt.
    let current = three.then(|| {
        capture(
            &texts[1],
            &first["head"],
            "c627a452-00c2-41bd-b7d5-643283330edd",
        )
    });
    let previous = current.as_ref().unwrap_or(&first);
    let second = capture(
        &texts[2],
        &previous["head"],
        "e596a751-0a83-4fb3-91be-e54fa87c196f",
    );
    assert!(
        first["head"]["revision"] == 1
            && previous["head"]["revision"] == 1 + u64::from(three)
            && second["head"]["revision"] == 2 + u64::from(three)
            && second["head"]["source_revision"] == 1
    );
    let header = preview_fixture::header(
        &first["snapshot"],
        &second["head"],
        &receipt["proposal_content_id"],
        &texts,
    );
    fs::write(folder.join("header.json"), header.to_string()).unwrap();
    fs::rename(&source, root.join("removed-source")).unwrap();
    fs::rename(&owned, root.join("removed-scanner")).unwrap();
    assert!(!source.try_exists().unwrap() && !owned.try_exists().unwrap());
    current.map(|entry| {
        let pin = &entry["snapshot"];
        assert!(pin != &first["snapshot"] && pin != &second["snapshot"]);
        assert_eq!(pin["project_id"], project);
        pin.clone()
    })
}
