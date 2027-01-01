//! Single synchronous caller. No imports, raw pointer dereferences or host IO.
use crate::navigation::{Request, Session};
use serde_json::json;
use std::cell::RefCell;
thread_local! {
    static SESSION:RefCell<Session>=RefCell::new(Session::default());
    static BUFFER:RefCell<Vec<u8>>=const{RefCell::new(Vec::new())};
}
#[no_mangle]
pub extern "C" fn reserve(len: usize) -> *mut u8 {
    reserve_bounded(len, 2 * 1024 * 1024)
}

#[no_mangle]
pub extern "C" fn reserve_update(len: usize) -> *mut u8 {
    reserve_bounded(
        len,
        crate::bsl_update::MAX_META + 3 * crate::bsl_update::MAX_SOURCE,
    )
}

#[no_mangle]
pub extern "C" fn reserve_resolution(len: usize) -> *mut u8 {
    use crate::bsl_update::{MAX_META, MAX_RESOLUTION, MAX_SOURCE};
    reserve_bounded(len, MAX_META + MAX_RESOLUTION + 3 * MAX_SOURCE)
}

fn reserve_bounded(len: usize, limit: usize) -> *mut u8 {
    if len == 0 || len > limit {
        return std::ptr::null_mut();
    }
    BUFFER.with_borrow_mut(|b| {
        b.resize(len, 0);
        b.as_mut_ptr()
    })
}
fn locate(raw: &[u8], offset: usize, transport_hash: bool) -> Result<(u32, bool), &'static str> {
    let (meta, data) = raw.split_at_checked(offset).ok_or("INVALID_FORM_BINDING")?;
    let req: Request = serde_json::from_slice(meta).map_err(|_| "INVALID_FORM_BINDING")?;
    let source = if transport_hash {
        // Fixed-width prefix outside the JSON. The trusted adapter computes
        // this over the exact UTF-8 bytes copied to the WASM input buffer.
        let (hash, bytes) = data
            .split_first_chunk::<32>()
            .ok_or("INVALID_FORM_BINDING")?;
        Some((
            simdutf8::basic::from_utf8(bytes).map_err(|_| "DOCUMENT_NOT_UTF8")?,
            Some(*hash),
        ))
    } else if data.is_empty() {
        None
    } else {
        Some((
            simdutf8::basic::from_utf8(&data[1..]).map_err(|_| "DOCUMENT_NOT_UTF8")?,
            None,
        ))
    };
    SESSION.with_borrow_mut(|s| s.resolve(&req, source))
}

#[no_mangle]
pub extern "C" fn run(offset: usize) -> usize {
    dispatch(offset, false)
}

#[no_mangle]
pub extern "C" fn run_hashed(offset: usize) -> usize {
    dispatch(offset, true)
}

fn dispatch(offset: usize, transport_hash: bool) -> usize {
    reply(|b| match locate(b, offset, transport_hash) {
        Ok((line, scanned)) => json!({"line":line,"scanned":scanned}),
        Err(e) => json!({"error":e}),
    })
}

#[no_mangle]
pub extern "C" fn preview_bsl_update(offset: usize) -> usize {
    reply(|b| {
        let Some((header, payload)) = b.split_at_checked(offset) else {
            return json!({"error":"BSL_UPDATE_INVALID"});
        };
        crate::bsl_update::preview(header, payload).unwrap_or_else(|e| json!({"error":e}))
    })
}

#[no_mangle]
pub extern "C" fn resolve_bsl_update(offset: usize, decisions_len: usize) -> usize {
    reply(|bytes| {
        let Some((header, tail)) = bytes.split_at_checked(offset) else {
            return json!({"error":"BSL_UPDATE_INVALID"});
        };
        let Some((decisions, payload)) = tail.split_at_checked(decisions_len) else {
            return json!({"error":"BSL_UPDATE_DECISION"});
        };
        crate::bsl_update::resolve(header, payload, decisions)
            .unwrap_or_else(|e| json!({"error":e}))
    })
}

