//! Re-open an already indexed selection across two real local profiles.
//! Both profiles belong to the runner UID. Only capture::prepare's new,
//! private test project is used. Nothing from either profile is exported.
use super::{capture::installed, digest, fs, hex, json, measure, Engine, Path, Value, STANDARD};
#[path = "access/documents.rs"]
mod documents;
#[path = "access/snapshots.rs"]
mod snapshots;

pub(super) fn denied(bytes: &[u8], code: &str) -> bool {
    let message = match code {
        "PROJECT_FORBIDDEN" => "Project permissions are insufficient",
        "SEMANTIC_MODULE_UNAVAILABLE" => "Expected the pinned Rust semantic module",
        "MEMBERSHIP_CONFLICT" => "Project access changed",
        "MEMBERSHIP_SELF_LOCKOUT" => "An administrator cannot remove its own access",
        "GIT_TREE_MISMATCH" => "A retained source or layer does not match the specified Git tree",
        "GIT_PLAN_CURSOR_INVALID" => "Expected a continuation of the same verified plan",
        _ => return false,
    };
    if bytes.len() > 512 {
        return false;
    }
    let Ok(frame) = serde_json::from_slice::<Value>(bytes) else {
        return false;
    };
    let Some(id) = frame["error"]["request_id"].as_str() else {
        return false;
    };
    id.len() == 36
        && id.bytes().enumerate().all(|(i, c)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                c == b'-'
            } else {
                c.is_ascii_hexdigit()
            }
        })
        && frame == json!({"error":{"code":code,"message":message,"request_id":id,"details":{}}})
}

pub(super) fn cache_digest(dir: &Path) -> [u8; 32] {
    let mut files = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|p| p.extension().is_some_and(|s| s == "rgs"));
    let file = files.next().unwrap();
    assert!(files.next().is_none() && file.symlink_metadata().unwrap().is_file());
    let bytes = fs::read(file).unwrap();
    assert!(!bytes.is_empty());
    digest(&bytes)
}

pub(super) fn profiles(python: &str, root: &Path) -> (Value, Value) {
    let run = |profile, command| installed(python, root, profile, command, &[], None, None);
    let owner = run("profile", "identity");
    let reader = run("reader", "identity-init");
    assert!(reader == run("reader", "identity") && reader != owner);
    let uid = |value: &Value| {
        assert!(value["authority"] == "local_os");
        let id = value["id"].as_str().unwrap();
        assert!(id.starts_with("linux-local:"));
        id.split_once(":uid:").unwrap().1.parse::<u32>().unwrap()
    };
    assert_eq!(uid(&owner), uid(&reader));
    (owner, reader)
}

