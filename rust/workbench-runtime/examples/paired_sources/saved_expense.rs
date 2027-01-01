//! Prepare three inputs from an installed Core in a private, synthetic project.
//! The second save deliberately has the same content as the first. Cargo
//! receives only bytes re-read from Core after detaching the original tree.
use super::{
    capture::Project, digest, fs, hex, json, preview_fixture::DRAFT_ID, verified_inputs, Engine,
    Path, Value, STANDARD,
};

const PATH: &str = "DataProcessors/ExpenseDemo/Forms/Check/Ext/Form/Module.bsl";
const DECL: &str = "DataProcessors/ExpenseDemo/Forms/Check.xml";
const FORM: &str = "DataProcessors/ExpenseDemo/Forms/Check/Ext/Form.xml";
const OWNER: &str = "DataProcessors/ExpenseDemo.xml";
const META: &[u8] = include_bytes!("../../tests/fixtures/expense-owner.xml");
const CHECK: &[u8] =
    include_bytes!("../../../../integrations/expense-bsl/ExpenseDemo/Forms/Check.xml");
const LAYOUT: &[u8] =
    include_bytes!("../../../../integrations/expense-bsl/ExpenseDemo/Forms/Check/Ext/Form.xml");
const ORIGINAL: &[u8] = include_bytes!(
    "../../../../integrations/expense-bsl/ExpenseDemo/Forms/Check/Ext/Form/Module.bsl"
);
const SAVE: [&str; 2] = [
    "660c10f5-b3b7-4c5b-8a9e-e9785eb6af29",
    "55963bad-de60-44bd-89a9-5d91a89cf853",
];

fn changed(text: &str) -> String {
    // Move both stack locations by one line and change the actual ledger.
    let amount = "Сумма + Позиция.milli";
    let start = "// rentgen.expense.logic.begin";
    assert_eq!(text.matches(amount).count(), 1);
    assert_eq!(text.lines().filter(|&line| line == start).count(), 1);
    text.replacen(start, &format!("\n{start}"), 1)
        .replacen(amount, &format!("{amount} + 1"), 1)
}

fn read_saved(project: &Project, receipt: &Value) -> (Value, Vec<u8>) {
    let rev = receipt["revision"].as_u64().unwrap();
    let saved = project.invoke(
        "draft-get",
        &["--draft-id", DRAFT_ID, "--revision", &rev.to_string()],
    );
    assert!(
        saved["receipt"] == *receipt
            && receipt["action"] == "draft.saved"
            && receipt["outcome"] == "committed"
            && receipt["status"] == "active"
    );
    let replacement = &saved["proposal"]["replacement"];
    let raw = STANDARD
        .decode(replacement["base64"].as_str().unwrap())
        .unwrap();
    let sha = hex(digest(&raw));
    assert!(
        replacement["raw_sha256"] == sha
            && receipt["proposal_content_id"] == saved["proposal"]["content_id"]
    );
    (
        json!({"draft_id":DRAFT_ID,"revision":rev,"operation_id":receipt["operation_id"],"sha256":sha}),
        raw,
    )
}

