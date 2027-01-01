use rentgen_posting_core::{
    application, bsl, compare, correct, dap, replay, MAX_OPERATION, MAX_REPORT, MAX_SCENARIO,
};
use std::ffi::OsStr;
use std::fs::OpenOptions;
use std::io::{self, Read, Write};
use std::process::ExitCode;

#[cfg(target_os = "linux")]
mod journal;

fn read(path: &OsStr, limit: usize, invalid: &'static str) -> Result<Vec<u8>, &'static str> {
    let mut bytes = Vec::new();
    let read: Box<dyn Read> = if path == "-" {
        Box::new(io::stdin().lock())
    } else {
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.custom_flags(libc::O_NONBLOCK | libc::O_NOCTTY);
        }
        let file = options.open(path).map_err(|_| "READ_FAILED")?;
        if !file.metadata().map_err(|_| "READ_FAILED")?.is_file() {
            return Err("READ_FAILED");
        }
        Box::new(file)
    };
    read.take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "READ_FAILED")?;
    if bytes.len() > limit {
        return Err(invalid);
    }
    Ok(bytes)
}

// The backup preflight commits to exactly what "journal report" writes.
fn json_line(value: &impl serde::Serialize) -> Result<Vec<u8>, &'static str> {
    let mut bytes = serde_json::to_vec(value).map_err(|_| "WRITE_FAILED")?;
    bytes.push(b'\n');
    Ok(bytes)
}

fn print(value: impl serde::Serialize) -> Result<(), &'static str> {
    let bytes = json_line(&value)?;
    io::stdout()
        .lock()
        .write_all(&bytes)
        .map_err(|_| "WRITE_FAILED")
}

fn position(value: &OsStr, min: usize, invalid: &'static str) -> Result<usize, &'static str> {
    let raw = value.to_str().ok_or(invalid)?;
    raw.parse::<usize>()
        .ok()
        .filter(|n| {
            (min..=rentgen_posting_core::history::MAX_COMMANDS).contains(n) && n.to_string() == raw
        })
        .ok_or(invalid)
}

fn show_form(input: &[u8], step: &OsStr) -> Result<(), &'static str> {
    print(rentgen_posting_core::print_form::issue(
        input,
        position(step, 1, "INVALID_STEP")?,
    )?)
}

fn show_register(input: &[u8], after: &OsStr, through: &OsStr) -> Result<(), &'static str> {
    print(rentgen_posting_core::register::query(
        input,
        position(after, 0, "INVALID_RANGE")?,
        position(through, 0, "INVALID_RANGE")?,
    )?)
}

fn transfer_plan(
    scenario: &OsStr,
    report: &OsStr,
    run: &OsStr,
) -> Result<(Vec<u8>, rentgen_posting_core::transfer::Plan), &'static str> {
    if scenario == "-" || report == "-" {
        return Err("USAGE: rentgen-expense --help");
    }
    let input = read(scenario, MAX_SCENARIO, "INVALID_SCENARIO")?;
    let observed = read(report, MAX_REPORT, "INVALID_REPORT")?;
    let plan = rentgen_posting_core::transfer::plan(
        &input,
        &observed,
        run.to_str().ok_or("INVALID_RUN_ID")?,
    )?;
    Ok((input, plan))
}