pub(super) fn verify(
    python: &str,
    root: &Path,
    header: &Value,
    input: &Value,
    cache: &Path,
    library: &str,
    sha: &str,
) -> Value {
    assert!(
        cfg!(target_os = "linux")
            && !root.join("source").try_exists().unwrap()
            && !root.join("bsl-scan").try_exists().unwrap()
    );
    let registry = root.join("registry.sqlite3");
    let project = header["base"]["project_id"].as_str().unwrap();
    let selected = [
        "--registry",
        registry.to_str().unwrap(),
        "--project",
        project,
    ];
    let run = |profile, command, args: &[&str], code| {
        installed(python, root, profile, command, args, None, code)
    };
    let (owner, reader) = profiles(python, root);
    let write = |name: &str, row: &Value| {
        let path = root.join("preview").join(name);
        assert!(!path.try_exists().unwrap());
        fs::write(&path, row.to_string()).unwrap();
        path.into_os_string().into_string().unwrap()
    };
    let target = write("target.json", &reader);
    let principal = write("owner.json", &owner);
    let read = json!(["project:read"]);
    let permissions = write("read.json", &read);
    let listing = || run("profile", "membership-list", &selected, None);
    let initial = listing();
    assert!(
        initial["memberships"].as_array().unwrap().len() == 1
            && initial["memberships"][0]["principal"] == owner
    );
    let start = initial["revision"].as_u64().unwrap();
    let operation = |n| format!("d22399c8-87ff-4a55-8fc7-8825af24{n:04}");
    let change = |path: &str, set, step: u64, nonce, denial| {
        let revision = (start + step).to_string();
        let id = operation(nonce);
        let mut args = selected.to_vec();
        args.extend([
            "--principal-json",
            path,
            "--operation-id",
            &id,
            "--expected-revision",
            &revision,
        ]);
        let cmd = if set {
            args.extend(["--permissions-json", &permissions]);
            "membership-set"
        } else {
            "membership-revoke"
        };
        let receipt = run("profile", cmd, &args, denial);
        if denial.is_none() {
            let mut query = selected.to_vec();
            query.extend(["--operation-id", &id]);
            assert!(
                receipt == run("profile", "membership-receipt", &query, None)
                    && receipt["project_id"] == project
                    && receipt["operation_id"] == id
                    && receipt["actor"] == owner
                    && receipt["target"] == reader
                    && receipt["outcome"] == "committed"
                    && receipt["changed"] == true
                    && receipt["revision"] == start + step + 1
                    && receipt[if set { "after" } else { "before" }] == read
                    && receipt[if set { "before" } else { "after" }].is_null()
            );
        }
        receipt
    };
    let module = [
        "--snapshot",
        header["base"]["snapshot"].as_str().unwrap(),
        "--path",
        header["base"]["path"].as_str().unwrap(),
        "--semantic-cache",
        cache.to_str().unwrap(),
        "--semantic-module",
        library,
        "--semantic-sha256",
        sha,
    ];
    let draft = [
        "--draft-id",
        header["draft"]["draft_id"].as_str().unwrap(),
        "--revision",
        "1",
    ];
    // The timed loop ends on the upstream snapshot. Pin the base page once
    // before testing a reader, so no snapshot switch can rewrite the index.
    let mut warm = selected.to_vec();
    warm.extend(module);
    assert!(
        run("profile", "module-source", &warm, None)["module_source"]["module_input_id"] == *input
    );
    let digest_before = cache_digest(cache);
    let reference = write("checkpoint-ref.json", &header["source_ref"]);
    let snapshots = snapshots::Snapshots {
        python,
        root,
        selected: &selected,
        header,
        library,
        sha,
        reference: &reference,
    };
    let drafts = snapshots.verify_drafts();
    let refused = || {
        snapshots.refuse();
        for (command, extra) in [
            ("module-source", module.as_slice()),
            ("draft-get", draft.as_slice()),
        ] {
            let mut args = selected.to_vec();
            args.extend_from_slice(extra);
            run("reader", command, &args, Some("PROJECT_FORBIDDEN"));
        }
        assert_eq!(digest_before, cache_digest(cache));
    };
    let accepted = || {
        let identity = root.join("reader/identity.json");
        let mut common = selected.to_vec();
        common.extend(["--identity-profile", identity.to_str().unwrap()]);
        let (time, rss, row) = measure(python, "installed", "module-source", &common, &module);
        let page = &row["module_source"];
        let source = &page["source"];
        let content = STANDARD.decode(source["data"].as_str().unwrap()).unwrap();
        assert!(
            page["module_input_id"] == *input
                && page["identity"] == header["base"]
                && source["ref"] == header["source_ref"]
                && source["raw_sha256"] == hex(digest(&content))
                && content == fs::read(root.join("preview/base")).unwrap()
        );
        let mut args = selected.to_vec();
        args.extend(draft);
        let saved = run("reader", "draft-get", &args, None);
        let bytes = STANDARD
            .decode(saved["proposal"]["replacement"]["base64"].as_str().unwrap())
            .unwrap();
        assert!(
            saved["receipt"]["operation_id"] == header["draft"]["operation_id"]
                && saved["receipt"]["revision"] == 1
                && saved["receipt"]["source_ref"] == header["source_ref"]
                && bytes == fs::read(root.join("preview/current")).unwrap()
        );
        run(
            "reader",
            "membership-list",
            &selected,
            Some("PROJECT_FORBIDDEN"),
        );
        assert!(run("reader", "project-head", &selected, None) == header["head"]);
        let pinned = snapshots.verify_read(source);
        json!({"elapsed_us":time,"peak_rss_bytes":rss,"module_input_id":input,"draft_sha256":hex(digest(&bytes)),
            "pinned_source_sha256":pinned})
    };
    refused();
    change(&principal, false, 0_u64, 5, Some("MEMBERSHIP_SELF_LOCKOUT"));
    let grant = change(&target, true, 0, 1, None);
    let first = accepted();
    let mut old_view = documents::View::open(&snapshots);
    change(&target, false, 0, 6, Some("MEMBERSHIP_CONFLICT"));
    change(&target, false, 1, 2, None);
    old_view.denied(&snapshots);
    refused();
    assert!(grant == change(&target, true, 0, 1, None) && listing()["revision"] == start + 2);
    refused();
    change(&target, true, 2, 3, None);
    let second = accepted();
    let discard = documents::View::open(&snapshots).reopen(&snapshots, &mut old_view);
    change(&target, false, 3, 4, None);
    refused();
    let final_list = listing();
    assert!(
        final_list["revision"] == start + 4
            && final_list["memberships"] == initial["memberships"]
            && run("profile", "project-head", &selected, None) == header["head"]
    );
    json!({"scope":"linux-two-profiles-one-uid-v1","start_revision":start,"end_revision":start+4,
        "discard":discard,"pinned_drafts":drafts,"pinned_source_denials":["initial","revoked","receipt_replay","final"],
        "module_and_draft_denials":["initial","revoked","receipt_replay","final"],
        "reads":[first,second],"index_unchanged":true,"head_unchanged":true,"final_access":false})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_minimal_denial_envelope_qualifies() {
        let code = "PROJECT_FORBIDDEN";
        let refusal = json!({"error":{"code":code,"message":"Project permissions are insufficient",
            "details":{},"request_id":"3ec99ee1-0fa2-46fe-bb08-be0c579f1e35"}});
        let ok = |v: &Value| denied(&serde_json::to_vec(v).unwrap(), code);
        assert!(ok(&refusal));
        for field in ["details", "code", "message", "request_id"] {
            let mut row = refusal.clone();
            row["error"][field] = json!("retained content");
            assert!(!ok(&row));
        }
        let mut extra = refusal;
        extra["result"] = json!({"module_source":{}});
        assert!(!ok(&extra));
        assert!(!denied(b"broken", code));
    }
}