#[no_mangle]
pub extern "C" fn correlate_git_files(offset: usize) -> usize {
    reply(|bytes| {
        let Some((header, body)) = bytes.split_at_checked(offset) else {
            return json!({"error":"GIT_BASE_MISMATCH"});
        };
        crate::git_binding::files::correlate(header, body).unwrap_or_else(|e| json!({"error":e}))
    })
}

#[no_mangle]
pub extern "C" fn navigate_git_files(offset: usize) -> usize {
    reply(|bytes| {
        let Some((header, body)) = bytes.split_at_checked(offset) else {
            return json!({"error":"GIT_BASE_MISMATCH"});
        };
        crate::git_binding::files::navigate(header, body).unwrap_or_else(|e| json!({"error":e}))
    })
}

#[no_mangle]
pub extern "C" fn correlate_git_base(offset: usize, observation_size: usize) -> usize {
    reply(|b| {
        let Some((request, payload)) = b.split_at_checked(offset) else {
            return json!({"error":"GIT_BASE_MISMATCH"});
        };
        let Some((observation, plan)) = payload.split_at_checked(observation_size) else {
            return json!({"error":"GIT_BASE_MISMATCH"});
        };
        crate::git_binding::correlate_plan(request, observation, plan)
            .unwrap_or_else(|e| json!({"error":e}))
    })
}

#[no_mangle]
pub extern "C" fn run_operation(offset: usize) -> usize {
    reply(|b| {
        let Some((command, payload)) = b.split_at_checked(offset) else {
            return json!({"error":"RUN_RECOVERY_INVALID"});
        };
        crate::operation::process(command, payload).unwrap_or_else(|e| json!({"error":e}))
    })
}

#[no_mangle]
pub extern "C" fn workbench_attachment(offset: usize) -> usize {
    reply(|bytes| {
        let Some((header, raw)) = bytes.split_at_checked(offset) else {
            return json!({"error":"WORKBENCH_BINDING_MISMATCH"});
        };
        crate::navigation::attachment::target(header, raw).unwrap_or_else(|e| json!({"error":e}))
    })
}

#[no_mangle]
pub extern "C" fn workbench_owned_review(offset: usize) -> usize {
    reply(|bytes| {
        let Some((header, raw)) = bytes.split_at_checked(offset) else {
            return json!({"error":"WORKBENCH_BINDING_MISMATCH"});
        };
        crate::navigation::attachment::owned_review(header, raw)
            .unwrap_or_else(|e| json!({"error":e}))
    })
}

#[no_mangle]
pub extern "C" fn workbench_discard_plan(offset: usize) -> usize {
    reply(|bytes| {
        let Some((header, raw)) = bytes.split_at_checked(offset) else {
            return json!({"error":"WORKBENCH_BINDING_MISMATCH"});
        };
        crate::revision::discard_plan(header, raw).unwrap_or_else(|e| json!({"error":e}))
    })
}

#[no_mangle]
pub extern "C" fn workbench_attachment_edit(offset: usize) -> usize {
    reply(|bytes| {
        let Some((header, raw)) = bytes.split_at_checked(offset) else {
            return json!({"error":"WORKBENCH_BINDING_MISMATCH"});
        };
        crate::navigation::attachment::working(header, raw).unwrap_or_else(|e| json!({"error":e}))
    })
}

#[no_mangle]
pub extern "C" fn workbench_attachment_return(offset: usize) -> usize {
    reply(|bytes| {
        let Some((header, raw)) = bytes.split_at_checked(offset) else {
            return json!({"error":"WORKBENCH_BINDING_MISMATCH"});
        };
        crate::navigation::attachment::return_to_call(header, raw)
            .unwrap_or_else(|e| json!({"error":e}))
    })
}

