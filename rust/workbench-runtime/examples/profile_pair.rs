//! GitHub Linux only. Exercise the installed CLI in fresh, unprivileged
//! containers. Profile bytes and principal IDs never enter the report.
#![forbid(unsafe_code)]

use rentgen_workbench_runtime::semantic::hash;
use serde_json::{json, Value};
use std::{
    env, fs,
    path::Path,
    process::{Command, Stdio},
};

const IMAGE: &str =
    "ubuntu@sha256:541f4bc68ba6724c7bbf055e3f8e9fd1be134f690a5521a22e7904249ed82f09";
const ACCOUNTS: [u32; 2] = [31001, 31002];

fn uuid(id: &str) -> bool {
    id.len() == 36
        && id.bytes().enumerate().all(|(i, byte)| match i {
            8 | 13 | 18 | 23 => byte == b'-',
            14 => byte == b'4',
            19 => matches!(byte, b'8' | b'9' | b'a' | b'b'),
            _ => byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase(),
        })
}

fn principal(data: &Value, uid: u32) -> Option<&str> {
    let id = data["result"]["id"].as_str()?;
    let namespace = id
        .strip_prefix("linux-local:")?
        .strip_suffix(&format!(":uid:{uid}"))?;
    let request = data["request_id"].as_str()?;
    (uuid(namespace)
        && uuid(request)
        && *data == json!({"result":{"authority":"local_os","id":id},"request_id":request}))
    .then_some(namespace)
}

fn refused(data: &Value, init: bool) -> bool {
    let Some(request) = data["error"]["request_id"].as_str() else {
        return false;
    };
    let message = if init {
        "Cannot initialize local identity; use a separate private profile directory and never overwrite an existing profile"
    } else {
        "Cannot authenticate local profile ownership; initialize a separate private identity profile explicitly"
    };
    uuid(request)
        && *data
            == json!({"error":{"code":"LOCAL_IDENTITY_UNAVAILABLE",
        "message":message,"details":{},"request_id":request}})
}

fn main() {
    assert!(cfg!(target_os = "linux") && env::var("GITHUB_ACTIONS").as_deref() == Ok("true"));
    let [source, python, libs, volume]: [String; 4] =
        env::args().skip(1).collect::<Vec<_>>().try_into().unwrap();
    assert!(hash(&volume).is_ok() && source.len() == 40);
    let root = Path::new("output/installed-linux-capture");
    let receipt: Value =
        serde_json::from_slice(&fs::read(root.join("acceptance.json")).unwrap()).unwrap();
    assert!(
        receipt["source_commit"] == source
            && receipt["installed_product_bytes_equal_checkout"] == true
            && receipt["isolated_installed_core_and_graph"] == true
    );
    let venv = root.join("environment").canonicalize().unwrap();
    assert!(venv
        .join("bin/python")
        .canonicalize()
        .unwrap()
        .starts_with(&python));
    let call = |uid: u32, owner: u32, init: bool, expect_success: bool| {
        let command = if init { "identity-init" } else { "identity" };
        let run = Command::new("docker")
            .args([
                "run",
                "--rm",
                "--pull=never",
                "--network=none",
                "--read-only",
                "--cap-drop=ALL",
                "--security-opt=no-new-privileges",
                "--pids-limit=32",
                "--memory=256m",
                "--cpus=1",
            ])
            .args(["--user", &format!("{uid}:{uid}")])
            .args(["--volume", &format!("{volume}:/tmp")])
            .args(["--volume", &format!("{python}:{python}:ro")])
            .args(["--volume", &format!("{}:/venv:ro", venv.display())])
            .args(["--volume", &format!("{libs}:/deps:ro")])
            .args(["--env", &format!("LD_LIBRARY_PATH={python}/lib:/deps")])
            .args([
                IMAGE,
                "/usr/bin/timeout",
                "--kill-after=2s",
                "20s",
                "/venv/bin/python",
                "-I",
                "-B",
                "-X",
                "utf8",
                "-m",
                "rentgen_core",
                command,
                "--identity-profile",
            ])
            .arg(format!("/tmp/profile-{owner}/identity.json"))
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let expected = if expect_success { 0 } else { 2 };
        assert!(
            run.status.code() == Some(expected)
                && run.stderr.is_empty()
                && run.stdout.len() <= 1024,
            "Unexpected CLI status at {command}, own={}, code={:?}, stderr bytes={}",
            uid == owner,
            run.status.code(),
            run.stderr.len()
        );
        let frame: Value = serde_json::from_slice(&run.stdout).expect("Invalid CLI envelope");
        if expect_success {
            Some(
                principal(&frame, uid)
                    .expect("Expected the local principal for this UID")
                    .to_owned(),
            )
        } else {
            assert!(refused(&frame, init), "Expected a bounded identity refusal");
            None
        }
    };
    let identities = ACCOUNTS.map(|uid| {
        call(uid, uid, false, false);
        call(uid, uid, true, true).unwrap()
    });
    assert!(identities[0] != identities[1]);
    for (i, uid) in ACCOUNTS.into_iter().enumerate() {
        let other = ACCOUNTS[1 - i];
        assert!(call(uid, uid, false, true).as_ref() == Some(&identities[i]));
        call(uid, other, false, false);
        call(uid, other, true, false);
        call(uid, uid, true, false);
    }
    for (uid, expected) in ACCOUNTS.into_iter().zip(identities) {
        assert!(call(uid, uid, false, true).unwrap() == expected);
    }
    println!(
        "{}",
        json!({"schema":1,"scope":"linux-installed-cli-private-profiles-v1",
        "source_commit":source,"wheel_sha256":receipt["wheel"]["sha256"],"image":IMAGE,
        "accounts":2,"distinct_namespaces":true,"fresh_container_per_call":true,
        "missing_refused":2,"foreign_read_refused":2,"foreign_init_refused":2,
        "existing_init_refused":2,"reopened_unchanged":2,"project_access_tested":false})
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_exact_cli_envelopes_qualify() {
        let id = "c5574060-5a5e-42eb-8460-6273557aa3a1";
        let mut ok = json!({"request_id":id,"result":{"authority":"local_os",
            "id":format!("linux-local:{id}:uid:31001")}});
        assert_eq!(principal(&ok, 31001), Some(id));
        assert!(principal(&ok, 31002).is_none());
        assert!(!refused(&ok, false));
        ok["result"]["authority"] = json!("local_service");
        assert!(principal(&ok, 31001).is_none());
        let mut denial = json!({"error":{"code":"LOCAL_IDENTITY_UNAVAILABLE","request_id":id,
            "details":{},"message":"Cannot authenticate local profile ownership; initialize a separate private identity profile explicitly"}});
        assert!(refused(&denial, false));
        assert!(!refused(&denial, true));
        denial["result"] = ok["result"].clone();
        assert!(!refused(&denial, false));
        assert!(principal(&denial, 31001).is_none());
    }
}
