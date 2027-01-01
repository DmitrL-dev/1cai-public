//! Compare installed Companion versions, keeping this job's Core, WASM,
//! editors, captured data and durable selection fixed. Windows CI only.
use super::{digest, file_hashes, inventory, project, publication, read, visible, without_pids};
use rentgen_workbench_runtime::persistence::{before_show, layout_overlap};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

// Isolate the command for finding references from a selected BSL identifier.
// Both VSIX inputs have been compared to their respective source commits.
const SOURCE: &str = "35cbba5c60248c63f420ee2ff201b80f9c1437ce";
const VSIX: &str = "29432d72dd87fa2805078bd3ec0691ca3d8d6c92600b2fa82012d4f81b64ed7a";
const CANDIDATE_VSIX: &str = "771e68aca84008941d676d3384fd029017835f31c7e19c519a441538c6cb7410";
const SAMPLES: usize = 12;

// Six adjacent pairs alternate which installed version runs first.
pub(super) fn before(mode: &str) -> Option<bool> {
    let (prefix, raw) = mode.split_once('-')?;
    let n = raw.parse::<usize>().ok()?;
    (matches!(prefix, "reload" | "visible") && n < SAMPLES && raw == n.to_string())
        .then_some(matches!(n % 4, 0 | 3))
}

// Both ordinary Theia builds record this trace. Reuse the exact
// runtime decisions, including their strict input schemas. Both empty and
// visible_editor have compatibility defaults, but are mandatory here.
fn layout_receipt(mode: &str, theia: bool, host: &Value, mut result: Value) -> Option<Value> {
    let key = "source_layout_trace";
    if !theia || !mode.starts_with("reload-") || before(mode).is_none() {
        return host.get(key).is_none().then_some(result);
    }
    let trace = &host[key];
    let read = &trace["read"];
    let rounds = trace["rounds"].as_array()?;
    let overlap = layout_overlap(&serde_json::to_vec(read).ok()?).ok()?;
    if trace.as_object()?.len() != 2
        || !(2..=9).contains(&rounds.len())
        || read["read_us"] != result["companion"]["initial_read_us"]
        || read["interrupted"] != false
        || result["source_overlap_ms"] != overlap
        || read["focused_after"] != rounds[0]["frame"]["focused"]
        || (read["visible_editor"].as_bool()?
            && (rounds[0]["frame"]["empty"] != false || rounds[0]["visible"].as_u64()? == 0))
    {
        return None;
    }
    let mut checked = Vec::with_capacity(rounds.len());
    let mut total = 0_u64;
    for (i, step) in rounds.iter().enumerate() {
        let frame = &step["frame"];
        let wait = before_show(&serde_json::to_vec(frame).ok()?).ok()?;
        if step.as_object()?.len() != 4
            || frame["round"] != i
            || !frame["empty"].is_boolean()
            || step["wait_ms"] != wait
            || (wait == 0) != (i + 1 == rounds.len())
        {
            return None;
        }
        for field in ["visible", "tabs"] {
            let count = step.get(field)?;
            if !count.is_null() {
                u16::try_from(count.as_u64()?).ok()?;
            }
        }
        total += u64::from(wait);
        let mut row = step.clone();
        if i > 0 && wait > 0 {
            let mut reasons = Vec::new();
            if i == 1 && frame["empty"] == true {
                reasons.push("empty_guard");
            }
            if frame["changed"] == true {
                reasons.push("layout_changed");
            }
            if frame["focused"] == false {
                reasons.push("unfocused");
            }
            row["extended_for"] = json!(reasons);
        }
        checked.push(row);
    }
    if result["source_layout_ms"] != total {
        return None;
    }
    result[key] = json!({"read":read,"rounds":checked});
    Some(result)
}

pub(super) fn save(path: &Path, data: &Value) {
    let mut file = fs::File::create_new(path).unwrap();
    file.write_all(data.to_string().as_bytes()).unwrap();
    file.sync_all().unwrap();
}