fn execute() -> Result<bool, &'static str> {
    let args = std::env::args_os().skip(1).collect::<Vec<_>>();
    match args.as_slice() {
        [action, scenario, report, run] if action == "transfer-plan" => {
            print(transfer_plan(scenario, report, run)?.1)?;
            Ok(true)
        }
        [action, rest @ ..] if action == "journal" => {
            #[cfg(target_os = "linux")]
            {
                journal::execute(rest)?;
                Ok(true)
            }
            #[cfg(not(target_os = "linux"))]
            {
                let _ = rest;
                Err("LINUX_JOURNAL_REQUIRED")
            }
        }
        [action, path] if action == "workspace" => {
            let bytes = read(path, MAX_SCENARIO, "INVALID_WORKSPACE")?;
            let (text, _) = rentgen_posting_core::workspace::restore(&bytes)?;
            io::stdout()
                .lock()
                .write_all(text.as_bytes())
                .map_err(|_| "WRITE_FAILED")?;
            Ok(true)
        }
        [action, path, history]
            if action == "advance-workspace" && !(path == "-" && history == "-") =>
        {
            let (text, _) = rentgen_posting_core::workspace::advance(
                &read(path, MAX_SCENARIO, "INVALID_WORKSPACE")?,
                &read(history, MAX_SCENARIO, "INVALID_SCENARIO")?,
            )?;
            io::stdout()
                .lock()
                .write_all(text.as_bytes())
                .map_err(|_| "WRITE_FAILED")?;
            Ok(true)
        }
        [action, path] if action == "compare-stock-rule" => {
            print(bsl::stock_rule::compare(&read(
                path,
                MAX_SCENARIO,
                "INVALID_SCENARIO",
            )?)?)?;
            Ok(true)
        }
        [action, path] if action == "compare-stock-register" => {
            print(bsl::stock_rule::compare_register(&read(
                path,
                MAX_SCENARIO,
                "INVALID_SCENARIO",
            )?)?)?;
            Ok(true)
        }
        [action, path, step] if action == "compare-stock-step" => {
            print(bsl::stock_rule::compare_step(
                &read(path, MAX_SCENARIO, "INVALID_SCENARIO")?,
                position(step, 1, "INVALID_STEP")?,
            )?)?;
            Ok(true)
        }
        [action, path, step] if action == "compare-stock-path" => {
            print(bsl::stock_rule::compare_path(
                &read(path, MAX_SCENARIO, "INVALID_SCENARIO")?,
                position(step, 1, "INVALID_STEP")?,
            )?)?;
            Ok(true)
        }
        [action, path, change] if action == "trial" && !(path == "-" && change == "-") => {
            print(rentgen_posting_core::trial::preview(
                &read(path, MAX_SCENARIO, "INVALID_SCENARIO")?,
                &read(change, MAX_OPERATION, "INVALID_TRIAL")?,
            )?)?;
            Ok(true)
        }
        [action, path, report] if action == "trial-copy" && !(path == "-" && report == "-") => {
            let text = rentgen_posting_core::trial::verified_copy(
                &read(path, MAX_SCENARIO, "INVALID_SCENARIO")?,
                &read(report, MAX_REPORT, "INVALID_TRIAL")?,
            )?;
            // The file is exactly the byte sequence pinned by trial_sha256.
            io::stdout()
                .lock()
                .write_all(text.as_bytes())
                .map_err(|_| "WRITE_FAILED")?;
            Ok(true)
        }
        [action, path, change] if action == "correct" && !(path == "-" && change == "-") => {
            let input = read(path, MAX_SCENARIO, "INVALID_SCENARIO")?;
            let change = read(change, MAX_OPERATION, "INVALID_CORRECTION")?;
            print(correct(&input, &change)?)?;
            Ok(true)
        }
        [action] if action == "describe" => {
            print(application::describe()?)?;
            Ok(true)
        }
        [action, path] if action == "attest" => {
            let input = read(path, MAX_SCENARIO, "INVALID_SCENARIO")?;
            print(application::attest(&input)?)?;
            Ok(true)
        }
        [action, path, receipt]
            if action == "verify-receipt" && !(path == "-" && receipt == "-") =>
        {
            let input = read(path, MAX_SCENARIO, "INVALID_SCENARIO")?;
            let raw = read(receipt, application::MAX_RECEIPT, "INVALID_RECEIPT")?;
            application::verify(&input, &raw)?;
            print(serde_json::json!({"matched":true}))?;
            Ok(true)
        }
        [action, path] if action == "run" => {
            print(replay(&read(path, MAX_SCENARIO, "INVALID_SCENARIO")?)?)?;
            Ok(true)
        }
        [action, path, index] if action == "dap" && path != "-" => {
            let step = position(index, 1, "INVALID_STEP")?;
            let input = read(path, MAX_SCENARIO, "INVALID_SCENARIO")?;
            dap::run(&input, step)?;
            Ok(true)
        }
        [action, path, index] if action == "debug-bsl" => {
            let step = position(index, 1, "INVALID_STEP")?;
            let input = read(path, MAX_SCENARIO, "INVALID_SCENARIO")?;
            print(bsl::debug(&input, step)?)?;
            Ok(true)
        }
        [action, path, after, through] if action == "register" => {
            show_register(
                &read(path, MAX_SCENARIO, "INVALID_SCENARIO")?,
                after,
                through,
            )?;
            Ok(true)
        }
        [action, path, step] if action == "print-form" => {
            show_form(&read(path, MAX_SCENARIO, "INVALID_SCENARIO")?, step)?;
            Ok(true)
        }
        [action, path, query] if action == "query" && !(path == "-" && query == "-") => {
            print(rentgen_posting_core::query::execute(
                &read(path, MAX_SCENARIO, "INVALID_SCENARIO")?,
                &read(query, MAX_OPERATION, "INVALID_QUERY")?,
            )?)?;
            Ok(true)
        }
        [action, path] if action == "run-bsl" || action == "explain-bsl" => {
            let inspected = bsl::inspect(&read(path, MAX_SCENARIO, "INVALID_SCENARIO")?)?;
            if action == "run-bsl" {
                print(inspected.report)?;
                return Ok(true);
            }
            let explanation = inspected.explain()?;
            print(&explanation)?;
            Ok(explanation.comparison.matched)
        }
        [action, path, report] if action == "compare" && !(path == "-" && report == "-") => {
            let result = compare(
                &read(path, MAX_SCENARIO, "INVALID_SCENARIO")?,
                &read(report, MAX_REPORT, "INVALID_REPORT")?,
            )?;
            print(&result)?;
            Ok(result.matched)
        }
        [arg] if arg == "--help" || arg == "-h" => {
            println!("rentgen-expense dap <scenario.json> STEP");
            println!("rentgen-expense print-form <scenario.json|-> STEP");
            println!("rentgen-expense query <scenario.json|-> <query.json|->");
            println!("rentgen-expense transfer-plan SCENARIO REPORT RUN_ID");
            #[cfg(target_os = "linux")]
            println!("rentgen-expense journal transfer NEW_DIR SCENARIO REPORT RUN_ID TRUSTED_PLAN_SHA256 THROUGH");
            println!("rentgen-expense trial <scenario.json|-> <change.json|->");
            println!("rentgen-expense compare-stock-rule <scenario.json|->");
            println!("rentgen-expense compare-stock-register <scenario.json|->");
            println!("rentgen-expense compare-stock-step <scenario.json|-> <step>");
            println!("rentgen-expense compare-stock-path <scenario.json|-> <step>");
            println!("rentgen-expense workspace <workspace.json|->");
            println!("rentgen-expense advance-workspace <workspace.json|-> <scenario.json|->");
            println!("rentgen-expense trial-copy <scenario.json|-> <trial.json|->");
            println!("rentgen-expense correct <scenario.json|-> <change.json|->");
            println!("rentgen-expense describe\nrentgen-expense attest <scenario.json|->\nrentgen-expense verify-receipt <scenario.json|-> <receipt.json|->");
            println!("rentgen-expense run <scenario.json|->\nrentgen-expense run-bsl <scenario.json|->\nrentgen-expense explain-bsl <scenario.json|->\nrentgen-expense debug-bsl <scenario.json|-> STEP\nrentgen-expense register <scenario.json|-> AFTER THROUGH\nrentgen-expense compare <scenario.json|-> <report.json|->");
            #[cfg(target_os = "linux")]
            println!("rentgen-expense journal query DIR <query.json|->\nrentgen-expense journal print-form DIR STEP");
            #[cfg(target_os = "linux")]
            println!("rentgen-expense journal check-backup FILE TRUSTED_SHA256\nrentgen-expense journal compare-backups BASE_FILE BASE_SHA256 CURRENT_FILE CURRENT_SHA256");
            #[cfg(target_os = "linux")]
            println!("rentgen-expense journal backup-delta DIR BASE_FILE BASE_SHA256 DELTA_FILE\nrentgen-expense journal restore-delta NEW_DIR BASE_FILE BASE_SHA256 DELTA_FILE DELTA_SHA256");
            #[cfg(target_os = "linux")]
            println!("rentgen-expense journal history-users DIR\nrentgen-expense journal bind-users DIR <identities.json|->\nrentgen-expense journal access DIR EXPECTED_REVISION <policy.json|->\nrentgen-expense journal permissions DIR\nrentgen-expense journal serve DIR CHANNEL CONNECTIONS\nrentgen-expense journal call CHANNEL OWNER_UID <request.json|->");
            #[cfg(target_os = "linux")]
            println!("rentgen-expense journal init DIR <opening.json|->\nrentgen-expense journal apply DIR <operation.json|->\nrentgen-expense journal attest DIR\nrentgen-expense journal correct DIR REQUEST_ID SCENARIO_SHA256 <change.json|->\nrentgen-expense journal report DIR\nrentgen-expense journal export DIR\nrentgen-expense journal register DIR AFTER THROUGH\nrentgen-expense journal backup DIR FILE\nrentgen-expense journal restore NEW_DIR FILE TRUSTED_SHA256");
            Ok(true)
        }
        _ => Err("USAGE: rentgen-expense --help"),
    }
}

fn main() -> ExitCode {
    match execute() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(error) => {
            eprintln!("{error}");
            ExitCode::from(2)
        }
    }
}
