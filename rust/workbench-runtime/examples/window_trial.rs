//! Run two installed, independent hosts against one navigation file, then a
//! fresh host. Raw editor logs and workspace contents stay in the private kit.
#[path = "window_trial/pairs.rs"]
mod pairs;
#[path = "window_trial/publication.rs"]
mod publication;
#[path = "window_trial/visible.rs"]
mod visible;

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    env, fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
    thread,
};
const MODES: [&str; 3] = ["nav-owner", "nav-peer", "nav-reopen"];
fn read(file: &Path) -> Value {
    let info = fs::symlink_metadata(file).unwrap();
    assert!(info.is_file() && info.len() <= 1024 * 1024);
    serde_json::from_slice(&fs::read(file).unwrap()).unwrap()
}
fn digest(file: &Path) -> String {
    assert!(fs::symlink_metadata(file).unwrap().is_file());
    let mut h = Sha256::new();
    std::io::copy(&mut fs::File::open(file).unwrap(), &mut h).unwrap();
    format!("{:x}", h.finalize())
}
fn file_hashes(root: &Path) -> BTreeMap<String, String> {
    fn add(root: &Path, folder: &Path, files: &mut BTreeMap<String, String>) {
        assert!(fs::symlink_metadata(folder).unwrap().is_dir());
        for entry in fs::read_dir(folder).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            if entry.file_type().unwrap().is_dir() {
                add(root, &path, files);
            } else {
                let name = path
                    .strip_prefix(root)
                    .unwrap()
                    .to_str()
                    .unwrap()
                    .replace('\\', "/");
                assert!(files.len() < 4096 && files.insert(name, digest(&path)).is_none());
            }
        }
    }
    let mut files = BTreeMap::new();
    add(root, root, &mut files);
    files
}

fn inventory(root: &Path) -> BTreeMap<String, String> {
    let files = file_hashes(root);
    assert!(
        files.contains_key("extension.cjs") && files.contains_key("lib/navigation-storage.cjs")
    );
    files
}

fn reason_label(host: &Value) -> &str {
    match host["reason"].as_str() {
        Some(
            reason @ ("TRUST_REQUIRED"
            | "EDITOR_PROFILE_REQUIRED"
            | "WINDOWS_PROFILE_REQUIRED"
            | "WORKBENCH_OPEN_UNCONFIRMED"
            | "WORKBENCH_SHOW_UNCONFIRMED"
            | "WORKBENCH_MODEL_CHANGED"
            | "WORKBENCH_FOCUS_ELSEWHERE"
            | "WORKBENCH_NOT_VISIBLE"
            | "WORKBENCH_FOCUS_UNCONFIRMED"
            | "WORKBENCH_FOCUS_UNAVAILABLE"
            | "FOCUS_FILE"
            | "FOCUS_OUTPUT"
            | "FOCUS_UNTITLED"
            | "FOCUS_OTHER"
            | "EDIT_BUFFER_CHANGED"
            | "UNKNOWN_EDIT_DOCUMENT"
            | "UNKNOWN_VIEW_HANDLE"
            | "WORKBENCH_STATE_INVALID"
            | "WORKBENCH_STATE_CONFLICT"
            | "WORKBENCH_PROFILE_MISMATCH"
            | "PROJECT_FORBIDDEN"
            | "CLI_TIMEOUT"
            | "CLI_FAILED"
            | "SOURCE_REF_MISMATCH"
            | "SNAPSHOT_CORRUPT"
            | "INVALID_CORE_RESPONSE"
            | "CONTENT_HASH_MISMATCH"
            | "NO_API"
            | "RESTORE_FAILED"
            | "NOT_READY"),
        ) => reason,
        _ => "unknown",
    }
}

fn observed_focus(host: &Value) -> String {
    let v = &host["focus"];
    let kind = |key: &str| {
        v[key]
            .as_str()
            .filter(|v| {
                [
                    "file",
                    "output",
                    "untitled",
                    "rentgen-view",
                    "none",
                    "other",
                ]
                .contains(v)
            })
            .unwrap_or("unknown")
    };
    format!(
        "active={}, tab={}, foreground={:?}, dirty={:?}, visible_view={:?}, layout_ms={:?}, overlap_ms={:?}, activity={:?}, had_editor={:?}, same_editor={:?}, acknowledged={:?}",
        kind("active"),
        kind("tab"),
        v["focused"].as_bool(),
        v["dirty"].as_bool(),
        v["visible"].as_bool(),
        v["layout_ms"].as_u64().filter(|m| *m <= 2500),
        v["overlap_ms"].as_u64().filter(|m| *m <= 900),
        v["activity"].as_bool(),
        v["had_editor"].as_bool(),
        v["same_editor"].as_bool(),
        v["acknowledged"].as_bool()
    )
}
fn positive(value: &Value) -> bool {
    value.as_u64().is_some_and(|v| v > 0)
}
fn attachment_trial(host: &Value, owner: &Value) -> Option<Value> {
    const SOURCE: &str = "dce01a94772589fd05fa57ade1768d5eb3f47e94384ee43e097d4a1c5c76c420";
    const EDIT: &str = "c451758c2a5e103fe2c4ee38829f634357afdcda107ee99164c603ba0a445eb7";
    if host["phase"] != "start"
        || host["navigation_storage"] != "workspaceState"
        || host["passed"] != true
        || host["checkpoint"] != "complete"
        || host["attachment_source"] != SOURCE
        || host["attachment_verified"] != true
        || host["attachment_back_verified"] != true
        || !positive(&host["attachment_back_us"])
        || host["attachment_returned"] != true
        || !positive(&host["attachment_us"])
        || host["working_source"] != EDIT
        || host["working_disk_unchanged"] != true
        || host["working_selection_restored"] != true
        || host["working_dirty_retained"] != true
        || !positive(&host["attachment_edit_us"])
        || !positive(&host["attachment_edit_back_us"])
        || !positive(&host["edit_rss_before"])
        || !positive(&host["edit_rss_after"])
        || !positive(&host["source_rss_before"])
        || !positive(&host["source_rss_after"])
        || !positive(&host["host_rss_bytes"])
        || owner["schema"] != 1
        || owner["mode"] != "start"
        || owner["runtime"] != "actual_windows_process_tree"
        || owner["credential_environment"] != "explicit_allowlist"
        || owner["accepted"] != true
        || owner["cleanup_complete"] != true
        || !positive(&owner["peak_job_bytes"])
    {
        return None;
    }
    Some(
        json!({"source_sha256":SOURCE,"attachment_us":host["attachment_us"],
        "back_us":host["attachment_back_us"],"reversed_selection_restored":true,
        "host_rss_bytes":host["host_rss_bytes"],"peak_job_bytes":owner["peak_job_bytes"],
        "selection_verified":true,"returned_to_module":true,"cleanup_complete":true,
        "scope":"owned-bsl-source-only",
        "source_rss_before":host["source_rss_before"],"source_rss_after":host["source_rss_after"],
        "working":{"scope":"owned-unsaved-bsl-buffer","source_sha256":EDIT,
            "attachment_us":host["attachment_edit_us"],"back_us":host["attachment_edit_back_us"],
            "rss_before":host["edit_rss_before"],"rss_after":host["edit_rss_after"],
            "disk_unchanged":true,"dirty_retained":true,"reversed_selection_restored":true}}),
    )
}
fn reload_series(series: &Value) -> Option<Value> {
    measured_rows(series, 6)
}
fn measured_rows(series: &Value, count: usize) -> Option<Value> {
    let memory = |v: &Value| {
        if !positive(&v["rss"]) || !positive(&v["heap"]) || !positive(&v["open"]) {
            return None;
        }
        Some(json!({"rss":v["rss"],"heap":v["heap"],"open":v["open"]}))
    };
    let models = series["models"].as_u64()?;
    let switches = series["switches"].as_u64()?;
    let rows = series["rows"].as_array()?;
    let open = series["start"]["open"].as_u64()?;
    if rows.len() != count || models != 1 || switches != 0 {
        return None;
    }
    let mut clean = Vec::new();
    for row in rows {
        let mut saved = memory(row)?;
        let kept = row["selection_retained"].as_bool()?;
        let direct = row["direct_read"].as_bool()?;
        if !positive(&row["us"]) || row["open"].as_u64()? > open || !kept || !direct {
            return None;
        }
        saved["us"] = row["us"].clone();
        saved["selection_retained"] = json!(kept);
        saved["direct_read"] = json!(direct);
        clean.push(saved);
    }
    let start = memory(&series["start"])?;
    Some(json!({"start":start,"models":models,"switches":switches,"rows":clean}))
}

