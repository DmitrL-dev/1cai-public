//! Optional delivery boundary for a trusted host serving an owned build.
use super::{binding::Binding, bsl, Phase, Request, Result, Session};
use sha2::{Digest, Sha256};
use std::io::{BufRead, Write};

const DENIED: &str = "DAP_ACCESS_DENIED";

/// Identities from the executable and the host's private scenario. No DAP
/// argument, file name or source reference is an authorization input.
pub struct RetainedBuild<'a> {
    pub build_inputs_id: &'a str,
    pub source_sha256: &'a str,
    pub scenario_sha256: &'a str,
    pub step: usize,
}

/// Serve one client of a trusted host. A build stamp is mandatory. Before
/// evaluating BSL and immediately before releasing each prepared reply batch,
/// the host must check current read access to all inputs of this build for
/// the original principal. Return a stable grant identity (including its
/// generation) or None on denial, cancellation or failure to check. A new
/// grant requires a new session even if the source bytes did not change.
///
/// The host owns the authority, transport and lifetime. Between requests an
/// idle reader blocks. Revocation takes effect at the next delivery check.
/// Copies already delivered and standalone programs remain with the caller.
pub fn serve_retained<G: Eq>(
    input: &[u8],
    step: usize,
    reader: &mut impl BufRead,
    writer: &mut impl Write,
    authorize: impl FnMut(&RetainedBuild<'_>) -> Option<G>,
) -> Result<()> {
    serve(
        input,
        step,
        option_env!("RENTGEN_EXPENSE_BUILD_INPUTS"),
        reader,
        writer,
        authorize,
    )
}

pub(super) fn serve<G: Eq>(
    input: &[u8],
    step: usize,
    stamp: Option<&str>,
    reader: &mut impl BufRead,
    writer: &mut impl Write,
    mut authorize: impl FnMut(&RetainedBuild<'_>) -> Option<G>,
) -> Result<()> {
    if input.len() > crate::MAX_SCENARIO {
        return Err("INVALID_SCENARIO");
    }
    let module = bsl::embedded_source()?.sha256;
    let binding = Binding::read(stamp, &module)?;
    let build = RetainedBuild {
        build_inputs_id: binding.id().ok_or("DAP_INPUT_MISMATCH")?,
        source_sha256: &module,
        scenario_sha256: &format!("{:x}", Sha256::digest(input)),
        step,
    };
    let initial = authorize(&build).ok_or(DENIED)?;
    let mut session = Session::with_build(input, step, stamp)?;
    let mut current = || authorize(&build).as_ref() == Some(&initial);
    session.serve_with(reader, writer, Some(&mut current))
}

// A launch can have an outstanding response when access is lost during
// configuration. Do not publish any staged response or event in that case.
pub(super) fn denied(before: Phase, request: &Request) -> Vec<serde_json::Value> {
    let mut messages = Vec::new();
    if let Phase::Configuring(seq, _) = before {
        messages.push(super::failure(seq, "launch", DENIED));
    }
    messages.push(super::failure(request.seq, &request.command, DENIED));
    if before != Phase::Terminated {
        messages.push(super::event("terminated", serde_json::json!({})));
    }
    messages
}