// The independent test extension starts in host.cjs. Pin its exact staged
// files to the checkout, separately from the installed Companion VSIX.
pub(super) fn probe_files(harness: &Path) -> BTreeMap<String, String> {
    let package = read(&harness.join("package.json"));
    assert_eq!(package["main"], "host.cjs");
    assert_eq!(package["name"], "editor-workbench-acceptance");
    [
        "activation.cjs",
        "compare.cjs",
        "host.cjs",
        "package.json",
        "phase.cjs",
        "publication.cjs",
    ]
    .into_iter()
    .map(|name| (name.to_owned(), digest(&harness.join(name))))
    .collect()
}

fn witness_files(harness: &Path) -> BTreeMap<String, String> {
    let folder = harness.join("visible");
    let package = read(&folder.join("package.json"));
    assert_eq!(package["activationEvents"], json!(["*"]));
    assert_eq!(package["name"], "visible-start");
    assert_eq!(package["publisher"], "rentgen-verification");
    assert_eq!(package["main"], "extension.cjs");
    ["package.json", "extension.cjs", "late-action.cjs"]
        .map(|name| (name.to_owned(), digest(&folder.join(name))))
        .into()
}

fn copy(source: &Path, to: &Path, files: &BTreeMap<String, String>) {
    assert_eq!(file_hashes(source), *files);
    fs::create_dir(to).unwrap();
    for name in files.keys() {
        let target = to.join(name);
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::copy(source.join(name), target).unwrap();
    }
    assert_eq!(file_hashes(to), *files);
}

const ENTRY_FILES: [&str; 8] = [
    "extension.cjs",
    "lib/views.cjs",
    "lib/rust-index.cjs",
    "lib/owned-review.cjs",
    "lib/metadata-view.cjs",
    "lib/revision-ui.cjs",
    "lib/edit-ui.cjs",
    "lib/semantic-view.cjs",
];

fn entries(files: &BTreeMap<String, String>) -> Value {
    json!(ENTRY_FILES.map(|key| &files[key]))
}

const REFERENCE_CHANGES: [&str; 5] = [
    "README.md",
    "package.json",
    "lib/views.cjs",
    "lib/semantic-view.cjs",
    "test/workbench-views.test.cjs",
];

fn references_only_delta(old: &BTreeMap<String, String>, new: &BTreeMap<String, String>) -> bool {
    old.keys().eq(new.keys())
        && ENTRY_FILES
            .iter()
            .chain(REFERENCE_CHANGES.iter())
            .all(|key| old.contains_key(*key))
        && old
            .iter()
            .all(|(name, hash)| (hash != &new[name]) == REFERENCE_CHANGES.contains(&name.as_str()))
}

// Each installed manifest already matches its pinned archive except for
// installer metadata. Verify the sole permitted command change separately.
fn references_manifest(mut old: Value, mut new: Value) -> bool {
    for package in [&mut old, &mut new] {
        let Some(fields) = package.as_object_mut() else {
            return false;
        };
        fields.remove("__metadata");
    }
    let command = json!({"command":"rentgen.referencesFromSelection","title":"Рентген: найти вызовы выделенного имени","enablement":"rentgen.ready && rentgen.semanticAvailable && resourceScheme == rentgen-view && resourceExtname =~ /^[.]bsl$/i && editorHasSelection && !editorHasMultipleSelections"});
    let palette = json!({"command":"rentgen.referencesFromSelection","when":"rentgen.ready && rentgen.semanticAvailable && resourceScheme == rentgen-view && resourceExtname =~ /^[.]bsl$/i && editorHasSelection && !editorHasMultipleSelections"});
    let context = json!([{"command":"rentgen.referencesFromSelection","when":"rentgen.ready && rentgen.semanticAvailable && resourceScheme == rentgen-view && resourceExtname =~ /^[.]bsl$/i && editorHasSelection && !editorHasMultipleSelections","group":"navigation@4"}]);
    if old.pointer("/contributes/menus/editor~1context").is_some()
        || new
            .pointer_mut("/contributes/menus")
            .and_then(Value::as_object_mut)
            .and_then(|menus| menus.remove("editor/context"))
            != Some(context)
    {
        return false;
    }
    for (path, expected) in [
        ("/contributes/commands", command),
        ("/contributes/menus/commandPalette", palette),
    ] {
        let Some(before) = old.pointer(path).and_then(Value::as_array) else {
            return false;
        };
        let Some(after) = new.pointer_mut(path).and_then(Value::as_array_mut) else {
            return false;
        };
        if before
            .iter()
            .any(|item| item["command"] == expected["command"])
        {
            return false;
        }
        let Some(index) = after.iter().position(|item| item == &expected) else {
            return false;
        };
        after.remove(index);
    }
    old == new
}