// Only a fresh, installed third host can produce the longer series. Keep
// the original six rows readable by consumers of the short observation.
fn long_trial(host: &Value, owner: &Value) -> Option<Value> {
    let mut clean = measured_rows(&host["source_reload"], 130)?;
    let tail = clean["rows"].as_array_mut()?.split_off(6);
    let mut short = host.clone();
    short["source_reload"] = clean;
    let mut report = project("nav-reopen", &short, owner)?;
    let expected = [0, 6, 38, 70, 102, 130];
    // The private marker was produced before the first stop. Match it to
    // the host that completed all commands before publishing any counters.
    let editor_pid = u32::try_from(owner["editor_process_id"].as_u64()?).ok()?;
    let host_pid = u32::try_from(owner["job_host_pid"].as_u64()?).ok()?;
    if host_pid == editor_pid || host["pid"] != host_pid {
        return None;
    }
    let observer = owner["job_memory_sha256"].as_str()?;
    if observer.len() != 64 || !observer.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let points = owner["reload_peaks"].as_array()?;
    if points.len() != expected.len() {
        return None;
    }
    let mut prior = 0;
    let mut peaks = Vec::new();
    for (point, completed) in points.iter().zip(expected) {
        let bytes = point["peak_job_bytes"].as_u64()?;
        let private = point["private_bytes"].as_u64()?;
        let largest = point["largest_private_bytes"].as_u64()?;
        let processes = point["processes"].as_u64()?;
        let editor = point["editor_private_bytes"].as_u64()?;
        let host = point["host_private_bytes"].as_u64()?;
        let other_max = point["other_max_private_bytes"].as_u64()?;
        let others = private.checked_sub(editor)?.checked_sub(host)?;
        let remaining = processes.checked_sub(2)?;
        let elapsed = point["sample_us"].as_u64()?;
        let attempts = point["sample_attempts"].as_u64()?;
        if point["completed"] != completed
            || bytes == 0
            || bytes < prior
            || bytes > owner["peak_job_bytes"].as_u64()?
            || !(2..=256).contains(&processes)
            || editor == 0
            || host == 0
            || largest != editor.max(host).max(other_max)
            || (remaining == 0) != (other_max == 0)
            || others < other_max.checked_add(remaining.saturating_sub(1))?
            || others > other_max.checked_mul(remaining)?
            || largest == 0
            || private <= largest
            || private > largest.checked_mul(processes)?
            || elapsed == 0
            || !(1..=16).contains(&attempts)
        {
            return None;
        }
        peaks.push(json!({"completed":completed,"peak_job_bytes":bytes,
            "private_bytes":private,"largest_private_bytes":largest,"processes":processes,
            "editor_private_bytes":editor,"host_private_bytes":host,
            "other_private_bytes":others,"other_max_private_bytes":other_max,
            "sample_us":elapsed,"sample_attempts":attempts}));
        prior = bytes;
    }
    report["extended_reload"] = json!({"total":130,"additional":tail,"group_peaks":peaks,
        "job_memory_sha256":observer});
    Some(report)
}

// Only the relative module entry uses wall time. Intervals in the
// extension share one monotonic clock and never include the probe wait.
fn companion_timing(host: &Value) -> Option<Value> {
    let clock = &host["companion_clock"];
    let entry = clock["entry_ms"].as_u64()?;
    let marks: [u64; 8] = serde_json::from_value(clock["marks_us"].clone()).ok()?;
    let read = clock["initial_read_us"].as_u64()?;
    let [imports, activate, contexts, profile, wasm, services, restore, ready] = marks;
    if entry > host["ready_ms"].as_u64()?
        || !marks.is_sorted()
        || ready > 600_000_000
        || read == 0
        || read.checked_add(host["source_activation_us"].as_u64()?)? > restore - services
    {
        return None;
    }
    Some(json!({
        "entry_ms":entry,"imports_us":imports,"until_activate_us":activate-imports,
        "contexts_us":contexts-activate,"profile_us":profile-contexts,
        "wasm_us":wasm-profile,"services_us":services-wasm,
        "restore_us":restore-services,"initial_read_us":read,
        "publish_us":ready-restore,"module_to_ready_us":ready
    }))
}

