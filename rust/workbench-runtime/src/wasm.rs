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
    if len == 0 || len > 2 * 1024 * 1024 {
        return std::ptr::null_mut();
    }
    BUFFER.with_borrow_mut(|b| {
        b.resize(len, 0);
        b.as_mut_ptr()
    })
}
fn locate(raw: &[u8], offset: usize) -> Result<(u32, bool), &'static str> {
    let (meta, data) = raw.split_at_checked(offset).ok_or("INVALID_FORM_BINDING")?;
    let req: Request = serde_json::from_slice(meta).map_err(|_| "INVALID_FORM_BINDING")?;
    let text = if data.is_empty() {
        None
    } else {
        Some(std::str::from_utf8(&data[1..]).map_err(|_| "DOCUMENT_NOT_UTF8")?)
    };
    SESSION.with_borrow_mut(|s| s.locate(&req, text))
}
#[no_mangle]
pub extern "C" fn run(offset: usize) -> usize {
    BUFFER.with_borrow_mut(|b| {
        let response = match locate(b, offset) {
            Ok((line, scanned)) => json!({"line":line,"scanned":scanned}),
            Err(e) => json!({"error":e}),
        };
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