#[test]
fn comparison_rejects_missing_extra_and_unchanged_files() {
    let old: BTreeMap<_, _> = ENTRY_FILES
        .into_iter()
        .chain(REFERENCE_CHANGES)
        .chain(["lib/other.cjs"])
        .map(|name| (name.to_owned(), "before".to_owned()))
        .collect();
    let mut new = old.clone();
    for name in REFERENCE_CHANGES {
        new.insert(name.to_owned(), "after".to_owned());
    }
    assert!(references_only_delta(&old, &new));
    for (name, prior) in &old {
        let mut bad = new.clone();
        let different = if prior == &new[name] {
            "after"
        } else {
            "before"
        };
        bad.insert(name.clone(), different.to_owned());
        assert!(!references_only_delta(&old, &bad));
        bad.remove(name);
        assert!(!references_only_delta(&old, &bad));
        let mut missing = old.clone();
        missing.remove(name);
        if name != "lib/other.cjs" {
            assert!(!references_only_delta(&missing, &bad));
        }
    }
    new.insert("extra.cjs".to_owned(), "extra".to_owned());
    assert!(!references_only_delta(&old, &new));
    assert!(!references_only_delta(&BTreeMap::new(), &BTreeMap::new()));
}

#[test]
fn comparison_normalizes_installer_metadata_only() {
    let existing = json!({"command":"rentgen.pickMetadata"});
    let added = json!({"command":"rentgen.referencesFromSelection","title":"Рентген: найти вызовы выделенного имени","enablement":"rentgen.ready && rentgen.semanticAvailable && resourceScheme == rentgen-view && resourceExtname =~ /^[.]bsl$/i && editorHasSelection && !editorHasMultipleSelections"});
    let shown = json!({"command":"rentgen.referencesFromSelection","when":"rentgen.ready && rentgen.semanticAvailable && resourceScheme == rentgen-view && resourceExtname =~ /^[.]bsl$/i && editorHasSelection && !editorHasMultipleSelections"});
    let package = |commands: Value, palette: Value| json!({"contributes":{"commands":commands,"menus":{"commandPalette":palette}},"__metadata":{"source":"installer"}});
    let candidate = |commands: Value, palette: Value| {
        let mut after = package(commands, palette);
        after["contributes"]["menus"]["editor/context"] = json!([{"command":"rentgen.referencesFromSelection","when":"rentgen.ready && rentgen.semanticAvailable && resourceScheme == rentgen-view && resourceExtname =~ /^[.]bsl$/i && editorHasSelection && !editorHasMultipleSelections","group":"navigation@4"}]);
        after
    };
    let old = package(json!([existing]), json!([existing]));
    let mut new = candidate(json!([existing, added]), json!([shown, existing]));
    new["__metadata"] = json!({"another":"installation"});
    assert!(references_manifest(old.clone(), new.clone()));
    for sequence in [
        json!([]),
        json!([existing]),
        json!([added]),
        json!([existing, added, added]),
        json!(null),
    ] {
        assert!(!references_manifest(
            old.clone(),
            candidate(sequence, json!([shown, existing]))
        ));
    }
    for palette in [
        json!([]),
        json!([existing]),
        json!([shown]),
        json!([existing, shown, shown]),
        json!(null),
    ] {
        assert!(!references_manifest(
            old.clone(),
            candidate(json!([existing, added]), palette)
        ));
    }
    for (pointer, substitute) in [
        ("/contributes/commands/1/enablement", json!("true")),
        ("/contributes/commands/1/title", json!("other")),
        (
            "/contributes/menus/editor~1context/0/command",
            json!("other"),
        ),
        ("/contributes/menus/editor~1context/0/when", json!("true")),
        ("/contributes/menus/editor~1context/0/group", json!("other")),
        ("/contributes/commands/0/command", json!("other")),
        ("/contributes/menus/commandPalette/0/when", json!("true")),
        (
            "/contributes/menus/commandPalette/0/command",
            json!("other"),
        ),
        (
            "/contributes/menus/commandPalette/1/command",
            json!("other"),
        ),
    ] {
        let mut bad = new.clone();
        *bad.pointer_mut(pointer).unwrap() = substitute;
        assert!(!references_manifest(old.clone(), bad));
    }
    let mut bad = new.clone();
    bad["contributes"]["menus"]
        .as_object_mut()
        .unwrap()
        .remove("editor/context");
    assert!(!references_manifest(old.clone(), bad));
    let mut duplicate = new.clone();
    duplicate["contributes"]["menus"]["editor/context"]
        .as_array_mut()
        .unwrap()
        .push(shown.clone());
    assert!(!references_manifest(old.clone(), duplicate));
    let mut bad = new.clone();
    bad["main"] = json!("other.cjs");
    assert!(!references_manifest(old.clone(), bad));
    for (before, after) in [
        (json!([added]), json!([added, added])),
        (json!([existing]), json!([existing, added])),
    ] {
        assert!(!references_manifest(
            package(before, json!([shown, existing])),
            candidate(after, json!([shown, existing, shown]))
        ));
    }
    assert!(!references_manifest(Value::Null, Value::Null));
}

