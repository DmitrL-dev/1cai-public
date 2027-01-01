//! Optional binding for an owned build of the teaching form. It is fixed
//! by the builder, never taken from the scenario, client or runtime env.
//! This is an identity check, not a signature or a grant to execute code.
use super::{Result, INVALID, STALE};
use serde_json::{json, Value};

const BAD: &str = "DAP_INPUT_MISMATCH";

pub(super) struct Binding(Option<String>);

impl Binding {
    pub(super) fn read(raw: Option<&str>, module: &str) -> Result<Self> {
        let Some(stamp) = raw else {
            return Ok(Self(None));
        };
        let (id, saved) = stamp
            .strip_prefix("v1:")
            .and_then(|s| s.split_once(':'))
            .ok_or(BAD)?;
        if id.len() != 64
            || !id.bytes().all(|b| matches!(b,b'0'..=b'9'|b'a'..=b'f'))
            || saved != module
        {
            return Err(BAD);
        }
        Ok(Self(Some(id.to_owned())))
    }

    pub(super) fn id(&self) -> Option<&str> {
        self.0.as_deref()
    }

    pub(super) fn bound(&self) -> bool {
        self.0.is_some()
    }

    pub(super) fn require(&self, args: &Value) -> Result<()> {
        match (&self.0, args.get("buildInputsId")) {
            (None, None) => Ok(()),
            (Some(id), Some(value)) if value.as_str() == Some(id.as_str()) => Ok(()),
            _ => Err(BAD),
        }
    }

    pub(super) fn model(&self, args: &Value) -> Result<()> {
        self.require(args)?;
        if args.as_object().ok_or(INVALID)?.len() != 1 + usize::from(self.bound()) {
            return Err(INVALID);
        }
        Ok(())
    }

    pub(super) fn describe(&self, source: &mut Value) {
        if let Some(id) = &self.0 {
            source["adapterData"] = json!({"buildInputsId":id});
        }
    }

    pub(super) fn check_source(&self, source: &Value) -> Result<()> {
        match (&self.0, source.get("adapterData")) {
            (Some(id), Some(data)) if *data == json!({"buildInputsId":id}) => Ok(()),
            (None, data) if data.is_none_or(|v| v.get("buildInputsId").is_none()) => Ok(()),
            _ => Err(STALE),
        }
    }
}
