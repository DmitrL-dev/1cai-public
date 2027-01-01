//! A single synchronous buffer exchange. JavaScript never allocates or frees Rust
//! objects. It can write the requested number of bytes before exactly one call.
use crate::{application, backup_impact, bsl, compare, replay, MAX_REPORT, MAX_SCENARIO};
use serde_json::json;
use std::sync::Mutex;

struct Exchange {
    input: Vec<u8>,
    output: Vec<u8>,
    ready: bool,
}

static BUFFER: Mutex<Exchange> = Mutex::new(Exchange {
    input: Vec::new(),
    output: Vec::new(),
    ready: false,
});

#[no_mangle]
pub extern "C" fn expense_input(size: usize) -> *mut u8 {
    let mut buffer = BUFFER.lock().unwrap();
    buffer.output.clear();
    buffer.ready = size > 0 && size <= MAX_SCENARIO + MAX_REPORT;
    if !buffer.ready {
        return std::ptr::null_mut();
    }
    buffer.input.resize(size, 0);
    buffer.input.as_mut_ptr()
}

#[no_mangle]
pub extern "C" fn expense_execute(kind: u32, split: usize) -> usize {
    let mut buffer = BUFFER.lock().unwrap();
    let response = if std::mem::take(&mut buffer.ready) && split <= buffer.input.len() {
        let (scenario, report) = buffer.input.split_at(split);
        match kind {
            0 if report.is_empty() => replay(scenario).map(|r| json!({"ok":true, "report":r})),
            1 => compare(scenario, report)
                .map(|c| json!({"ok":true, "matched":c.matched, "path":c.path})),
            2 if report.is_empty() => bsl::inspect(scenario).and_then(|value| {
                let mut result =
                    serde_json::to_value(value.explain()?).map_err(|_| "BSL_INVALID_RESULT")?;
                result["ok"] = true.into();
                Ok(result)
            }),
            // The optional second input is exactly one ordinal byte. Neither
            // executable text nor a previous trace is accepted from the host.
            3 => match report {
                [step] => bsl::debug(scenario, usize::from(*step)).and_then(|value| {
                    let mut result =
                        serde_json::to_value(value).map_err(|_| "BSL_INVALID_RESULT")?;
                    result["ok"] = true.into();
                    Ok(result)
                }),
                _ => Err("INVALID_STEP"),
            },
            4 => match report {
                [after, through] => {
                    crate::register::query(scenario, usize::from(*after), usize::from(*through))
                        .map(|register| json!({"ok":true, "register":register}))
                }
                _ => Err("INVALID_RANGE"),
            },
            5 if report.is_empty() => {
                application::attest(scenario).map(|receipt| json!({"ok":true, "receipt":receipt}))
            }
            6 => application::verify(scenario, report).map(|()| json!({"ok":true, "matched":true})),
            7 => crate::correct(scenario, report).map(|r| json!({"ok":true, "report":r})),
            8 => crate::query::execute(scenario, report).map(|r| json!({"ok":true, "result":r})),
            9 => match report {
                [step] => crate::print_form::issue(scenario, usize::from(*step))
                    .map(|form| json!({"ok":true, "print_form":form})),
                _ => Err("INVALID_STEP"),
            },
            10 => backup_impact::verify(scenario, report)
                .map(|comparison| json!({"ok":true, "comparison":comparison})),
            11 => match report {
                [after] => backup_impact::preview(scenario, usize::from(*after))
                    .map(|preview| json!({"ok":true, "preview":preview})),
                _ => Err("INVALID_RANGE"),
            },
            12 => crate::trial::preview(scenario, report)
                .map(|trial| json!({"ok":true, "trial":trial})),
            13 => crate::trial::verified_copy(scenario, report)
                .map(|text| json!({"ok":true, "scenario_json":text})),
            14 if report.is_empty() => crate::workspace::restore(scenario)
                .map(|(text, trace)| json!({"ok":true, "workspace_json":text, "trace":trace})),
            15 => crate::workspace::advance(scenario, report)
                .map(|(text, trace)| json!({"ok":true, "workspace_json":text, "trace":trace})),
            16 => bsl::condition::matching_visits(scenario, report)
                .map(|hits| json!({"ok":true, "hits":hits})),
            17 if report.is_empty() => {
                bsl::stock_rule::compare(scenario).map(|rule| json!({"ok":true, "rule":rule}))
            }
            18 if report.is_empty() => bsl::stock_rule::compare_register(scenario)
                .map(|comparison| json!({"ok":true, "comparison":comparison})),
            19 => match report {
                [step] => bsl::stock_rule::compare_step(scenario, usize::from(*step))
                    .map(|comparison| json!({"ok":true, "comparison":comparison})),
                _ => Err("INVALID_STEP"),
            },
            20 => match report {
                [step] => bsl::stock_rule::compare_path(scenario, usize::from(*step))
                    .map(|path| json!({"ok":true, "path":path})),
                _ => Err("INVALID_STEP"),
            },
            _ => Err("INVALID_SCENARIO"),
        }
    } else {
        Err("INVALID_SCENARIO")
    };
    let value = response.unwrap_or_else(|code| json!({"ok":false, "error":code}));
    buffer.output = serde_json::to_vec(&value).unwrap();
    buffer.input.fill(0);
    buffer.output.len()
}

#[no_mangle]
pub extern "C" fn expense_output() -> *const u8 {
    BUFFER.lock().unwrap().output.as_ptr()
}