#[no_mangle]
pub extern "C" fn workbench_initial_source(offset: usize) -> usize {
    reply(|bytes| {
        if bytes.len() != offset {
            return json!({"error":"WORKBENCH_STATE_INVALID"});
        }
        match crate::persistence::initial_source(bytes) {
            Ok(direct) => json!({"direct":direct}),
            Err(error) => json!({"error":error}),
        }
    })
}

#[no_mangle]
pub extern "C" fn workbench_repeat_source(offset: usize) -> usize {
    reply(|bytes| {
        if bytes.len() != offset {
            return json!({"error":"WORKBENCH_STATE_INVALID"});
        }
        match crate::persistence::repeat_source(bytes) {
            Ok(repeated) => json!({"repeated":repeated}),
            Err(error) => json!({"error":error}),
        }
    })
}

#[no_mangle]
pub extern "C" fn workbench_reuse_source(offset: usize) -> usize {
    reply(|bytes| {
        if bytes.len() != offset {
            return json!({"error":"WORKBENCH_STATE_INVALID"});
        }
        match crate::persistence::reuse_source(bytes) {
            Ok(reuse) => json!({"reuse":reuse}),
            Err(error) => json!({"error":error}),
        }
    })
}

#[no_mangle]
pub extern "C" fn workbench_layout_schema() -> u32 {
    2
}

#[no_mangle]
pub extern "C" fn workbench_layout_overlap(offset: usize) -> usize {
    reply(|bytes| {
        if bytes.len() != offset {
            return json!({"error":"WORKBENCH_STATE_INVALID"});
        }
        match crate::persistence::layout_overlap(bytes) {
            Ok(ms) => json!({"overlap_ms":ms}),
            Err(error) => json!({"error":error}),
        }
    })
}

#[no_mangle]
pub extern "C" fn workbench_before_show(offset: usize) -> usize {
    reply(|bytes| {
        if bytes.len() != offset {
            return json!({"error":"WORKBENCH_STATE_INVALID"});
        }
        match crate::persistence::before_show(bytes) {
            Ok(wait) => json!({"wait_ms":wait}),
            Err(error) => json!({"error":error}),
        }
    })
}

#[no_mangle]
pub extern "C" fn workbench_before_draft(offset: usize) -> usize {
    reply(|bytes| {
        if bytes.len() != offset {
            return json!({"error":"WORKBENCH_STATE_INVALID"});
        }
        match crate::persistence::before_draft(bytes) {
            Ok(wait) => json!({"wait_ms":wait}),
            Err(error) => json!({"error":error}),
        }
    })
}

#[no_mangle]
pub extern "C" fn workbench_wait_for_focus(offset: usize) -> usize {
    reply(|bytes| {
        if bytes.len() != offset {
            return json!({"error":"WORKBENCH_STATE_INVALID"});
        }
        match crate::persistence::wait_for_focus(bytes) {
            Ok(wait) => json!({"wait":wait}),
            Err(error) => json!({"error":error}),
        }
    })
}

#[no_mangle]
pub extern "C" fn workbench_restore_focus(offset: usize) -> usize {
    reply(|bytes| {
        if bytes.len() != offset {
            return json!({"error":"WORKBENCH_STATE_INVALID"});
        }
        match crate::persistence::restore_focus(bytes) {
            Ok(decision) => json!({"decision":decision}),
            Err(error) => json!({"error":error}),
        }
    })
}

#[no_mangle]
pub extern "C" fn workbench_read_refused(offset: usize) -> usize {
    reply(|bytes| {
        if bytes.len() != offset || offset > 192 {
            return json!({"error":"WORKBENCH_STATE_INVALID"});
        }
        match serde_json::from_slice::<(&str, &str)>(bytes) {
            Ok((command, code)) => {
                json!({"refused": crate::persistence::read_refused(command, code)})
            }
            Err(_) => json!({"error":"WORKBENCH_STATE_INVALID"}),
        }
    })
}

