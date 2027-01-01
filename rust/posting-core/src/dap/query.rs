//! DAP projections of one fixed module and the current stop. No path lookup.
use super::*;
use std::collections::{BTreeMap, BTreeSet};

const MODULE: &str = "Module.bsl";
// A rooted path component for debug:/Module.bsl. Never pass it to the file system.
const VIRTUAL_PATH: &str = "/Module.bsl";
const SOURCE: u32 = 1;

fn index(v: &Value) -> Result<usize> {
    v.as_u64()
        .filter(|n| *n <= i32::MAX as u64)
        .map(|n| n as usize)
        .ok_or(INVALID)
}

fn page(args: &Value, start_key: &str, count_key: &str) -> Result<(usize, usize)> {
    let start = args.get(start_key).map_or(Ok(0), index)?;
    let count = args.get(count_key).map_or(Ok(0), index)?;
    Ok((start, if count == 0 { usize::MAX } else { count }))
}

impl Session {
    pub(super) fn source(&self) -> Value {
        // The editor uses this label for its debug URI. Only sourceReference
        // identifies the embedded bytes, and the label is never opened on disk.
        let mut source = json!({"name":MODULE,"path":VIRTUAL_PATH,"sourceReference":SOURCE,"checksums":[
            {"algorithm":"SHA256","checksum":self.cursor.report().source.sha256}
        ]});
        self.binding.describe(&mut source);
        source
    }

    fn check_source(&self, supplied: &Value, top_level_ref: bool) -> Result<()> {
        self.binding.check_source(supplied)?;
        let Some(object) = supplied.as_object() else {
            return Err(STALE);
        };
        let matched = object
            .get("sourceReference")
            .map_or(top_level_ref, |v| v == SOURCE);
        if !matched
            || object.get("name").is_some_and(|v| v != MODULE)
            || object.get("path").is_some_and(|v| v != VIRTUAL_PATH)
            || object
                .get("checksums")
                .is_some_and(|v| *v != self.source()["checksums"])
        {
            return Err(STALE);
        }
        Ok(())
    }

    fn line_in(&self, value: &Value) -> Result<usize> {
        let line = index(value)? + usize::from(!self.lines_from_one);
        if line == 0 {
            return Err(INVALID);
        }
        Ok(line)
    }

    fn line_out(&self, line: usize) -> usize {
        line - usize::from(!self.lines_from_one)
    }

    fn breakpoints(&mut self, args: &Value) -> Result<Value> {
        self.check_source(&args["source"], false)?;
        let modified = boolean(args, "sourceModified", false)?;
        let items = match args.get("breakpoints") {
            Some(v) => v.as_array().ok_or(INVALID)?.as_slice(),
            None if args.get("lines").is_none() => &[],
            _ => return Err(UNSUPPORTED),
        };
        if items.len() > 128 {
            return Err("DAP_LIMIT");
        }
        let mut verified = BTreeMap::new();
        let mut results = Vec::with_capacity(items.len());
        for item in items {
            let line = self.line_in(&item["line"])?;
            if modified
                || !item.as_object().is_some_and(|obj| {
                    obj.keys()
                        .all(|k| matches!(k.as_str(), "line" | "column" | "condition"))
                })
                || item
                    .get("column")
                    .is_some_and(|v| v.as_u64() != Some(u64::from(self.columns_from_one)))
                || !self.cursor.executable(line)
            {
                results.push(json!({"verified":false,"message":"Укажите начало пройденной строки исходного модуля."}));
                continue;
            }
            let std::collections::btree_map::Entry::Vacant(slot) = verified.entry(line) else {
                results.push(json!({"verified":false,"message":"Для этой строки уже задана точка останова."}));
                continue;
            };
            let Some(rule) =
                condition::Rule::prepare(&self.cursor.report().events, line, item.get("condition"))
            else {
                results.push(json!({"verified":false,"message":"Сравните доступные на этой строке значения, например «Пара.Значение > Остатки[Пара.Ключ]»."}));
                continue;
            };
            slot.insert(rule);
            results.push(json!({"verified":true,"line":self.line_out(line),"id":line,"source":self.source()}));
        }
        self.cursor.replace_breakpoints(verified);
        Ok(json!({"breakpoints":results}))
    }

