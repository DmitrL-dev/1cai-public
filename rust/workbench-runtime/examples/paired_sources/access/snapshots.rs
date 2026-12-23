//! Exercise gated reads and separate retained drafts in the installed fixture.
use super::{digest, fs, hex, installed, json, Engine, Path, Value, STANDARD};

pub(super) struct Snapshots<'a> {
    pub(super) python: &'a str,
    pub(super) root: &'a Path,
    pub(super) selected: &'a [&'a str],
    pub(super) header: &'a Value,
    pub(super) library: &'a str,
    pub(super) sha: &'a str,
    pub(super) reference: &'a str,
}

impl Snapshots<'_> {
    fn invoke(&self, profile: &str, command: &str, args: &[&str], denial: Option<&str>) -> Value {
        let mut options = self.selected.to_vec();
        options.extend([
            "--snapshot",
            self.header["base"]["snapshot"].as_str().unwrap(),
            "--semantic-module",
            self.library,
            "--semantic-sha256",
            self.sha,
        ]);
        options.extend_from_slice(args);
        installed(
            self.python,
            self.root,
            profile,
            command,
            &options,
            None,
            denial,
        )
    }

    /// Both a list and an exact read have to fail before and after a grant.
    pub(super) fn refuse(&self) {
        let denied = Some("PROJECT_FORBIDDEN");
        self.invoke("reader", "source-list", &[], denied);
        self.invoke(
            "reader",
            "source-read",
            &["--source-ref-json", self.reference, "--base64"],
            denied,
        );
    }

    pub(super) fn verify_read(&self, expected: &Value) -> String {
        let page = self.invoke("reader", "source-list", &["--limit", "200"], None);
        let entries = page["entries"].as_array().unwrap();
        assert!(page["next_cursor"].is_null() && entries.len() == 2);
        let mut matches = entries
            .iter()
            .filter(|e| e["ref"] == self.header["source_ref"]);
        let entry = matches.next().unwrap();
        assert!(matches.next().is_none());
        let row = self.invoke(
            "reader",
            "source-read",
            &["--source-ref-json", self.reference, "--base64"],
            None,
        );
        assert!(&row == expected && row["size_bytes"] == entry["size_bytes"]);
        row["raw_sha256"].as_str().unwrap().to_owned()
    }

    fn persisted(&self, id: &str, receipt: &Value, revision: u64, expected: &str) -> String {
        let mut args = self.selected.to_vec();
        args.extend(["--draft-id", id]);
        let saved = installed(
            self.python,
            self.root,
            "profile",
            "draft-get",
            &args,
            None,
            None,
        );
        assert!(
            receipt["draft_id"] == id
                && receipt["revision"] == revision
                && receipt["outcome"] == "committed"
                && saved["receipt"] == *receipt
                && receipt["source_ref"] == self.header["source_ref"]
        );
        let bytes = STANDARD
            .decode(saved["proposal"]["replacement"]["base64"].as_str().unwrap())
            .unwrap();
        let sha = hex(digest(&bytes));
        assert_eq!(sha, expected);
        sha
    }

    pub(super) fn verify_drafts(&self) -> Value {
        let id = "d22399c8-87ff-4a55-8fc7-8825af240051";
        let start = [
            "--draft-id",
            id,
            "--operation-id",
            "d22399c8-87ff-4a55-8fc7-8825af240052",
            "--title",
            "Read from snapshot",
            "--source-ref-json",
            self.reference,
        ];
        let wrong = "0".repeat(64);
        assert_ne!(self.sha, wrong);
        Snapshots {
            sha: &wrong,
            ..*self
        }
        .invoke(
            "profile",
            "draft-start",
            &start,
            Some("SEMANTIC_MODULE_UNAVAILABLE"),
        );
        let initial = self.invoke("profile", "draft-start", &start, None);
        let first = self.persisted(
            id,
            &initial,
            1,
            self.header["source_ref"]["raw_sha256"].as_str().unwrap(),
        );
        let path = self.root.join("preview/checkpoint-edits.json");
        assert!(!path.try_exists().unwrap());
        fs::write(
            &path,
            json!([{"old_text":"Количество + 17;","new_text":"Количество + 18001;"}]).to_string(),
        )
        .unwrap();
        let edit = [
            "--draft-id",
            id,
            "--operation-id",
            "d22399c8-87ff-4a55-8fc7-8825af240053",
            "--expected-revision",
            "1",
            "--edits-json",
            path.to_str().unwrap(),
        ];
        let second = self.invoke("profile", "draft-edit", &edit, None);
        assert!(self.invoke("profile", "draft-edit", &edit, None) == second);
        let changed = self.header["draft"]["sha256"].as_str().unwrap();
        let edited = self.persisted(id, &second, 2, changed);
        let other = "d22399c8-87ff-4a55-8fc7-8825af240054";
        let proposal = self.root.join("preview/proposal.json");
        let save = [
            "--draft-id",
            other,
            "--operation-id",
            "d22399c8-87ff-4a55-8fc7-8825af240055",
            "--title",
            "Full replacement",
            "--expected-revision",
            "0",
            "--proposal-json",
            proposal.to_str().unwrap(),
        ];
        let saved = self.invoke("profile", "draft-save", &save, None);
        let result = self.persisted(other, &saved, 1, changed);
        assert!(
            saved["proposal_content_id"] == self.header["proposal_content_id"]
                && second["proposal_content_id"] == saved["proposal_content_id"]
        );
        json!({"scope":"linux-pinned-snapshot-drafts-v1","wrong_pin_refused":true,
         "start_sha256":first,"edit_sha256":edited,"save_sha256":result,
         "edit_replayed":true,"revisions":[1,2,1]})
    }
}