struct Runner<'a> {
    root: &'a Path,
    supervisor: &'a Path,
    commit: &'a str,
}

impl Runner<'_> {
    fn supervise(&self, base: &Path, mode: &str, launch: &Value) -> Value {
        let file = base.join(format!("launch-{mode}.json"));
        save(&file, launch);
        let status = Command::new(self.root.join("python/python.exe"))
            .args(["-I", "-B"])
            .arg(self.supervisor)
            .arg("--launch")
            .arg(&file)
            .args(["--mode", mode])
            .stdin(Stdio::null())
            .status()
            .unwrap();
        let owner = read(&base.join(format!("evidence/supervisor-{mode}.json")));
        assert!(
            status.success()
                && owner["accepted"] == true
                && owner["cleanup_complete"] == true
                && owner["mode"] == mode
                && owner["credential_environment"] == "explicit_allowlist"
                && owner["runtime"] == "actual_windows_process_tree"
        );
        owner
    }

    fn install(&self, main: &Value) -> PathBuf {
        let base = self.root.join("codium-durable");
        let vsix = self.root.join("control.vsix");
        assert_eq!(digest(&vsix), VSIX);
        assert!(!base.join("extensions").try_exists().unwrap());
        let mut launch = read(&base.join("launch.json"));
        assert_eq!(launch["editor_exe_sha256"], main["editor_exe_sha256"]);
        launch["vsix"] = json!(vsix);
        assert_eq!(self.supervise(&base, "install", &launch)["exit_code"], 0);
        let dirs: Vec<_> = fs::read_dir(base.join("extensions"))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.join("package.json").is_file())
            .collect();
        assert_eq!(dirs.len(), 1);
        let installed = &dirs[0];
        // Reuse the normal installer verifier, including its narrowly scoped
        // package.json metadata normalization. Never load a source checkout.
        let status = Command::new(self.root.join("python/python.exe"))
            .args([
                "-I",
                "-B",
                "-c",
                concat!(
                    "import sys, pathlib\n",
                    "sys.path.insert(0,sys.argv[1])\n",
                    "from run import companion_files\n",
                    "companion_files(*map(pathlib.Path,sys.argv[2:]))"
                ),
            ])
            .arg(self.supervisor.parent().unwrap())
            .arg(installed)
            .arg(&vsix)
            .stdin(Stdio::null())
            .status()
            .unwrap();
        assert!(status.success());
        assert_eq!(digest(&vsix), VSIX);
        installed.clone()
    }

    fn sample(&self, base: &Path, mode: &str, extension: &Path, launch: &mut Value) -> Value {
        let historical = !visible::interrupted(mode) && before(mode).unwrap();
        let files = inventory(extension);
        let settings = self.root.join("editor-user/User/settings.json");
        let private = base.join(mode);
        fs::create_dir(&private).unwrap();
        let theia = launch["shell"] == "theia";
        let visible_start = mode.starts_with("visible-");
        let harness = self.supervisor.parent().unwrap();
        assert!(!visible_start || theia);
        let config = if theia {
            let plugins = private.join("plugins");
            fs::create_dir(&plugins).unwrap();
            copy(extension, &plugins.join("companion"), &files);
            let probe = probe_files(harness);
            copy(&base.join("plugins/probe"), &plugins.join("probe"), &probe);
            if visible_start {
                copy(
                    &harness.join("visible"),
                    &plugins.join("visible"),
                    &witness_files(harness),
                );
            }
            private.join("config")
        } else {
            private.join("trial-user/User")
        };
        fs::create_dir_all(&config).unwrap();
        fs::copy(settings, config.join("settings.json")).unwrap();
        let profile = base.join("profile");
        let side = if historical { "before" } else { "after" };
        launch["side"] = json!(side);
        launch["entry_hashes"] = entries(&files);
        launch["extensions"] = json!(extension.parent().unwrap());
        save(&profile.join(format!("{mode}.json")), launch);
        let owner = self.supervise(base, mode, launch);
        let host = read(&profile.join(format!("result-{mode}.json")));
        let checked = project(mode, &host, &owner)
            .and_then(|result| layout_receipt(mode, theia, &host, result));
        let reduced = checked.unwrap_or_else(|| {
            let stage = host["checkpoint"]
                .as_str()
                .filter(|s| s.len() < 64 && s.bytes().all(|b| b.is_ascii_lowercase() || b == b'-'));
            let shell = if theia { "theia" } else { "codium" };
            let suffix = match mode {
                visible::LATE_EDIT => "-late-edit",
                _ if visible_start => "-visible",
                _ => "",
            };
            let diagnostic = publication::failure(self.commit, shell, mode, &host);
            save(
                &self.root.join(format!(
                    "evidence/reload-pairs-{shell}{suffix}-failure.json"
                )),
                &diagnostic,
            );
            panic!(
                "Paired editor check failed in {mode} at {stage:?}: {}",
                diagnostic["reason"].as_str().unwrap_or("unknown")
            )
        });
        assert_eq!(
            host["source_sha256"],
            read(&profile.join("scenario.json"))["original_sha256"]
        );
        assert_eq!(host["entry_hashes"], entries(&files));
        if !visible::interrupted(mode) {
            assert_eq!(reduced["source_layout_ms"] == 0, !theia);
            assert_eq!(reduced["source_reload"]["start"]["open"], 1);
        }
        assert_eq!(inventory(extension), files);
        if theia {
            assert_eq!(inventory(&private.join("plugins/companion")), files);
            assert_eq!(
                file_hashes(&private.join("plugins/probe")),
                probe_files(harness)
            );
            if visible_start {
                assert_eq!(
                    file_hashes(&private.join("plugins/visible")),
                    witness_files(harness)
                );
            }
        }
        let mut reduced = without_pids(reduced);
        reduced["side"] = json!(side);
        reduced
    }
}