pub(super) fn prepare(args: Vec<String>) {
    let [python, scanner, scanner_sha, library, pin, folder]: [String; 6] =
        args.try_into().expect("installed expense arguments");
    let root = Path::new(&folder);
    assert!(
        Path::new(&library).is_absolute()
            && !Path::new(&library).is_symlink()
            && hex(digest(&fs::read(&library).unwrap())) == pin
    );
    let project = Project::create(
        &python,
        root,
        &scanner,
        &scanner_sha,
        PATH,
        &[(OWNER, META), (DECL, CHECK), (FORM, LAYOUT)],
    );
    let original = std::str::from_utf8(ORIGINAL).unwrap();
    let first = project.capture(
        original,
        &project.initial,
        "cb7fa254-318f-4efd-8c50-4c5cd3cb67d2",
    );
    let snapshot = &first["snapshot"];
    let reference = json!({"snapshot":snapshot,"layer_id":"base","relative_path":PATH,"raw_sha256":hex(digest(ORIGINAL))});
    let edited = changed(original);
    fs::write(root.join("preview/current"), &edited).unwrap();
    let saves = [
        project.save(&reference, 0, SAVE[0], "Edited expense"),
        project.save(&reference, 1, SAVE[1], "Identical text, new save"),
    ];
    assert_eq!(
        saves[0]["proposal_content_id"],
        saves[1]["proposal_content_id"]
    );
    project.detach();
    fs::rename(root.join("preview"), root.join("removed-proposals")).unwrap();
    let cache = root.join("cache");
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new().mode(0o700).create(&cache).unwrap();
    }
    let path = format!("base/{PATH}");
    let mut rows = Vec::new();
    let mut retained = None;
    for version in 0..=2 {
        let page = project.invoke(
            "module-source",
            &[
                "--snapshot",
                snapshot["snapshot_id"].as_str().unwrap(),
                "--path",
                &path,
                "--semantic-module",
                &library,
                "--semantic-sha256",
                &pin,
                "--semantic-cache",
                cache.to_str().unwrap(),
                "--verify-inputs",
            ],
        )["module_source"]
            .take();
        let identity = &page["identity"];
        let set = &page["source_set"];
        assert!(
            identity["object"]["uuid"] == "64dafa4c-8255-4057-85be-ba7cded0ffab"
                && identity["object"]["sha256"] == hex(digest(CHECK))
                && identity["owner"]["uuid"] == "3a8e4b90-5962-4a96-8e83-a49e7d629375"
                && identity["owner"]["sha256"] == hex(digest(META))
                && set["layers"] == 1
                && set["files"] == 4
                && set["other_bytes"] == META.len() + CHECK.len() + LAYOUT.len()
        );
        let mut selected = json!({"source_ref":reference,"identity":identity,
            "source_set":set,"snapshot_input_id":set["snapshot_input_id"]});
        assert_eq!(
            &*retained.get_or_insert_with(|| selected.clone()),
            &selected
        );
        let bytes = if version == 0 {
            let raw = STANDARD
                .decode(page["source"]["data"].as_str().unwrap())
                .unwrap();
            assert!(raw == ORIGINAL);
            raw
        } else {
            let receipt = &saves[version - 1];
            let (draft, raw) = read_saved(&project, receipt);
            assert!(raw == edited.as_bytes());
            selected["draft"] = draft;
            selected["proposal_content_id"] = receipt["proposal_content_id"].clone();
            raw
        };
        let proof =
            verified_inputs::replay(&page, &selected, (version != 0).then_some(bytes.as_slice()))
                .expect("saved expense differs from verified retained inputs");
        assert!(
            proof["saved_sha256"] == hex(digest(&bytes))
                && proof["save_unresolved"] == false
                && proof["write_allowed"] == false
                && proof["live_verified"] == false
                && proof["build_inputs_id"].is_string()
        );
        assert!(project.invoke("project-head", &[]) == first["head"]);
        let name = root.join(format!("saved-{version}.bsl"));
        assert!(!name.try_exists().unwrap());
        fs::write(name, &bytes).unwrap();
        rows.push(json!({"selection":selected,"proof":proof}));
    }
    for (i, row) in rows.iter().enumerate() {
        for other in &rows[..i] {
            for key in ["module_input_id", "build_inputs_id"] {
                assert_ne!(row["proof"][key], other["proof"][key]);
            }
        }
    }
    assert_eq!(
        rows[1]["proof"]["saved_sha256"],
        rows[2]["proof"]["saved_sha256"]
    );
    println!("{}", json!({"inputs":rows,"detached":true}));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preserves_the_bom_and_moves_both_frames_and_the_computation() {
        let original = std::str::from_utf8(ORIGINAL).unwrap();
        let edited = changed(original);
        assert!(edited.starts_with('\u{feff}'));
        let lines = edited.lines().collect::<Vec<_>>();
        assert!(lines[48].contains("= ПрименитьКоманду("));
        assert!(lines[67].contains("Действие.expected_revision"));
        assert!(lines[89].contains("Сумма + Позиция.milli + 1"));
        assert_eq!(lines.len(), original.lines().count() + 1);
        assert_ne!(SAVE[0], SAVE[1]);
    }
}