#[no_mangle]
pub extern "C" fn workbench_version(offset: usize) -> usize {
    reply(|b| {
        let Some((header, payload)) = b.split_at_checked(offset) else {
            return json!({"error":"WORKBENCH_STATE_INVALID"});
        };
        crate::persistence::version(header, payload).unwrap_or_else(|e| json!({"error":e}))
    })
}

#[no_mangle]
pub extern "C" fn workbench_storage(offset: usize) -> usize {
    reply(|b| {
        let Some((command, payload)) = b.split_at_checked(offset) else {
            return json!({"error":"WORKBENCH_STATE_INVALID"});
        };
        crate::persistence::process(command, payload).unwrap_or_else(|e| json!({"error":e}))
    })
}

#[no_mangle]
pub extern "C" fn revision_receipt_schema() -> usize {
    // Older Companions use an equality check for the module-only ABI.
    2
}

#[no_mangle]
pub extern "C" fn retained_source_set_schema() -> usize {
    1
}

#[no_mangle]
pub extern "C" fn compare_breakpoints(offset: usize, receipts: usize, trace: usize) -> usize {
    reply(|bytes| {
        let Some((header, observations, events, sources)) = bytes
            .split_at_checked(offset)
            .and_then(|(h, b)| b.split_at_checked(receipts).map(|(o, b)| (h, o, b)))
            .and_then(|(h, o, b)| b.split_at_checked(trace).map(|(t, b)| (h, o, t, b)))
        else {
            return json!({"error":"WORKBENCH_STATE_INVALID"});
        };
        crate::revision::compare_breakpoints(header, observations, events, sources)
            .unwrap_or_else(|e| json!({"error":e}))
    })
}

#[no_mangle]
pub extern "C" fn verify_retained_inputs(offset: usize) -> usize {
    reply(|b| {
        let Some((header, payload)) = b.split_at_checked(offset) else {
            return json!({"error":"WORKBENCH_STATE_INVALID"});
        };
        crate::revision::verify_inputs(header, payload).unwrap_or_else(|e| json!({"error":e}))
    })
}

#[no_mangle]
pub extern "C" fn compare_retained_inputs(offset: usize) -> usize {
    reply(|b| {
        let Some((selection, head)) = b.split_at_checked(offset) else {
            return json!({"error":"WORKBENCH_STATE_INVALID"});
        };
        crate::revision::compare_inputs(selection, head).unwrap_or_else(|e| json!({"error":e}))
    })
}

#[no_mangle]
pub extern "C" fn compare_revision(offset: usize) -> usize {
    reply(|b| {
        let Some((selection, observations)) = b.split_at_checked(offset) else {
            return json!({"error":"WORKBENCH_STATE_INVALID"});
        };
        crate::revision::compare(selection, observations).unwrap_or_else(|e| json!({"error":e}))
    })
}

#[no_mangle]
pub extern "C" fn run_edt(offset: usize) -> usize {
    reply(|b| {
        let Some((meta, [0, bytes @ ..])) = b.split_at_checked(offset) else {
            return json!({"error":"INVALID_FORM_BINDING"});
        };
        let Ok(req) = serde_json::from_slice::<Request>(meta) else {
            return json!({"error":"INVALID_FORM_BINDING"});
        };
        let Ok(text) = simdutf8::basic::from_utf8(bytes) else {
            return json!({"error":"DOCUMENT_NOT_UTF8"});
        };
        match req.edt_handlers(text) {
            Ok(handlers) => json!(handlers),
            Err(e) => json!({"error":e}),
        }
    })
}

fn reply(operation: impl FnOnce(&[u8]) -> serde_json::Value) -> usize {
    BUFFER.with_borrow_mut(|b| {
        let response = operation(b);
        b.fill(0);
        b.clear();
        b.extend_from_slice(response.to_string().as_bytes());
        b.len()
    })
}
#[no_mangle]
pub extern "C" fn result_ptr() -> *const u8 {
    BUFFER.with_borrow(|b| b.as_ptr())
}