#[test]
fn both_ordinary_theia_builds_require_the_same_exact_layout_trace() {
    let frame = |round: u8, wait_ms: u16| {
        json!({"frame":{"initial":true,"theia":true,"round":round,"empty":true,
            "changed":false,"focused":true,"interrupted":false},
            "wait_ms":wait_ms,"visible":0,"tabs":null})
    };
    let key = "source_layout_trace";
    let trace = json!({"read":{"initial":true,"theia":true,"read_us":350_999,
        "focused_before":true,"focused_after":true,"visible_editor":false,
        "changed":false,"interrupted":false},"rounds":[frame(0,1100),frame(1,200),frame(2,0)]});
    let result = json!({"source_layout_ms":1300,"source_overlap_ms":0,
        "companion":{"initial_read_us":350_999}});
    let host = json!({key:trace});
    let replay = |host: &Value, result: &Value| {
        let before = layout_receipt("reload-0", true, host, result.clone());
        let after = layout_receipt("reload-1", true, host, result.clone());
        assert_eq!(before, after);
        before
    };
    let verify = |trace: &Value| replay(&json!({key:trace}), &result);
    let output = verify(&trace).unwrap();
    assert_eq!(
        output[key]["rounds"][1]["extended_for"],
        json!(["empty_guard"])
    );
    assert_eq!(output[key]["read"], trace["read"]);
    assert_eq!(output[key]["rounds"][0], trace["rounds"][0]);
    assert_eq!(output[key]["rounds"][2], trace["rounds"][2]);
    assert!(replay(&json!({}), &result).is_none());
    for (mode, theia) in [
        ("reload-0", false),
        ("reload-1", false),
        ("visible-0", true),
        ("visible-1", true),
        (visible::SWITCH, true),
        ("nav-reopen", true),
    ] {
        assert!(layout_receipt(mode, theia, &host, result.clone()).is_none());
        assert!(layout_receipt(mode, theia, &json!({}), result.clone()).is_some());
    }
    let mut late = trace.clone();
    for i in [1, 2] {
        late["rounds"][i]["frame"]["empty"] = json!(false);
        late["rounds"][i]["visible"] = json!(1);
        late["rounds"][i]["tabs"] = json!(1);
    }
    late["rounds"][1]["frame"]["changed"] = json!(true);
    assert_eq!(
        verify(&late).unwrap()[key]["rounds"][1]["extended_for"],
        json!(["layout_changed"])
    );
    late["rounds"][1]["frame"]["focused"] = json!(false);
    assert_eq!(
        verify(&late).unwrap()[key]["rounds"][1]["extended_for"],
        json!(["layout_changed", "unfocused"])
    );
    for (path, bad) in [
        ("/read/read_us", json!(350_998)),
        ("/read/focused_after", json!(false)),
        ("/read/interrupted", json!(true)),
        ("/read/visible_editor", json!(true)),
        ("/rounds/0/wait_ms", json!(900)),
        ("/rounds/1/wait_ms", json!(400)),
        ("/rounds/1/frame/round", json!(2)),
        ("/rounds/1/frame/empty", json!(false)),
        ("/rounds/1/frame/interrupted", json!(true)),
        ("/rounds/1/tabs", json!(65536)),
        ("/rounds/1/visible", json!("private")),
        ("/rounds/2/frame/changed", json!(true)),
        ("/rounds/2/wait_ms", json!(200)),
    ] {
        let mut altered = trace.clone();
        *altered.pointer_mut(path).unwrap() = bad;
        assert!(verify(&altered).is_none(), "{path}");
    }
    for path in ["", "/read", "/rounds/1", "/rounds/2/frame"] {
        let mut altered = trace.clone();
        altered.pointer_mut(path).unwrap()["private"] = json!("unpublished");
        assert!(verify(&altered).is_none(), "{path}");
    }
    for (path, name) in [("/read", "visible_editor"), ("/rounds/2/frame", "empty")] {
        let mut altered = trace.clone();
        altered
            .pointer_mut(path)
            .unwrap()
            .as_object_mut()
            .unwrap()
            .remove(name);
        assert!(verify(&altered).is_none(), "{path}");
    }
    let mut short = trace.clone();
    short["rounds"].as_array_mut().unwrap().pop();
    assert!(verify(&short).is_none());
    short["read"]["visible_editor"] = json!(true);
    for step in short["rounds"].as_array_mut().unwrap() {
        step["visible"] = json!(1);
        step["frame"]["empty"] = json!(false);
    }
    short["rounds"][1]["wait_ms"] = json!(0);
    let settled = json!({key:short});
    let mut credit = result.clone();
    credit["source_overlap_ms"] = json!(350);
    assert!(replay(&settled, &credit).is_none());
    credit["source_layout_ms"] = json!(1100);
    assert!(replay(&settled, &credit).is_some());
    credit["source_overlap_ms"] = json!(0);
    assert!(replay(&settled, &credit).is_none());
}

