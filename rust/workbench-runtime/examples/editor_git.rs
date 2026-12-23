//! Three captures on HEAD. A sibling holds the middle tree and two other
//! siblings hold individual saved revisions.
//! The source files remain at version one until the host makes its normal edits.
#[path = "support/fixture_history.rs"]
mod fixture_history;
use fixture_history::Fixture;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    path::{Path, PathBuf},
};

const ORIGINAL: &str = "24faa66062fd5850505309fe4be78cc0c4194b575bf58cd91a79a9b19bf2752f";
const FORM: &str = "base/Documents/Order/Forms/Item/Ext/Form/Module.bsl";
const COMMON: &str = "base/CommonModules/WorkbenchProbe/Ext/Module.bsl";
const LATER: &[u8] = b"Procedure Probe() Export\r\n    Value = 2;\r\nEndProcedure\r\n";
const INCOMING: &[u8] = b"Procedure Shared() Export\r\n    Value = 10;\r\nEndProcedure\r\nFunction Amount() Export\r\n    Return 21;\r\nEndFunction\r\n";

fn inventory(root: &Path, parent: &Path, files: &mut Vec<String>) {
    for item in fs::read_dir(parent).unwrap() {
        let entry = item.unwrap();
        let file = entry.path();
        let relative = file.strip_prefix(root).unwrap();
        assert!(relative.components().count() <= 10 && files.len() < 15);
        let kind = entry.file_type().unwrap();
        if kind.is_dir() {
            assert_ne!(entry.file_name(), ".git");
            inventory(root, &file, files);
        } else {
            assert!(kind.is_file() && entry.metadata().unwrap().len() <= 4096);
            files.push(relative.to_str().unwrap().replace('\\', "/"));
        }
    }
}

fn verify(root: &Path) {
    let mut files = Vec::new();
    inventory(root, root, &mut files);
    files.sort();
    assert_eq!(files.len(), 14);
    let mut hash = Sha256::new();
    for path in files {
        hash.update(path.as_bytes());
        hash.update([0]);
        hash.update(Sha256::digest(fs::read(root.join(path)).unwrap()));
    }
    assert_eq!(format!("{:x}", hash.finalize()), ORIGINAL);
}

impl Fixture {
    fn build(&self) -> serde_json::Value {
        assert!(self.root.is_absolute() && self.git.is_absolute() && self.git.is_file());
        verify(&self.root);
        self.init();
        self.run(&["add", "--force", "--", "base", "addon", "edt"], &[]);
        let first = self.commit(None);
        let original = fs::read_to_string(self.root.join(COMMON)).unwrap();
        self.stage(
            COMMON,
            original.replace("Value = 10;", "Value = 11;").as_bytes(),
        );
        let preview = self.commit(Some(&first));
        self.stage(
            COMMON,
            original
                .replace("Value = 10;", "Value = 12;")
                .replace("Return 20;", "Return 90;")
                .as_bytes(),
        );
        let resolution = self.commit(Some(&first));
        self.stage(COMMON, original.as_bytes());
        self.stage(FORM, LATER);
        let second = self.commit(Some(&first));
        // Reuse the actual retained tree but give this side an independent
        // history. The linear middle commit would be its own merge base.
        let tree = self.run(&["write-tree"], &[]);
        let current = self.run(
            &[
                "commit-tree",
                &tree,
                "-m",
                "Local retained tree",
                "-p",
                &first,
            ],
            &[],
        );
        assert_ne!(current, second);
        self.stage(COMMON, INCOMING);
        let tip = self.commit(Some(&second));
        self.finish(&tip);
        json!({"base_commit":first,"intermediate_commit":second,"tip_commit":tip,
            "preview_commit":preview,"resolution_commit":resolution,"current_commit":current,
            "git_sha256":format!("{:x}",Sha256::digest(fs::read(&self.git).unwrap()))})
    }
}

fn main() {
    let [git, root]: [PathBuf; 2] = env::args_os()
        .skip(1)
        .map(PathBuf::from)
        .collect::<Vec<_>>()
        .try_into()
        .expect("editor_git <absolute git> <owned generated source>");
    println!("{}", Fixture { git, root }.build());
}
