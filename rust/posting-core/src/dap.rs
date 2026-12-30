//! Read-only DAP replay of a command evaluated by the embedded interpreter.
//! The process fixes the scenario and module before reading any client bytes.
//! The client can select stops, never a path, program, formula or executable.
mod cursor;
mod query;
mod wire;

use cursor::{Cursor, Stop};
use rentgen_posting_core::bsl;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::{self, BufRead, Write};
use wire::Request;

type Result<T> = std::result::Result<T, &'static str>;
const INVALID: &str = "DAP_INVALID_ARGUMENTS";
const UNSUPPORTED: &str = "DAP_UNSUPPORTED";
const STATE: &str = "DAP_INVALID_STATE";
const STALE: &str = "DAP_STALE_REFERENCE";
const THREAD: u32 = 1;
const MAX_REQUESTS: u32 = 8192;

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Initial,
    Ready,
    Configuring(u32, bool),
    Stopped,
    Terminated,
    Closed,
}

struct Session {
    cursor: Cursor,
    scenario: String,
    phase: Phase,
    lines_from_one: bool,
    columns_from_one: bool,
}

fn boolean(input: &Value, key: &str, default: bool) -> Result<bool> {
    input
        .get(key)
        .map_or(Ok(default), |v| v.as_bool().ok_or(INVALID))
}

fn response(seq: u32, command: &str, body: Value) -> Value {
    json!({"type":"response","request_seq":seq,"command":command,"success":true,"body":body})
}

fn failure(seq: u32, command: &str, code: &str) -> Value {
    json!({"type":"response","request_seq":seq,"command":command,"success":false,"message":code})
}

fn event(name: &str, body: Value) -> Value {
    json!({"type":"event","event":name,"body":body})
}

impl Session {
    fn new(input: &[u8], step: usize) -> Result<Self> {
        Ok(Self {
            cursor: Cursor::new(bsl::debug(input, step)?)?,
            scenario: format!("{:x}", Sha256::digest(input)),
            phase: Phase::Initial,
            lines_from_one: true,
            columns_from_one: true,
        })
    }

    fn stop(&mut self, stop: Stop) -> Value {
        if stop == Stop::End {
            self.phase = Phase::Terminated;
            return event("terminated", json!({}));
        }
        self.phase = Phase::Stopped;
        let mut body = json!({"threadId": THREAD, "allThreadsStopped": true});
        body["reason"] = match stop {
            Stop::Entry => json!("entry"),
            Stop::Step => json!("step"),
            Stop::Breakpoint(line) => {
                body["hitBreakpointIds"] = json!([line]);
                json!("breakpoint")
            }
            Stop::End => unreachable!(),
        };
        event("stopped", body)
    }

    fn dispatch(&mut self, request: &Request) -> Result<Vec<Value>> {
        let cmd = request.command.as_str();
        let args = &request.arguments;
        let reply = |body| response(request.seq, cmd, body);
        if cmd == "disconnect" {
            let mut output = Vec::new();
            if let Phase::Configuring(seq, _) = self.phase {
                output.push(failure(seq, "launch", "DAP_DISCONNECTED"));
            }
            self.phase = Phase::Closed;
            output.push(reply(json!({})));
            return Ok(output);
        }
        match self.phase {
            Phase::Initial if cmd == "initialize" => {
                if args.get("pathFormat").is_some_and(|v| v != "path")
                    || args["adapterID"].as_str().is_none_or(str::is_empty)
                {
                    return Err(INVALID);
                }
                let lines = boolean(args, "linesStartAt1", true)?;
                let columns = boolean(args, "columnsStartAt1", true)?;
                self.lines_from_one = lines;
                self.columns_from_one = columns;
                self.phase = Phase::Ready;
                Ok(vec![reply(json!({
                    "supportsConfigurationDoneRequest":true,
                    "supportsStepBack":true,
                    "supportsLoadedSourcesRequest":true,
                    "supportsBreakpointLocationsRequest":true,
                    "supportsEvaluateForHovers":true,
                    "exceptionBreakpointFilters":[]
                }))])
            }
            Phase::Ready if cmd == "launch" => {
                // The executable and the only readable file are CLI arguments.
                // The optional digests allow an editor to require its exact inputs.
                if boolean(args, "noDebug", false)?
                    || args.as_object().ok_or(INVALID)?.keys().any(|key| {
                        !matches!(
                            key.as_str(),
                            "type"
                                | "request"
                                | "name"
                                | "noDebug"
                                | "stopOnEntry"
                                | "sourceSha256"
                                | "scenarioSha256"
                                | "__sessionId"
                                | "__configurationTarget"
                                | "__origin"
                        )
                    })
                {
                    return Err(UNSUPPORTED);
                }
                for (key, expected) in [
                    ("sourceSha256", &self.cursor.report().source.sha256),
                    ("scenarioSha256", &self.scenario),
                ] {
                    if args
                        .get(key)
                        .is_some_and(|v| v.as_str() != Some(expected.as_str()))
                    {
                        return Err("DAP_INPUT_MISMATCH");
                    }
                }
                self.phase = Phase::Configuring(request.seq, boolean(args, "stopOnEntry", false)?);
                Ok(vec![event("initialized", json!({}))])
            }
            Phase::Configuring(seq, entry) if cmd == "configurationDone" => {
                let stop = self.cursor.start(entry)?;
                Ok(vec![
                    reply(json!({})),
                    response(seq, "launch", json!({})),
                    self.stop(stop),
                ])
            }
            Phase::Stopped
                if matches!(
                    cmd,
                    "next" | "continue" | "stepIn" | "stepOut" | "stepBack" | "reverseContinue"
                ) =>
            {
                if args["threadId"] != THREAD
                    || args.get("granularity").is_some_and(|v| v != "statement")
                    || args.get("targetId").is_some()
                {
                    return Err(INVALID);
                }
                let stop = self.cursor.resume(cmd)?;
                let body = if cmd == "continue" {
                    json!({"allThreadsContinued":true})
                } else {
                    json!({})
                };
                Ok(vec![reply(body), self.stop(stop)])
            }
            Phase::Configuring(..) | Phase::Stopped => Ok(vec![reply(self.query(cmd, args)?)]),
            Phase::Terminated if cmd == "threads" => Ok(vec![reply(json!({"threads":[]}))]),
            _ => Err(STATE),
        }
    }

    fn serve(&mut self, reader: &mut impl BufRead, writer: &mut impl Write) -> Result<()> {
        let mut outgoing = 0u32;
        for expected in 1..=MAX_REQUESTS {
            let Some(request) = wire::read(reader)? else {
                return Ok(());
            };
            if request.seq != expected {
                return Err("DAP_SEQUENCE");
            }
            let messages = self
                .dispatch(&request)
                .unwrap_or_else(|code| vec![failure(request.seq, &request.command, code)]);
            for mut message in messages {
                outgoing += 1;
                message["seq"] = json!(outgoing);
                wire::write(writer, &message)?;
            }
            if self.phase == Phase::Closed {
                return Ok(());
            }
        }
        Err("DAP_LIMIT")
    }
}

pub(super) fn run(input: &[u8], step: usize) -> Result<()> {
    Session::new(input, step)?.serve(&mut io::stdin().lock(), &mut io::stdout().lock())
}

#[cfg(test)]
mod tests;