fn project(phase: &str, host: &Value, owner: &Value) -> Option<Value> {
    let reopening = phase == "nav-reopen" || pairs::before(phase).is_some();
    let switching = visible::interrupted(phase);
    let (flags, times): (&[&str], &[&str]) = match phase {
        "nav-owner" => (&["selection_published"], &["change_us"]),
        "nav-peer" => (
            &[
                "autosave_off",
                "focus_before_edit",
                "focus_retained",
                "stale_save_refused",
                "stale_reset_refused",
                "dirty_before_reload",
                "selection_reloaded",
                "dirty_retained",
                "explicit_save_verified",
            ],
            &[
                "peer_activation_us",
                "stale_save_us",
                "stale_reset_us",
                "reload_us",
            ],
        ),
        _ if reopening => (
            &["source_verified", "source_rechecked"],
            &["source_activation_us", "recheck_us"],
        ),
        _ if switching => (
            &["dirty_before_reload", "dirty_retained", "recovered"],
            &["reload_us"],
        ),
        _ => return None,
    };
    if host["phase"] != phase
        || owner["mode"] != phase
        || host["passed"] != true
        || host["checkpoint"] != "complete"
        || host["navigation_storage"] != "durable-v1"
        || host["selection_restored"] != true
        || host["trusted"] != true
        || host.get("error").is_some()
        || !positive(&host["pid"])
        || !positive(&host["ready_ms"])
        || !positive(&host["activation_ms"])
        || host["activation_ms"].as_u64()? > host["ready_ms"].as_u64()?
        || !positive(&host["probe_ready_us"])
        || host["activate_us"].as_u64()? > host["probe_ready_us"].as_u64()?
        || !positive(&host["host_rss_bytes"])
        || owner["schema"] != 1
        || owner["runtime"] != "actual_windows_process_tree"
        || owner["accepted"] != true
        || owner["cleanup_complete"] != true
        || owner["credential_environment"] != "explicit_allowlist"
        || !positive(&owner["peak_job_bytes"])
        || !positive(&owner["editor_process_id"])
        || !flags.iter().all(|&f| host[f] == true)
        || !times.iter().all(|&t| positive(&host[t]))
    {
        return None;
    }
    let mut output = json!({"phase":phase,"host_pid":host["pid"],"editor_pid":owner["editor_process_id"],
        "probe_entry_ms":host["activation_ms"],"activate_us":host["activate_us"],
        "probe_ready_us":host["probe_ready_us"],
        "ready_ms":host["ready_ms"],"host_rss_bytes":host["host_rss_bytes"],"peak_job_bytes":owner["peak_job_bytes"],
        "selection_restored":true,"cleanup_complete":true});
    for &key in flags.iter().chain(times) {
        output[key] = host[key].clone();
    }
    if reopening || switching {
        output["editor_publication"] = publication::project(phase, host, false)?;
    } else if host.get("editor_publication").is_some() {
        return None;
    }
    if !reopening && !switching {
        match host["draft_restore"].as_str()? {
            mode @ ("direct" | "passive" | "deferred") => output["draft_restore"] = json!(mode),
            _ => return None,
        }
    }
    if phase == "nav-peer" {
        match host["peer_activation"].as_str()? {
            mode @ ("direct" | "event") => output["peer_activation"] = json!(mode),
            _ => return None,
        }
    }
    if reopening {
        output["source_reload"] = reload_series(&host["source_reload"])?;
        output["companion"] = companion_timing(host)?;
        let wait = host["source_layout_ms"].as_u64()?;
        if wait != 0 && (!(1100..=2500).contains(&wait) || (wait - 1100) % 200 != 0) {
            return None;
        }
        output["source_layout_ms"] = json!(wait);
        let overlap = host["source_overlap_ms"].as_u64()?;
        let read = output["companion"]["initial_read_us"].as_u64()?;
        if overlap != 0 && (wait == 0 || overlap != (read / 1000).min(900)) {
            return None;
        }
        output["source_overlap_ms"] = json!(overlap);
        output["source_remaining_ms"] = json!(wait.checked_sub(overlap)?);
        match host["source_activation"].as_str()? {
            path @ ("direct" | "deferred" | "refocused") => {
                output["source_activation"] = json!(path)
            }
            _ => return None,
        }
    }
    if phase.starts_with("visible-") {
        output["visible"] = visible::project(phase, host)?;
    } else if host.get("visible").is_some() {
        return None;
    }
    Some(output)
}
fn distinct(rows: &[Value]) -> bool {
    rows.len() == MODES.len()
        && MODES.iter().enumerate().all(|(i, &phase)| {
            rows[i]["phase"] == phase
                && ["host_pid", "editor_pid"].iter().all(|&id| {
                    positive(&rows[i][id]) && rows[..i].iter().all(|other| other[id] != rows[i][id])
                })
        })
}

fn without_pids(mut row: Value) -> Value {
    let fields = row.as_object_mut().unwrap();
    fields.remove("host_pid");
    fields.remove("editor_pid");
    row
}

