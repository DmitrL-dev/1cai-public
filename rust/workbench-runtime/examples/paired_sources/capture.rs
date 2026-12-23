//! Build a fresh, private Linux fixture exclusively through the installed CLI.
//! The parent verifier owns the process group and the offline venv.
use super::{digest, fs, hex, json, preview_module::module, Command, Path, Stdio, Value};

pub(super) const MODULE: &str = "CommonModules/Склад/Ext/Module.bsl";
const UUID: &str = "1779fb0b-402b-4da9-ae35-b3d5c5d22fff";
pub(super) const DECLARATION: &str = "CommonModules/Склад.xml";

pub(super) fn declaration() -> String {
    format!(
        r#"<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses"><CommonModule uuid="{UUID}"><Properties><Name>Склад</Name></Properties></CommonModule></MetaDataObject>"#
    )
}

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

fn reference(snapshot: &Value, text: &str) -> Value {
    json!({"snapshot":snapshot,"layer_id":"base","relative_path":MODULE,"raw_sha256":hex(digest(text.as_bytes()))})
}

fn binding(reference: &Value, xml: &str) -> Value {
    let pin = &reference["snapshot"];
    json!({"project_id":pin["project_id"],"snapshot":pin["snapshot_id"],"path":format!("base/{MODULE}"),
        "sha256":reference["raw_sha256"],"source_format":"designer_xml","encoding":"xml",
        "object":{"path":format!("base/{DECLARATION}"),"name":"Склад","kind":"CommonModule","uuid":UUID,
            "sha256":hex(digest(xml.as_bytes()))},"owner":null})
}

pub(super) fn prepare(python: &str, root: &Path, scanner: &str, sha: &str) {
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
    let xml = declaration();
    fs::write(source.join(DECLARATION), &xml).unwrap();
    let texts = [
        module(false, false),
        module(true, false),
        module(false, true),
    ];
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
    let draft_id = "73115a9a-95e4-4829-9589-fd7f0646571a";
    let op = "f55939c3-702c-4c7d-8d12-9239a7b84d3e";
    let file = folder.join("proposal.json");
    fs::write(&file, proposal["proposal"].to_string()).unwrap();
    let mut save = selected.to_vec();
    save.extend([
        "--snapshot",
        snapshot,
        "--draft-id",
        draft_id,
        "--operation-id",
        op,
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
            && receipt["proposal_content_id"] == proposal["proposal"]["content_id"]
    );
    let second = capture(
        &texts[2],
        &first["head"],
        "e596a751-0a83-4fb3-91be-e54fa87c196f",
    );
    let incoming = reference(&second["snapshot"], &texts[2]);
    assert!(
        first["head"]["revision"] == 1
            && second["head"]["revision"] == 2
            && second["head"]["source_revision"] == 1
    );
    let header = json!({"base":binding(&original,&xml),"upstream":binding(&incoming,&xml),
        "source_ref":original,"upstream_ref":incoming,"head":second["head"],
        "draft":{"draft_id":draft_id,"revision":1,"operation_id":op,"sha256":hex(digest(texts[1].as_bytes()))},
        "proposal_content_id":receipt["proposal_content_id"],"sizes":texts.each_ref().map(String::len)});
    fs::write(folder.join("header.json"), header.to_string()).unwrap();
    fs::rename(&source, root.join("removed-source")).unwrap();
    fs::rename(&owned, root.join("removed-scanner")).unwrap();
    assert!(!source.try_exists().unwrap() && !owned.try_exists().unwrap());
}