#[test]
fn copy_theia_probe_uses_its_own_checked_files() {
    let harness =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/verification/editor_workbench");
    let expected = probe_files(&harness);
    assert_eq!(expected.len(), 6);
    assert_eq!(
        expected["publication.cjs"],
        digest(&harness.join("publication.cjs"))
    );
    assert!(!expected.contains_key("extension.cjs"));
    let root = std::env::temp_dir().join(format!("rg-probe-copy-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let staged = root.join("staged");
    fs::create_dir(&staged).unwrap();
    for name in expected.keys() {
        fs::copy(harness.join(name), staged.join(name)).unwrap();
    }
    let copied = root.join("copied");
    copy(&staged, &copied, &expected);
    assert_eq!(file_hashes(&copied), expected);
    fs::write(staged.join("host.cjs"), b"different").unwrap();
    let refused = root.join("refused");
    assert!(std::panic::catch_unwind(|| copy(&staged, &refused, &expected)).is_err());
    assert!(!refused.exists());
    for dir in [staged, copied] {
        for name in expected.keys() {
            fs::remove_file(dir.join(name)).unwrap();
        }
        fs::remove_dir(dir).unwrap();
    }
    fs::remove_dir(root).unwrap();
}

pub(super) fn run(root: &Path, supervisor: &Path, commit: &str) {
    assert!(root.is_absolute() && supervisor.is_absolute());
    let runner = Runner {
        root,
        supervisor,
        commit,
    };
    let receipt = read(&root.join("evidence/acceptance.json"));
    assert!(
        receipt["source_commit"] == commit
            && receipt["accepted"] == true
            && receipt["exact_source_and_installed_bytes_verified"] == true
            && receipt["all_editor_process_trees_closed"] == true
    );
    let bindings = &receipt["artifact_bindings"];
    let main = read(&root.join("launch.json"));
    let current = Path::new(main["extension_path"].as_str().unwrap());
    let control_digest = digest(&root.join("control.vsix"));
    let candidate_digest = digest(Path::new(main["vsix"].as_str().unwrap()));
    // A new archive is never silently accepted. Preserve both actual
    // digests even when the series stops before its first observation.
    save(
        &root.join("evidence/reload-pairs-packages.json"),
        &json!({
            "schema":1,"source_commit":commit,"control_source":SOURCE,
            "expected_control":VSIX,"actual_control":control_digest,
            "expected_candidate":CANDIDATE_VSIX,"actual_candidate":candidate_digest,
            "installed_candidate":bindings["vsix_sha256"],"expected_changes":REFERENCE_CHANGES
        }),
    );
    assert_eq!(control_digest, VSIX);
    assert_eq!(candidate_digest, CANDIDATE_VSIX);
    assert_eq!(bindings["vsix_sha256"], CANDIDATE_VSIX);
    let prior = runner.install(&main);
    let old = inventory(&prior);
    let new = inventory(current);
    let probe = probe_files(supervisor.parent().unwrap());
    assert!(references_only_delta(&old, &new));
    assert!(references_manifest(
        read(&prior.join("package.json")),
        read(&current.join("package.json"))
    ));
    for shell in ["codium", "theia"] {
        let base = root.join(format!("{shell}-durable"));
        let profile = base.join("profile");
        let trial = read(&base.join("launch.json"));
        let nav = read(&root.join(format!("evidence/navigation-{shell}.json")));
        assert!(
            nav["source_commit"] == commit
                && nav["publication_probe_sha256"] == probe["publication.cjs"]
                && nav["installed_extension_matches"] == true
                && nav["shell"] == shell
                && nav["vsix_sha256"] == bindings["vsix_sha256"]
                && nav["wheel_sha256"] == bindings["wheel_sha256"]
                && nav["wasm_sha256"] == bindings["workbench_wasm_sha256"]
                && nav["editor_sha256"] == trial["editor_exe_sha256"]
                && trial["durable"] == true
                && trial["shell"] == shell
        );
        let scenario = read(&profile.join("scenario.json"));
        let reference = &scenario["ref"];
        let check = || {
            assert_eq!(read(&profile.join("scenario.json"))["ref"], *reference);
            assert_eq!(
                digest(Path::new(trial["editor"].as_str().unwrap())),
                nav["editor_sha256"]
            );
            assert_eq!(digest(&profile.join("workbench.wasm")), nav["wasm_sha256"]);
            assert_eq!(
                digest(Path::new(main["vsix"].as_str().unwrap())),
                nav["vsix_sha256"]
            );
            assert_eq!(inventory(&prior), old);
            assert_eq!(inventory(current), new);
            assert_eq!(probe_files(supervisor.parent().unwrap()), probe);
        };
        let measure = |series: &str| {
            let mut samples = Vec::new();
            check();
            for i in 0..SAMPLES {
                let mode = format!("{series}-{i}");
                let ext = if before(&mode).unwrap() {
                    prior.as_path()
                } else {
                    current
                };
                let mut sample = runner.sample(&base, &mode, ext, &mut trial.clone());
                sample["pair"] = json!(1 + i / 2);
                samples.push(sample);
                check();
            }
            samples
        };
        let mut report = json!({"schema":1,"scope":"installed-companion-same-core-and-wasm-v1",
            "publication_probe_sha256":probe["publication.cjs"],
            "source_commit":commit,"control_source":SOURCE,"control_vsix_sha256":VSIX,
            "changed_entries":REFERENCE_CHANGES,
            "shell":shell,"editor_sha256":nav["editor_sha256"],"wheel_sha256":nav["wheel_sha256"],
            "vsix_sha256":nav["vsix_sha256"],"wasm_sha256":nav["wasm_sha256"],
            "source_sha256":scenario["original_sha256"],"control_entries":entries(&old),
            "candidate_entries":entries(&new),"observations":measure("reload")});
        save(
            &root.join(format!("evidence/reload-pairs-{shell}.json")),
            &report,
        );
        if shell == "theia" {
            let file = profile.join("workspace/peer-navigation.bsl");
            assert_eq!(nav["observations"][1]["explicit_save_verified"], true);
            let pinned = digest(&file);
            report["scope"] = json!("theia-visible-file-start-v1");
            report["file_sha256"] = json!(pinned);
            report["witness_files"] = json!(witness_files(supervisor.parent().unwrap()));
            report["observations"] = json!(measure("visible"));
            assert_eq!(digest(&file), pinned);
            save(
                &root.join("evidence/reload-pairs-theia-visible.json"),
                &report,
            );

            // The interruption runs outside the timing pairs and cannot
            // modify their workspace contents or qualify a normal restore.
            let input = profile.join("workspace/visible-switch.bsl");
            fs::File::create_new(&input)
                .unwrap()
                .write_all(b"// before switch")
                .unwrap();
            let original = digest(&input);
            for field in [
                "changed_entries",
                "control_entries",
                "control_source",
                "control_vsix_sha256",
            ] {
                report.as_object_mut().unwrap().remove(field);
            }
            for (mode, scope, suffix) in [
                (
                    visible::SWITCH,
                    "theia-interrupted-visible-start-v1",
                    "switch",
                ),
                (visible::LATE_EDIT, "theia-empty-late-edit-v1", "late-edit"),
            ] {
                let switched = runner.sample(&base, mode, current, &mut trial.clone());
                check();
                assert_eq!(digest(&file), pinned);
                assert_eq!(digest(&input), original);
                report["scope"] = json!(scope);
                if mode == visible::LATE_EDIT {
                    report["file_sha256"] = json!(original);
                }
                report["observations"] = json!([switched]);
                save(
                    &root.join(format!("evidence/reload-pairs-theia-{suffix}.json")),
                    &report,
                );
            }
        }
    }
}