fn main() {
    let [work, shell, supervisor, commit]: [String; 4] =
        env::args().skip(1).collect::<Vec<_>>().try_into().unwrap();
    assert!(cfg!(windows));
    assert!(commit.len() == 40 && commit.bytes().all(|b| b.is_ascii_hexdigit()));
    let root = Path::new(&work);
    if shell == "pairs" {
        return pairs::run(root, Path::new(&supervisor), &commit);
    }
    assert!(matches!(shell.as_str(), "codium" | "theia"));
    let base = root.join(format!("{shell}-durable"));
    let profile = base.join("profile");
    let launch = base.join("launch.json");
    let trial = read(&launch);
    let receipt = read(&root.join("evidence/acceptance.json"));
    assert!(root.is_absolute() && Path::new(&supervisor).is_absolute());
    assert!(
        trial["durable"] == true
            && trial["shell"] == shell
            && trial == read(&profile.join("trial.json"))
    );
    assert!(
        receipt["source_commit"] == commit
            && receipt["accepted"] == true
            && receipt["exact_source_and_installed_bytes_verified"] == true
            && receipt["all_editor_process_trees_closed"] == true
    );
    let bindings = &receipt["artifact_bindings"];
    let main = read(&root.join("launch.json"));
    let installed = Path::new(main["extension_path"].as_str().unwrap());
    let extension = if shell == "codium" {
        installed.to_path_buf()
    } else {
        base.join("plugins/companion")
    };
    let original = inventory(installed);
    let editor = Path::new(trial["editor"].as_str().unwrap());
    let harness = Path::new(&supervisor).parent().unwrap();
    let probe = pairs::probe_files(harness);
    let check = || {
        assert_eq!(digest(editor), trial["editor_exe_sha256"]);
        if shell == "codium" {
            assert_eq!(trial["editor_exe_sha256"], bindings["editor_exe_sha256"]);
            assert_eq!(Path::new(trial["harness"].as_str().unwrap()), harness);
            assert_eq!(pairs::probe_files(harness), probe);
        } else {
            assert_eq!(file_hashes(&base.join("plugins/probe")), probe);
        }
        assert_eq!(
            digest(Path::new(main["vsix"].as_str().unwrap())),
            bindings["vsix_sha256"]
        );
        assert_eq!(
            digest(&profile.join("workbench.wasm")),
            bindings["workbench_wasm_sha256"]
        );
        assert_eq!(inventory(&extension), original);
        assert_eq!(
            read(&profile.join("profile.json"))["workbench_navigation"],
            "durable-v1"
        );
    };
    check();
    let python = root.join("python/python.exe");
    let extended = env::var("RENTGEN_LONG_RELOAD").as_deref() == Ok("1");
    let check_observer = |owner: &Value| {
        let expected = env::var("RENTGEN_JOB_MEMORY_SHA256").unwrap();
        let observer = env::var("RENTGEN_JOB_MEMORY").unwrap();
        assert_eq!(owner["job_memory_sha256"], expected);
        assert_eq!(digest(Path::new(&observer)), expected);
    };
    let run = |phase: &str| {
        let status = Command::new(&python)
            .args(["-I", "-B", &supervisor, "--launch"])
            .arg(&launch)
            .args(["--mode", phase])
            .stdin(Stdio::null())
            .status()
            .unwrap();
        let owner = read(&base.join(format!("evidence/supervisor-{phase}.json")));
        let host = read(&profile.join(format!("result-{phase}.json")));
        let result = if phase == "nav-reopen" && extended {
            check_observer(&owner);
            long_trial(&host, &owner)
        } else {
            project(phase, &host, &owner)
        };
        if !status.success() || result.is_none() {
            if phase == "nav-reopen" {
                pairs::save(
                    &root.join(format!("evidence/navigation-{shell}-failure.json")),
                    &publication::failure(&commit, &shell, phase, &host),
                );
            }
            let checkpoint = host["checkpoint"]
                .as_str()
                .filter(|s| {
                    s.len() <= 40
                        && s.bytes()
                            .all(|b| b.is_ascii_lowercase() || matches!(b, b'-' | b'_'))
                })
                .unwrap_or("unknown");
            let saved = host["autosave_off"].as_bool();
            let assertion = host["error"]["category"] == "assertion";
            let reason = reason_label(&host);
            let focus = observed_focus(&host);
            panic!(
                "Navigation probe failed in {shell} {phase} at {checkpoint}, autosave_off={saved:?}, assertion={assertion}, reason={reason}, {focus}"
            );
        }
        let reduced = result.unwrap();
        println!("Verified navigation {shell} {phase}");
        reduced
    };
    let (owner, peer) = thread::scope(|scope| {
        let peer = scope.spawn(|| run(MODES[1]));
        (run(MODES[0]), peer.join().unwrap())
    });
    let rows = [owner, peer, run(MODES[2])];
    for row in &rows[..2] {
        assert_eq!(row["draft_restore"] == "direct", shell == "codium");
    }
    assert_eq!(rows[2]["source_layout_ms"] == 0, shell == "codium");
    assert!(distinct(&rows));
    let rows = rows.map(without_pids);
    check();
    // A separate capture in the original shell experiment. Do not change
    // the durable workspace or include this command in its six reloads.
    let other = root.join(&shell);
    let config = read(&other.join("launch.json"));
    assert_eq!(config, read(&other.join("profile/trial.json")));
    assert_eq!(config["shell"], shell);
    assert_eq!(config["durable"], false);
    assert_eq!(config["delayed"], false);
    assert_eq!(config["editor_exe_sha256"], trial["editor_exe_sha256"]);
    assert_eq!(
        digest(Path::new(config["editor"].as_str().unwrap())),
        trial["editor_exe_sha256"]
    );
    assert_eq!(
        digest(&other.join("profile/workbench.wasm")),
        bindings["workbench_wasm_sha256"]
    );
    if shell == "theia" {
        assert_eq!(inventory(&other.join("plugins/companion")), original);
    }
    let attachment = attachment_trial(
        &read(&other.join("profile/result-start.json")),
        &read(&other.join("evidence/supervisor-start.json")),
    )
    .expect("Unverified installed attachment jump or return");
    let evidence = json!({"schema":1,"source_commit":commit,"shell":shell,"scope":"two-windows-durable-v1",
        "attachment_trial":attachment,
        "publication_probe_sha256":probe["publication.cjs"],
        "editor_sha256":trial["editor_exe_sha256"],"vsix_sha256":bindings["vsix_sha256"],
        "wasm_sha256":bindings["workbench_wasm_sha256"],"wheel_sha256":bindings["wheel_sha256"],
        "installed_extension_matches":true,"live_1c_apply":false,"observations":rows});
    let mut out =
        fs::File::create_new(root.join(format!("evidence/navigation-{shell}.json"))).unwrap();
    out.write_all(&serde_json::to_vec_pretty(&evidence).unwrap())
        .unwrap();
    out.sync_all().unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;
    fn input(phase: &str) -> (Value, Value) {
        let (mut host, owner) = (
            json!({"phase":phase,"passed":true,"checkpoint":"complete","pid":1,"trusted":true,"navigation_storage":"durable-v1",
            "activation_ms":10,"activate_us":9005,"probe_ready_us":12000,
            "companion_clock":{"entry_ms":11,"marks_us":[11,12,13,15,21,24,160,161],"initial_read_us":80},
            "selection_restored":true,"ready_ms":22,"host_rss_bytes":525,"selection_published":true,"stale_save_refused":true,
            "stale_reset_refused":true,"selection_reloaded":true,"dirty_retained":true,"source_verified":true,
            "dirty_before_reload":true,"explicit_save_verified":true,"source_activation":"direct","source_activation_us":42,
            "source_rechecked":true,"recheck_us":143,"source_layout_ms":0,"source_overlap_ms":0,
            "source_reload":{"models":1,"switches":0,"start":{"rss":100,"heap":51,"open":1},
                "rows":vec![json!({"us":23,"rss":111,"heap":62,"open":1,"selection_retained":true,"direct_read":true,"unpublished":"data"});6]},
            "draft_restore":"direct","autosave_off":true,"focus_before_edit":true,"focus_retained":true,
            "peer_activation":"direct","peer_activation_us":10,
            "stale_save_us":12,"stale_reset_us":23,"reload_us":22,"change_us":11,"private":"unpublished"}),
            json!({"schema":1,"mode":phase,"editor_process_id":7,"runtime":"actual_windows_process_tree",
            "credential_environment":"explicit_allowlist","cleanup_complete":true,"accepted":true,"peak_job_bytes":909}),
        );
        if phase == "nav-reopen" || pairs::before(phase).is_some() || visible::interrupted(phase) {
            host["editor_publication"] = publication::fixture(phase);
        }
        (host, owner)
    }
    #[test]
    fn all_commands_and_host_boundaries_are_required_for_a_long_trial() {
        let (mut host, mut owner) = input("nav-reopen");
        assert!(long_trial(&host, &owner).is_none());
        let row = host["source_reload"]["rows"][0].clone();
        host["source_reload"]["rows"] = json!(vec![row; 130]);
        assert!(project("nav-reopen", &host, &owner).is_none());
        assert!(long_trial(&host, &owner).is_none());
        let peaks = [0, 6, 38, 70, 102, 130].map(|n| {
            json!({"completed":n,"peak_job_bytes":500+n,"private":"unpublished",
                "processes":4,"private_bytes":450-n,"largest_private_bytes":200,
                "editor_private_bytes":200,"host_private_bytes":80,
                "other_max_private_bytes":(171-n)/2,
                "sample_us":1200,"sample_attempts":1})
        });
        owner["reload_peaks"] = json!(peaks);
        owner["job_host_pid"] = host["pid"].clone();
        assert!(long_trial(&host, &owner).is_none());
        owner["job_memory_sha256"] = json!("b".repeat(64));
        let saved = long_trial(&host, &owner).unwrap();
        assert_eq!(saved["source_reload"]["rows"].as_array().unwrap().len(), 6);
        let extra = &saved["extended_reload"];
        assert_eq!(extra["additional"].as_array().unwrap().len(), 124);
        assert_eq!(extra["group_peaks"][5]["peak_job_bytes"], 630);
        assert_eq!(extra["group_peaks"][5]["private_bytes"], 320);
        assert_eq!(extra["group_peaks"][5]["other_private_bytes"], 40);
        assert_eq!(extra["group_peaks"][5]["other_max_private_bytes"], 20);
        assert_eq!(extra["group_peaks"][0]["other_private_bytes"], 170);
        assert!(!extra.to_string().contains("pid"));
        assert_eq!(extra["group_peaks"][0]["private_bytes"], 450);
        assert_eq!(extra["job_memory_sha256"], owner["job_memory_sha256"]);
        assert!(!extra.to_string().contains("unpublished"));
        for (key, bad) in [
            ("/job_host_pid", json!(3)),
            ("/job_host_pid", Value::Null),
            ("/editor_process_id", host["pid"].clone()),
            ("/editor_process_id", json!(u64::MAX)),
            ("/reload_peaks/0/host_private_bytes", json!(0)),
            ("/reload_peaks/0/editor_private_bytes", json!(u64::MAX)),
            ("/reload_peaks/0/other_max_private_bytes", json!(84)),
            ("/reload_peaks/0/other_max_private_bytes", json!(170)),
            ("/reload_peaks/0/largest_private_bytes", json!(199)),
            ("/reload_peaks/0/processes", json!(2)),
            ("/reload_peaks/1/completed", json!(7)),
            ("/reload_peaks/4/peak_job_bytes", json!(1)),
            ("/reload_peaks/0/peak_job_bytes", json!(0)),
            ("/reload_peaks/5/peak_job_bytes", json!(910)),
            ("/reload_peaks/2/private_bytes", json!(0)),
            ("/reload_peaks/2/private_bytes", json!(801)),
            ("/reload_peaks/2/largest_private_bytes", json!(0)),
            ("/reload_peaks/2/largest_private_bytes", json!(u64::MAX)),
            ("/reload_peaks/2/processes", json!(1)),
            ("/reload_peaks/2/processes", json!(257)),
            ("/reload_peaks/1/sample_attempts", json!(17)),
            ("/reload_peaks/1/sample_us", json!(0)),
            ("/job_memory_sha256", json!("not a hash")),
        ] {
            let mut wrong = owner.clone();
            *wrong.pointer_mut(key).unwrap() = bad;
            assert!(long_trial(&host, &wrong).is_none());
        }
        for (members, largest, total) in [(2, 0, 280), (3, 300, 580), (4, 90, 450)] {
            let mut copy = owner.clone();
            let point = &mut copy["reload_peaks"][0];
            point["processes"] = json!(members);
            point["private_bytes"] = json!(total);
            point["largest_private_bytes"] = json!(largest.max(200));
            point["other_max_private_bytes"] = json!(largest);
            let saved = long_trial(&host, &copy).unwrap();
            let row = &saved["extended_reload"]["group_peaks"][0];
            assert_eq!(row["other_private_bytes"], total - 280);
        }
        for key in [
            "/source_reload/rows/129/selection_retained",
            "/source_reload/rows/128/direct_read",
            "/source_reload/rows/128/heap",
            "/source_reload/rows/76/us",
        ] {
            let mut wrong = host.clone();
            *wrong.pointer_mut(key).unwrap() = Value::Null;
            assert!(long_trial(&wrong, &owner).is_none());
        }
    }
    #[test]
    fn distinguish_probe_entry_from_waiting_for_companion() {
        let (host, owner) = input("nav-reopen");
        let output = project("nav-reopen", &host, &owner).unwrap();
        assert_eq!(output["probe_entry_ms"], 10);
        assert_eq!(output["activate_us"], 9005);
        assert_eq!(output["probe_ready_us"], 12000);
        assert_eq!(output["ready_ms"], 22);
        for (key, value) in [
            ("activation_ms", json!(23)),
            ("activate_us", Value::Null),
            ("activate_us", json!(13000)),
            ("probe_ready_us", json!(9004)),
            ("probe_ready_us", json!(0)),
            ("activation_ms", json!("unpublished")),
        ] {
            let mut changed = host.clone();
            changed[key] = value;
            assert!(project("nav-reopen", &changed, &owner).is_none());
        }
        let mut active = host;
        active["activate_us"] = json!(0);
        assert!(project("nav-reopen", &active, &owner).is_some());
    }
    #[test]
    fn failure_diagnostics_contain_only_known_categories_and_flags() {
        let input = json!({"focus":{"active":"file","tab":"rentgen-view","visible":true,"focused":false,"dirty":false,
            "layout_ms":1300,"overlap_ms":900,"activity":false,"had_editor":true,"same_editor":true,"acknowledged":false}});
        assert_eq!(observed_focus(&input),"active=file, tab=rentgen-view, foreground=Some(false), dirty=Some(false), visible_view=Some(true), layout_ms=Some(1300), overlap_ms=Some(900), activity=Some(false), had_editor=Some(true), same_editor=Some(true), acknowledged=Some(false)");
        for input in [
            Value::Null,
            json!({"focus":{"active":"file:///private","tab":"rentgen-view:private","focused":"private","dirty":1,"visible":["private"],
                "layout_ms":5000,"overlap_ms":901,"had_editor":"sensitive","acknowledged":"file","activity":1,"same_editor":[]}}),
        ] {
            assert_eq!(
                observed_focus(&input),
                "active=unknown, tab=unknown, foreground=None, dirty=None, visible_view=None, layout_ms=None, overlap_ms=None, activity=None, had_editor=None, same_editor=None, acknowledged=None"
            );
        }
    }
    #[test]
    fn only_fixed_diagnostic_codes_can_leave_the_host() {
        for reason in [
            "WORKBENCH_OPEN_UNCONFIRMED",
            "WORKBENCH_SHOW_UNCONFIRMED",
            "WORKBENCH_MODEL_CHANGED",
            "WORKBENCH_FOCUS_ELSEWHERE",
            "WORKBENCH_NOT_VISIBLE",
            "WORKBENCH_FOCUS_UNCONFIRMED",
            "WORKBENCH_FOCUS_UNAVAILABLE",
            "FOCUS_FILE",
            "FOCUS_OUTPUT",
            "FOCUS_UNTITLED",
            "FOCUS_OTHER",
            "EDIT_BUFFER_CHANGED",
            "UNKNOWN_EDIT_DOCUMENT",
            "RESTORE_FAILED",
            "NO_API",
        ] {
            assert_eq!(reason_label(&json!({"reason":reason})), reason);
        }
        for value in [
            json!({}),
            json!({"reason":"USER_TEXT"}),
            json!({"reason":"CLI_FAILED /local"}),
            json!({"reason":{"message":"TRUST_REQUIRED"}}),
        ] {
            assert_eq!(reason_label(&value), "unknown");
        }
    }
    #[test]
    fn attachment_trial_is_bound_to_the_fixture_and_a_completed_editor_process() {
        let (mut host, owner) = input("start");
        let raw = include_bytes!("../../platform-research/fixtures/attached.bsl");
        host["navigation_storage"] = json!("workspaceState");
        host["attachment_source"] = json!(format!("{:x}", Sha256::digest(raw)));
        host["attachment_us"] = json!(17);
        host["attachment_verified"] = json!(true);
        host["attachment_back_verified"] = json!(true);
        host["attachment_back_us"] = json!(22);
        host["attachment_returned"] = json!(true);
        assert!(attachment_trial(&host, &owner).is_none());
        let mut editing = b"// working copy\n".to_vec();
        editing.extend_from_slice(raw);
        host["working_source"] = json!(format!("{:x}", Sha256::digest(editing)));
        host["working_dirty_retained"] = json!(true);
        host["working_selection_restored"] = json!(true);
        host["working_disk_unchanged"] = json!(true);
        host["attachment_edit_us"] = json!(23);
        host["attachment_edit_back_us"] = json!(25);
        host["source_rss_before"] = json!(500);
        host["source_rss_after"] = json!(540);
        host["edit_rss_before"] = json!(541);
        host["edit_rss_after"] = json!(530);
        let trial = attachment_trial(&host, &owner).unwrap();
        assert_eq!(trial["working"]["attachment_us"], 23);
        assert_eq!(trial["working"]["back_us"], 25);
        assert_eq!(trial["working"]["rss_after"], 530);
        assert_eq!(trial["working"]["disk_unchanged"], true);
        let mut stale = host.clone();
        stale["working_source"] = host["attachment_source"].clone();
        assert!(attachment_trial(&stale, &owner).is_none());
        assert_eq!(trial["attachment_us"], 17);
        assert_eq!(trial["back_us"], 22);
        assert_eq!(trial["reversed_selection_restored"], true);
        assert!(trial.get("unpublished").is_none());
        for key in [
            "working_source",
            "working_dirty_retained",
            "working_disk_unchanged",
            "working_selection_restored",
            "source_rss_before",
            "source_rss_after",
            "edit_rss_before",
            "edit_rss_after",
            "attachment_edit_us",
            "attachment_edit_back_us",
            "attachment_verified",
            "attachment_back_verified",
            "attachment_back_us",
            "attachment_returned",
            "attachment_source",
            "attachment_us",
            "navigation_storage",
            "passed",
        ] {
            let mut bad = host.clone();
            bad[key] = Value::Null;
            assert!(attachment_trial(&bad, &owner).is_none());
        }
        let mut failed = owner;
        failed["cleanup_complete"] = json!(false);
        assert!(attachment_trial(&host, &failed).is_none());
    }
    #[test]
    fn six_reloads_require_time_memory_and_models_without_leaking_other_fields() {
        let (host, owner) = input("nav-reopen");
        let series = &host["source_reload"];
        let clean = project("nav-reopen", &host, &owner).unwrap();
        assert!(clean["source_reload"]["rows"][0]
            .get("unpublished")
            .is_none());
        for path in [
            "/rows/5/us",
            "/rows/0/open",
            "/rows/4/heap",
            "/start/rss",
            "/models",
        ] {
            let mut bad = series.clone();
            *bad.pointer_mut(path).unwrap() = json!(0);
            assert!(reload_series(&bad).is_none());
        }
        let mut missing = series.clone();
        missing["rows"].as_array_mut().unwrap().pop();
        assert!(reload_series(&missing).is_none());
        for value in [Value::Null, json!(false), json!(1)] {
            let mut moved = series.clone();
            moved["rows"][3]["selection_retained"] = value;
            assert!(reload_series(&moved).is_none());
        }
        for path in ["/models", "/switches", "/rows/2/open"] {
            let mut bad = series.clone();
            *bad.pointer_mut(path).unwrap() = json!(2);
            assert!(reload_series(&bad).is_none());
        }
    }
    #[test]
    fn both_reload_versions_require_the_same_activation_and_memory_observations() {
        for phase in ["reload-12", "reload-01", "reload-+1", "reload-", "other"] {
            let (host, owner) = input(phase);
            assert!(project(phase, &host, &owner).is_none());
        }
        for i in 0..12 {
            let phase = format!("reload-{i}");
            let (mut host, owner) = input(&phase);
            assert_eq!(pairs::before(&phase), Some(matches!(i % 4, 0 | 3)));
            let row = project(&phase, &host, &owner).unwrap();
            assert_eq!(row["source_overlap_ms"], 0);
            assert_eq!(row["source_remaining_ms"], 0);
            assert_eq!(row["source_activation"], "direct");
            assert_eq!(row["source_activation_us"], 42);
            assert_eq!(row["companion"]["contexts_us"], 1);
            assert_eq!(row["companion"]["services_us"], 3);
            assert_eq!(row["companion"]["restore_us"], 136);
            assert_eq!(row["ready_ms"], 22);
            assert_eq!(row["host_rss_bytes"], 525);
            assert_eq!(row["peak_job_bytes"], 909);
            for key in ["source_overlap_ms", "companion_clock", "source_activation"] {
                let mut missing = host.clone();
                missing.as_object_mut().unwrap().remove(key);
                assert!(project(&phase, &missing, &owner).is_none(), "{phase} {key}");
            }
            host["source_reload"]["rows"][1]["direct_read"] = json!(false);
            assert!(project(&phase, &host, &owner).is_none());
            host["source_reload"]["rows"][1]["direct_read"] = json!(true);
            host["source_reload"]["rows"][0]["selection_retained"] = json!(false);
            assert!(project(&phase, &host, &owner).is_none());
        }
    }
    #[test]
    fn visible_pairs_need_an_early_file_on_both_sides_and_the_exact_read_credit() {
        for phase in ["visible-12", "visible-01", "visible-+1", "visible-other"] {
            let (host, owner) = input(phase);
            assert!(project(phase, &host, &owner).is_none());
        }
        for i in 0..12 {
            let phase = format!("visible-{i}");
            let (mut host, owner) = visible_input(&phase);
            assert_eq!(pairs::before(&phase), Some(matches!(i % 4, 0 | 3)));
            let output = project(&phase, &host, &owner).unwrap();
            assert_eq!(output["visible"]["prepare_ms"], 800);
            assert_eq!(output["visible"]["restore_start_ms"], 7000);
            assert!(!output.to_string().contains("unpublished"));
            assert_eq!(output["source_overlap_ms"], 350);
            assert_eq!(output["source_remaining_ms"], 750);
            for (path, invalid) in [
                ("/visible/entry_ms", json!(6101)),
                ("/visible/visible_ms", json!(7000)),
                ("/visible/opened_ms", json!(7349)),
                ("/visible/opened_ms", json!(8801)),
                ("/visible/source_sha256", json!("f".repeat(64))),
                ("/visible/source_shown", json!(false)),
                ("/visible/lost_focus", json!(true)),
                ("/visible/layout_changed", json!(true)),
                ("/source_layout_ms", json!(1300)),
                ("/source_reload/start/open", json!(2)),
                ("/source_reload/switches", json!(1)),
            ] {
                let mut bad = host.clone();
                *bad.pointer_mut(path).unwrap() = invalid;
                assert!(project(&phase, &bad, &owner).is_none(), "{phase} {path}");
            }
            for invalid in [json!(0), json!(349), json!(351), Value::Null] {
                host["source_overlap_ms"] = invalid;
                assert!(project(&phase, &host, &owner).is_none());
            }
            host.as_object_mut().unwrap().remove("source_overlap_ms");
            assert!(project(&phase, &host, &owner).is_none());
        }
    }

    fn visible_input(phase: &str) -> (Value, Value) {
        let (mut host, owner) = input(phase);
        host["visible"] = json!({"entry_ms":5300, "visible_ms":6100,"opened_ms":7400,
            "source_shown":true,"lost_focus":false,"layout_changed":false,
            "source_sha256":"a".repeat(64),"private":"unpublished"});
        host["source_sha256"] = json!("a".repeat(64));
        host["ready_ms"] = json!(8800);
        host["companion_clock"] = json!({"entry_ms":6200,"initial_read_us":350_999,
            "marks_us":[100,200,1000,2000,3000,800_000,2_400_000,2_405_000]});
        host["source_activation_us"] = json!(1_150_000);
        host["source_layout_ms"] = json!(1100);
        host["source_overlap_ms"] = json!(350);
        (host, owner)
    }

    #[test]
    fn publication_is_required_only_when_reopening_or_interrupting_a_source() {
        for phase in [
            "nav-owner",
            "nav-peer",
            "nav-reopen",
            "reload-0",
            "reload-1",
            "visible-0",
            "visible-1",
        ] {
            let (mut host, owner) = if phase.starts_with("visible-") {
                visible_input(phase)
            } else {
                input(phase)
            };
            let expected = !matches!(phase, "nav-owner" | "nav-peer");
            let output = project(phase, &host, &owner).unwrap();
            assert_eq!(output.get("editor_publication").is_some(), expected);
            if expected {
                host.as_object_mut().unwrap().remove("editor_publication");
            } else {
                host["editor_publication"] = publication::fixture(phase);
            }
            assert!(project(phase, &host, &owner).is_none(), "{phase}");
        }
    }
    #[test]
    fn interrupted_visible_start_never_counts_as_a_restored_source() {
        let phase = visible::SWITCH;
        let (mut host, owner) = visible_input(phase);
        let restored = [
            "source_activation_us",
            "source_verified",
            "source_reload",
            "source_activation",
            "source_layout_ms",
            "source_overlap_ms",
            "source_rechecked",
            "recheck_us",
        ];
        let original = host.clone();
        for key in restored {
            host.as_object_mut().unwrap().remove(key);
        }
        host["companion_clock"]
            .as_object_mut()
            .unwrap()
            .remove("initial_read_us");
        host["visible"]["source_shown"] = json!(false);
        host["visible"]["disk_unchanged"] = json!(true);
        host["visible"]["switched_ms"] = json!(7490);
        host["visible"]["edited_ms"] = json!(7550);
        host["recovered"] = json!(true);
        for code in [
            "deferred",
            "WORKBENCH_FOCUS_ELSEWHERE",
            "WORKBENCH_SHOW_UNCONFIRMED",
        ] {
            host["interruption"] = json!(code);
            let output = project(phase, &host, &owner).unwrap();
            assert_eq!(output["visible"]["interruption"], code);
            assert!(output.get("source_verified").is_none());
        }
        for (path, invalid) in [
            ("/visible/source_shown", json!(true)),
            ("/visible/disk_unchanged", json!(false)),
            ("/visible/lost_focus", json!(true)),
            ("/visible/switched_ms", json!(7399)),
            ("/visible/edited_ms", json!(8600)),
            ("/visible/edited_ms", json!(7489)),
            ("/interruption", json!("CLI_FAILED")),
            ("/dirty_before_reload", json!(false)),
            ("/dirty_retained", json!(false)),
            ("/recovered", json!(false)),
            ("/reload_us", json!(0)),
        ] {
            let mut bad = host.clone();
            *bad.pointer_mut(path).unwrap() = invalid;
            assert!(project(phase, &bad, &owner).is_none(), "{path}");
        }
        for key in restored {
            let mut mixed = host.clone();
            mixed[key] = original[key].clone();
            assert!(project(phase, &mixed, &owner).is_none(), "{key}");
        }
        let mut mixed = host.clone();
        mixed["companion_clock"]["initial_read_us"] = json!(350_999);
        assert!(project(phase, &mixed, &owner).is_none());
        host["reason"] = json!("unpublished");
        host["visible"]["opened_ms"] = json!(u64::MAX);
        host["visible"]["edit_failed"] = json!("unpublished");
        let reduced = visible::failure(&"a".repeat(40), phase, &host);
        assert_eq!(reduced["accepted"], false);
        assert!(reduced["opened_ms"].is_null());
        assert!(!reduced.to_string().contains("unpublished"));
    }

    #[test]
    fn late_edit_requires_two_observations_inside_the_guard_and_before_recovery() {
        let phase = visible::LATE_EDIT;
        assert!(pairs::before(phase).is_none());
        let (mut host, owner) = visible_input(phase);
        host.as_object_mut().unwrap().retain(|key, _| {
            (!key.starts_with("source_") || key == "source_sha256") && key != "recheck_us"
        });
        host["companion_clock"]
            .as_object_mut()
            .unwrap()
            .remove("initial_read_us");
        host["activation_ms"] = json!(6000);
        host["probe_ready_us"] = json!(2_800_000);
        host["interruption"] = json!("WORKBENCH_SHOW_UNCONFIRMED");
        host["recovered"] = json!(true);
        host["visible"] = json!({"entry_ms":5300,"empty_ms":6100,"opened_ms":7350,
            "trigger_us":1_110_000,"switched_ms":8500,"edited_ms":8520,
            "switched_us":1_150_000,"edited_us":1_170_000,"empty_until_trigger":true,
            "reversed_selection_retained":true,"disk_unchanged":true,"source_shown":false,
            "lost_focus":false,"layout_changed":false,"source_sha256":"a".repeat(64)});
        let trace = &mut host["editor_publication"];
        for signal in [
            "opened", "active", "edit", "focus", "visible", "groups", "tabs",
        ] {
            trace["subscriptions"][signal] = json!(true);
        }
        let event = |kind, us: u64| {
            let shown = us >= 2_500_000;
            let editor = if shown { "file" } else { "none" };
            let model = match kind {
                "opened" => Some("rentgen-view"),
                "edit" => Some("file"),
                _ => None,
            };
            json!({"us":us,"kind":kind,"model":model,"active":editor,"tab":editor,
                "tabs":u8::from(shown),"visible":u8::from(shown),"view_visible":false,
                "focused":true,"dirty":shown.then_some(us >= 2_520_000)})
        };
        trace["events"] = json!([
            event("entry", 0),
            event("opened", 1_350_000),
            event("active", 2_500_000),
            event("edit", 2_520_000),
            event("activated", 2_700_000),
            event("ready", 2_800_000),
            event("recovered", 2_802_000)
        ]);
        let output = project(phase, &host, &owner).unwrap();
        assert_eq!(output["visible"]["edited_us"], 1_170_000);
        assert!(output["visible"].get("visible_ms").is_none());
        // The host can report "complete" while a real edit falls just
        // outside one or both independent deadlines.
        for (witness, observed) in [
            (1_320_722, 1_320_191),
            (1_300_000, 1_170_000),
            (1_170_000, 1_300_000),
        ] {
            let mut late = host.clone();
            late["visible"]["edited_us"] = json!(witness);
            late["editor_publication"]["events"][3]["us"] = json!(1_350_000 + observed);
            assert!(project(phase, &late, &owner).is_none());
            let report = publication::failure(&"a".repeat(40), "theia", phase, &late);
            assert_eq!(report["accepted"], false);
            assert_eq!(report["reason"], "LATE_EDIT_WINDOW_EXCEEDED");
            assert_eq!(report["edited_us"], witness);
            assert_eq!(report["publication_edit_us"], observed);
            assert_eq!(report["edit_deadline_us"], 1_300_000);
        }
        let mut invalid = host.clone();
        invalid["editor_publication"]["events"][3]["us"] = json!(u64::MAX);
        invalid["visible"]["edited_us"] = json!("private input");
        let report = publication::failure(&"a".repeat(40), "theia", phase, &invalid);
        assert_eq!(report["publication_status"], "invalid");
        assert_eq!(report["reason"], "unknown");
        assert!(report["publication_edit_us"].is_null() && report["edited_us"].is_null());
        assert!(!report.to_string().contains("private input"));
        assert!(!output.to_string().contains("unpublished"));
        for (path, value) in [
            ("/visible/empty_ms", json!(7000)),
            ("/visible/trigger_us", json!(1_100_000)),
            ("/visible/switched_ms", json!(7500)),
            ("/visible/switched_us", json!(1_180_000)),
            ("/visible/edited_us", json!(1_300_000)),
            ("/visible/edited_ms", json!(8600)),
            ("/visible/reversed_selection_retained", json!(false)),
            ("/visible/empty_until_trigger", json!(false)),
            ("/visible/source_shown", json!(true)),
            ("/editor_publication/events/1/tabs", json!(1)),
            ("/editor_publication/events/2/us", json!(2_450_000)),
            ("/editor_publication/events/3/us", json!(2_650_000)),
            ("/editor_publication/events/3/dirty", json!(false)),
            ("/editor_publication/events/3/model", json!("other")),
            ("/editor_publication/events/3/view_visible", json!(true)),
            ("/editor_publication/events/6/dirty", Value::Null),
            ("/editor_publication/subscriptions/visible", json!(false)),
            ("/interruption", json!("deferred")),
        ] {
            let mut invalid = host.clone();
            *invalid.pointer_mut(path).unwrap() = value;
            assert!(project(phase, &invalid, &owner).is_none(), "{path}");
        }
    }

    #[test]
    fn observed_overlap_must_match_the_read_and_leave_a_quiet_interval() {
        let (mut host, owner) = input("nav-reopen");
        host["companion_clock"]["initial_read_us"] = json!(341_999);
        host["companion_clock"]["marks_us"] = json!([11, 12, 13, 15, 21, 24, 1_500_000, 1_500_001]);
        host["source_overlap_ms"] = json!(341);
        assert!(project("nav-reopen", &host, &owner).is_none());
        host["source_layout_ms"] = json!(1300);
        let output = project("nav-reopen", &host, &owner).unwrap();
        assert_eq!(output["source_remaining_ms"], 959);
        for invalid in [Value::Null, json!(340), json!(342), json!(901), json!(-1)] {
            host["source_overlap_ms"] = invalid;
            assert!(project("nav-reopen", &host, &owner).is_none());
        }
        host["source_layout_ms"] = json!(1100);
        host["companion_clock"]["initial_read_us"] = json!(1_300_000);
        host["source_overlap_ms"] = json!(900);
        assert_eq!(
            project("nav-reopen", &host, &owner).unwrap()["source_remaining_ms"],
            200
        );
    }
    #[test]
    fn activation_intervals_are_ordered_bounded_and_exclude_unrecognized_fields() {
        let (mut host, owner) = input("nav-reopen");
        host["companion_clock"]["private"] = json!("omitted");
        let result = project("nav-reopen", &host, &owner).unwrap();
        assert_eq!(
            result["companion"],
            json!({"entry_ms":11,"imports_us":11,"until_activate_us":1,"contexts_us":1,
                "profile_us":2,"wasm_us":6,"services_us":3,"restore_us":136,
                "initial_read_us":80,"publish_us":1,"module_to_ready_us":161})
        );
        for (key, value) in [
            ("entry_ms", json!(23)),
            ("initial_read_us", json!(0)),
            ("initial_read_us", json!(95)),
            ("initial_read_us", json!(u64::MAX)),
            ("marks_us", json!([])),
            ("marks_us", json!([0, 1, 2, 3, 4, 6, 5, 9])),
            ("marks_us", json!([0, 1, 2, 3, 4, 5, 200, 600_000_001])),
        ] {
            let mut bad = host.clone();
            bad["companion_clock"][key] = value;
            assert!(project("nav-reopen", &bad, &owner).is_none());
        }
    }
    #[test]
    fn source_activation_is_a_closed_set_and_requires_a_verified_editor() {
        let (mut host, owner) = input("nav-reopen");
        for bad in [
            Value::Null,
            json!(1),
            json!(1000),
            json!(1101),
            json!(2501),
            json!("private"),
        ] {
            host["source_layout_ms"] = bad;
            assert!(project("nav-reopen", &host, &owner).is_none());
        }
        for good in [0, 1100, 1300, 2500] {
            host["source_layout_ms"] = json!(good);
            assert_eq!(
                project("nav-reopen", &host, &owner).unwrap()["source_layout_ms"],
                good
            );
        }
        for name in ["direct", "deferred", "refocused"] {
            host["source_activation"] = json!(name);
            let output = project("nav-reopen", &host, &owner).unwrap();
            assert_eq!(output["source_activation"], name);
            assert_eq!(output["source_activation_us"], 42);
        }
        for value in [
            Value::Null,
            json!("path"),
            json!({"direct":true}),
            json!("failed"),
        ] {
            host["source_activation"] = value;
            assert!(project("nav-reopen", &host, &owner).is_none());
        }
    }
    #[test]
    fn peer_requires_activation_and_continuous_focus_before_explicit_save() {
        let (mut host, owner) = input("nav-peer");
        for mode in ["direct", "event"] {
            host["peer_activation"] = json!(mode);
            for draft in ["direct", "passive", "deferred"] {
                host["draft_restore"] = json!(draft);
                let result = project("nav-peer", &host, &owner).unwrap();
                assert_eq!(result["peer_activation"], mode);
                assert_eq!(result["draft_restore"], draft);
            }
        }
        for key in [
            "draft_restore",
            "autosave_off",
            "focus_before_edit",
            "focus_retained",
            "peer_activation",
            "peer_activation_us",
        ] {
            for value in [json!(false), json!(0), json!("unknown"), Value::Null] {
                let mut bad = host.clone();
                bad[key] = value;
                assert!(project("nav-peer", &bad, &owner).is_none());
            }
        }
    }

    #[test]
    fn projection_requires_editor_and_supervisor_and_excludes_untrusted_fields() {
        for mode in MODES {
            let (host, owner) = input(mode);
            let clean = project(mode, &host, &owner).unwrap();
            assert!(clean.get("private").is_none());
            assert!(project("other", &host, &owner).is_none());
            for key in [
                "passed",
                "selection_restored",
                "trusted",
                "ready_ms",
                "host_rss_bytes",
                "pid",
                "navigation_storage",
                "checkpoint",
                "phase",
            ] {
                let mut bad = host.clone();
                bad[key] = Value::Null;
                assert!(project(mode, &bad, &owner).is_none());
            }
            for key in [
                "editor_process_id",
                "runtime",
                "mode",
                "schema",
                "credential_environment",
                "cleanup_complete",
                "accepted",
                "peak_job_bytes",
            ] {
                let mut bad = owner.clone();
                bad[key] = Value::Null;
                assert!(project(mode, &host, &bad).is_none());
            }
            for key in clean.as_object().unwrap().keys().filter(|k| {
                k.ends_with("_us")
                    || k.starts_with("stale_")
                    || matches!(
                        k.as_str(),
                        "selection_published"
                            | "dirty_before_reload"
                            | "dirty_retained"
                            | "explicit_save_verified"
                            | "source_verified"
                            | "source_rechecked"
                            | "selection_reloaded"
                    )
            }) {
                let mut bad = host.clone();
                bad[key] = json!(false);
                assert!(project(mode, &bad, &owner).is_none());
            }
        }
    }
    #[test]
    fn no_duplicate_or_missing_editor_or_host_in_the_three_roles() {
        let mut rows = MODES
            .into_iter()
            .enumerate()
            .map(|(i, mode)| {
                let (mut host, mut owner) = input(mode);
                host["pid"] = json!(101 + i);
                owner["editor_process_id"] = json!(201 + i);
                project(mode, &host, &owner).unwrap()
            })
            .collect::<Vec<_>>();
        assert!(distinct(&rows));
        for row in rows.clone().into_iter().map(without_pids) {
            assert!(!row.to_string().contains("pid"));
        }
        assert!(!distinct(&rows[..2]));
        let mut stale = rows.clone();
        stale[1]["host_pid"] = stale[0]["host_pid"].clone();
        assert!(!distinct(&stale));
        let mut same = rows.clone();
        same[2]["editor_pid"] = same[1]["editor_pid"].clone();
        assert!(!distinct(&same));
        rows.swap(0, 1);
        assert!(!distinct(&rows));
    }
}
