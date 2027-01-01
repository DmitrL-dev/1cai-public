//! Native test host for the private, synthetic Linux project created by
//! expense_retained.py. Never included in the CLI, VSIX or browser package.
//! The reader must actually get the bound module through the installed Core.
//! The fixture owner only supplies the independent membership generation.
use base64::{engine::general_purpose::STANDARD, Engine};
use rentgen_posting_core::{
    bsl,
    dap::{self, RetainedBuild},
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs, io,
    path::Path,
    process::{Command, Stdio},
};

const SCENARIO: &[u8] = include_bytes!("../fixtures/expense.json");

struct Fixture {
    python: String,
    library: String,
    pin: String,
    project: String,
    snapshot: String,
    inputs: Value,
    reader: Value,
    profile: String,
}

impl Fixture {
    fn read(&self, profile: &str, command: &str, args: &[&str]) -> Option<Value> {
        let root = std::env::current_dir().ok()?;
        let result = Command::new(&self.python)
            .args([
                "-I",
                "-B",
                "-X",
                "utf8",
                "-m",
                "rentgen_core",
                command,
                "--identity-profile",
                root.join(profile).to_str()?,
                "--registry",
                root.join("registry.sqlite3").to_str()?,
                "--project",
                &self.project,
            ])
            .args(args)
            .stdin(Stdio::null())
            .output()
            .ok()?;
        if !result.status.success()
            || !result.stderr.is_empty()
            || result.stdout.len() > 2 * 1024 * 1024
        {
            return None;
        }
        let mut envelope: Value = serde_json::from_slice(&result.stdout).ok()?;
        if envelope.as_object()?.len() != 2
            || !envelope["request_id"].is_string()
            || !envelope["result"].is_object()
        {
            return None;
        }
        Some(envelope["result"].take())
    }

    fn authorize(&self, build: &RetainedBuild<'_>) -> Option<u64> {
        let selection = &self.inputs["selection"];
        let proof = &self.inputs["proof"];
        if build.build_inputs_id != proof["build_inputs_id"].as_str()?
            || build.source_sha256 != proof["saved_sha256"].as_str()?
            || build.scenario_sha256 != format!("{:x}", Sha256::digest(SCENARIO))
            || build.step != 6
            || proof["origin"] != "snapshot"
            || !proof["revision"].is_null()
        {
            return None;
        }
        let page = self.read(
            &self.profile,
            "module-source",
            &[
                "--snapshot",
                &self.snapshot,
                "--path",
                selection["identity"]["path"].as_str()?,
                "--semantic-module",
                &self.library,
                "--semantic-sha256",
                &self.pin,
                "--semantic-cache",
                std::env::current_dir()
                    .ok()?
                    .join("reader-cache")
                    .to_str()?,
                "--verify-inputs",
            ],
        )?;
        let module = &page["module_source"];
        let source = &module["source"];
        if module["identity"] != selection["identity"]
            || module["module_input_id"] != selection["snapshot_input_id"]
            || module["verification"] != proof["verification"]
            || module["source_set"] != selection["source_set"]
            || module["materialization_allowed"] != false
            || source["ref"] != selection["source_ref"]
            || source["raw_sha256"] != build.source_sha256
            || source["encoding"] != "base64"
            || source["size_bytes"] != bsl::embedded_module().len()
            || STANDARD.decode(source["data"].as_str()?).ok()?.as_slice()
                != bsl::embedded_module().as_bytes()
        {
            return None;
        }
        let list = self.read("profile/identity.json", "membership-list", &[])?;
        if list["project_id"] != self.project
            || !list["next_after"].is_null()
            || !list["memberships"]
                .as_array()?
                .contains(&json!({"principal":self.reader,"permissions":["project:read"]}))
        {
            return None;
        }
        list["revision"].as_u64()
    }
}

fn main() {
    let [python, library, pin, profile]: [String; 4] = std::env::args()
        .skip(1)
        .collect::<Vec<_>>()
        .try_into()
        .expect("test host inputs");
    assert!(
        cfg!(target_os = "linux")
            && Path::new(&python).is_absolute()
            && Path::new(&library).is_absolute()
            && Path::new(&profile).is_absolute()
    );
    assert_eq!(
        format!("{:x}", Sha256::digest(fs::read(&library).unwrap())),
        pin
    );
    let data = |p: &str| serde_json::from_slice::<Value>(&fs::read(p).unwrap()).unwrap();
    let inputs = data("admitted.json");
    let reader = data("reader.json");
    let reference = &inputs["selection"]["source_ref"]["snapshot"];
    let fixture = Fixture {
        python,
        library,
        pin,
        project: reference["project_id"].as_str().unwrap().into(),
        snapshot: reference["snapshot_id"].as_str().unwrap().into(),
        inputs,
        reader,
        profile,
    };
    let answer = dap::serve_retained(
        SCENARIO,
        6,
        &mut io::stdin().lock(),
        &mut io::stdout().lock(),
        |pins| fixture.authorize(pins),
    );
    if let Err(code) = answer {
        eprintln!("{code}");
        std::process::exit(2)
    }
}