    fn locations(&self, args: &Value) -> Result<Value> {
        self.check_source(&args["source"], false)?;
        let start = self.line_in(&args["line"])?;
        let end = args.get("endLine").map_or(Ok(start), |v| self.line_in(v))?;
        if end < start {
            return Err(INVALID);
        }
        let rows = self
            .cursor
            .report()
            .events
            .iter()
            .map(|e| e.line)
            .filter(|line| (start..=end).contains(line))
            .collect::<BTreeSet<_>>();
        Ok(
            json!({"breakpoints":rows.into_iter().map(|line|json!({"line":self.line_out(line)})).collect::<Vec<_>>()}),
        )
    }

    pub(super) fn query(&mut self, cmd: &str, args: &Value) -> Result<Value> {
        match cmd {
            "loadedSources" => return Ok(json!({"sources":[self.source()]})),
            "source" => {
                if args["sourceReference"] != SOURCE {
                    return Err(STALE);
                }
                if let Some(supplied) = args.get("source") {
                    self.check_source(supplied, true)?
                } else if self.binding.bound() {
                    return Err(STALE);
                }
                return Ok(
                    json!({"content":bsl::embedded_module(),"mimeType":"text/x-rentgen-expense-bsl"}),
                );
            }
            "setExceptionBreakpoints"
                if args["filters"] == json!([])
                    && ["exceptionOptions", "filterOptions"]
                        .iter()
                        .all(|key| args.get(*key).is_none_or(|v| v == &json!([]))) =>
            {
                return Ok(json!({"breakpoints":[]}))
            }
            "setBreakpoints" => return self.breakpoints(args),
            "breakpointLocations" => return self.locations(args),
            "threads" => {
                return Ok(json!({"threads":[{"id":THREAD,
                "name":format!("Накладная · запись шага {}",self.cursor.report().step)}]}))
            }
            _ => {}
        }
        let current = self.cursor.current().ok_or("DAP_NOT_STOPPED")?;
        // An epoch changes on *every* stop, including revisits. A bounded
        // session uses at most 8192 epochs, well inside signed DAP handles.
        let top = self.cursor.epoch() * 4 + 1;
        let locals = top + 2;
        match cmd {
            "stackTrace" => {
                if args["threadId"] != THREAD {
                    return Err(INVALID);
                }
                let (start, count) = page(args, "startFrame", "levels")?;
                let frames=current.stack.iter().enumerate().skip(start).take(count)
                    .map(|(i,frame)|json!({"id":top+i,"name":frame.function,"source":self.source(),
                        "line":self.line_out(frame.line),"column":usize::from(self.columns_from_one)}))
                    .collect::<Vec<_>>();
                Ok(json!({"stackFrames":frames,"totalFrames":current.stack.len()}))
            }
            "scopes" => {
                let id = index(&args["frameId"])?;
                if id == top + 1 {
                    return Ok(json!({"scopes":[]}));
                }
                if id != top {
                    return Err(STALE);
                }
                Ok(
                    json!({"scopes":[{"name":"Значения перед выполнением","presentationHint":"locals",
                    "variablesReference":locals,"namedVariables":current.locals.len(),"expensive":false}]}),
                )
            }
            "variables" => {
                if index(&args["variablesReference"])? != locals {
                    return Err(STALE);
                }
                let (start, count) = page(args, "start", "count")?;
                if let Some(filter) = args.get("filter") {
                    if filter == "indexed" {
                        return Ok(json!({"variables":[]}));
                    }
                    if filter != "named" {
                        return Err(INVALID);
                    }
                }
                let variables=current.locals.iter().skip(start).take(count).map(|(name,value)|
                    json!({"name":name,"evaluateName":name,"value":value.to_string(),"variablesReference":0,
                        "presentationHint":{"attributes":["readOnly"]}})).collect::<Vec<_>>();
                Ok(json!({"variables":variables}))
            }
            "evaluate" => {
                // Exact lookup only. Even a string that looks like a call must
                // already be a bounded projection produced by this event.
                if index(&args["frameId"])? != top {
                    return Err(STALE);
                }
                if !matches!(args["context"].as_str(), Some("hover" | "watch")) {
                    return Err(UNSUPPORTED);
                }
                let key = args["expression"].as_str().ok_or(INVALID)?;
                let value = current.locals.get(key).ok_or("DAP_UNKNOWN_VARIABLE")?;
                Ok(json!({"result":value.to_string(),"variablesReference":0}))
            }
            _ => Err(UNSUPPORTED),
        }
    }
}
