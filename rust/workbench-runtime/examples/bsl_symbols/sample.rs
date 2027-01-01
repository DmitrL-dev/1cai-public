//! Only the pinned public corpus, with no editor profile or user project.
use super::protocol::Result;
use rentgen_workbench_index::{
    DispatchKind, Error, Index, Limits, Module, Receiver, Revision, Target, Unresolved,
};
use rentgen_workbench_runtime::{digest, key, path_key, semantic::hex, Edit, Runtime};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs,
    path::{Component, Path},
};

pub const ROWS: &str = "ccaa376b3621f9c319a9cc2b87e91cd816dd7a99ed1993d87a681b464d01cce5";
pub const SNAPSHOT: &str = "cef94e200ddede3a34ca692258dc1c5202cafa38a3840068e1827c9b23c67e7e";
pub const JAR: &str = "de97f571e6474c5c151cf859294f589ee01152de3b4826b43e1a80b69ee2602a";

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Callback {
    pub position: (u32, u32),
    pub idle: bool,
    pub candidate: bool,
    ordinal: usize,
    declaration: u32,
    exported: bool,
}

pub struct Case {
    pub path: String,
    pub source: String,
    pub sha: String,
    pub events: Vec<String>,
    pub declarations: BTreeMap<String, u32>,
    pub callbacks: BTreeMap<String, Vec<Callback>>,
    pub calls: BTreeMap<String, Vec<(u32, u32)>>,
}

pub fn check_jar(path: &Path) -> Result<()> {
    use sha2::{Digest, Sha256};
    use std::io::{copy, Read};
    let meta = path.symlink_metadata().map_err(|_| "JAR")?;
    if !meta.is_file() || meta.len() != 131_962_428 {
        return Err("JAR_SIZE");
    }
    let mut hasher = Sha256::new();
    let mut file = fs::File::open(path)
        .map_err(|_| "JAR")?
        .take(meta.len() + 1);
    let n = copy(&mut file, &mut hasher).map_err(|_| "JAR_READ")?;
    if n != meta.len() || hex(hasher.finalize().into()) != JAR {
        return Err("JAR_DIGEST");
    }
    Ok(())
}

fn read(path: &Path, limit: u64) -> Result<Vec<u8>> {
    use std::io::Read;
    let meta = path.symlink_metadata().map_err(|_| "FILE")?;
    if !meta.is_file() || meta.len() > limit {
        return Err("FILE_LIMIT");
    }
    let mut bytes = Vec::new();
    fs::File::open(path)
        .and_then(|f| f.take(limit + 1).read_to_end(&mut bytes))
        .map_err(|_| "READ")?;
    if bytes.len() as u64 != meta.len() {
        return Err("CHANGED");
    }
    Ok(bytes)
}

fn cases(document: &Value) -> Result<BTreeMap<&str, (&str, Vec<String>)>> {
    let rows = document["rows"].as_array().ok_or("ROWS")?;
    if document["snapshot"] != SNAPSHOT
        || document["query"] != "unlinked"
        || document["rows_sha256"] != ROWS
        || rows.len() != 82
        || hex(digest(
            &serde_json::to_vec(rows).map_err(|_| "ROW_ENCODING")?,
        )) != ROWS
    {
        return Err("ROW_DRIFT");
    }
    let mut groups = BTreeMap::new();
    for row in rows {
        let path = row["module"].as_str().ok_or("MODULE")?;
        let sha = row["module_sha256"].as_str().ok_or("HASH")?;
        let name = row["name"].as_str().ok_or("HANDLER")?;
        let (pinned, events) = groups.entry(path).or_insert((sha, Vec::new()));
        if *pinned != sha
            || name.is_empty()
            || row["unresolved"] != "FORM_HANDLER_NOT_FOUND"
            || row["line"] != Value::Null
        {
            return Err("ROW_MISMATCH");
        }
        events.push(key(name).to_string());
    }
    if groups.len() != 14 {
        return Err("GROUPS");
    }
    Ok(groups)
}

// Keep the literal sample independent of navigation policy. A local name
// without Export still belongs in the LSP comparison even if Core refuses it.
fn callbacks(
    index: &Index,
    revision: Revision,
    path: &str,
    module: &Module,
) -> Result<BTreeMap<String, Vec<Callback>>> {
    let mut result = BTreeMap::<String, Vec<Callback>>::new();
    for (ordinal, dispatch) in module.dynamic.iter().enumerate() {
        let idle = match (dispatch.kind, &dispatch.receiver) {
            (DispatchKind::Notification, Receiver::ThisObject) => false,
            (DispatchKind::IdleHandler, Receiver::Local) => true,
            _ => continue,
        };
        let Some(name) = &dispatch.name else { continue };
        let Some(entry) = module.definitions.get(name) else {
            continue;
        };
        let declaration = entry.as_ref().ok_or("AMBIGUOUS")?;
        let binding = index
            .candidate(revision, path, ordinal)
            .map_err(|_| "CORE_CALLBACK_REVISION")?;
        let candidate = match binding {
            Ok(symbol)
                if (idle || declaration.exported)
                    && symbol.module.as_ref() == path
                    && symbol.digest == module.digest
                    && symbol.line == declaration.line =>
            {
                true
            }
            Err(Unresolved::NotExported) if !idle && !declaration.exported => false,
            _ => return Err("CORE_CALLBACK_BINDING"),
        };
        result.entry(name.to_string()).or_default().push(Callback {
            position: (dispatch.line, dispatch.column),
            idle,
            candidate,
            ordinal,
            declaration: declaration.line,
            exported: declaration.exported,
        });
    }
    Ok(result)
}

pub fn load(root: &Path, report: &Path) -> Result<(Vec<Case>, Runtime)> {
    let document: Value =
        serde_json::from_slice(&read(report, 1024 * 1024)?).map_err(|_| "REPORT")?;
    let root = root.canonicalize().map_err(|_| "CORPUS")?;
    let mut data = Vec::new();
    for (relative, (sha, events)) in cases(&document)? {
        if !Path::new(relative)
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
        {
            return Err("RELATIVE");
        }
        let path = root.join(relative);
        if path.canonicalize().ok().as_ref() != Some(&path) {
            return Err("SOURCE_PATH");
        }
        let raw = read(&path, 1024 * 1024)?;
        if hex(digest(&raw)) != sha {
            return Err("SOURCE_DIGEST");
        }
        let text = String::from_utf8(raw).map_err(|_| "SOURCE_ENCODING")?;
        let cases = Case {
            path: relative.to_owned(),
            source: text,
            sha: sha.to_owned(),
            events,
            callbacks: BTreeMap::new(),
            declarations: BTreeMap::new(),
            calls: BTreeMap::new(),
        };
        data.push((relative, cases));
    }
    // Bind the same bytes in the native workbench. The comparison is
    // intentionally limited to unique declarations, local calls and literal callbacks.
    let mut runtime = Runtime::new(
        [1; 32],
        Limits {
            modules: 14,
            facts: 250_000,
        },
    );
    let rev = runtime.index().revision();
    let edits = data.iter().map(|(path, c)| Edit {
        path,
        content: Some((digest(c.source.as_bytes()), Some(&c.source))),
    });
    let batch = runtime
        .apply(rev, edits, || true)
        .map_err(|_| "CORE_SCAN")?;
    if batch.scanned != 14 {
        return Err("CORE_INVENTORY");
    }
    let mut batch_data = vec![];
    for (relative, mut case) in data {
        let id = path_key(relative).map_err(|_| "CORE_PATH")?;
        let (module, bindings) = runtime
            .index()
            .lookup(batch.update.revision, &id)
            .map_err(|_| "CORE_REVISION")?
            .ok_or("CORE_LOOKUP")?;
        for (name, symbol) in &module.definitions {
            case.declarations
                .insert(name.to_string(), symbol.as_ref().ok_or("AMBIGUOUS")?.line);
        }
        for (call, binding) in module.sites.iter().zip(bindings) {
            if let (Target::Direct(name), Ok(symbol)) = (&call.target, binding) {
                if symbol.module != id || case.declarations.get(name.as_ref()) != Some(&symbol.line)
                {
                    return Err("NONLOCAL");
                }
                case.calls
                    .entry(name.to_string())
                    .or_default()
                    .push((call.line, call.column));
            }
        }
        case.callbacks = callbacks(runtime.index(), batch.update.revision, &id, module)?;
        if case
            .events
            .iter()
            .any(|name| case.declarations.contains_key(name))
        {
            return Err("CORE_LINKED");
        }
        batch_data.push(case);
    }
    Ok((batch_data, runtime))
}

pub fn shifted(source: &str) -> String {
    match source.strip_prefix('\u{feff}') {
        Some(body) => format!("\u{feff}\n{body}"),
        None => format!("\n{source}"),
    }
}

/// Keep the original index alive across both changes. Even after a byte-for-byte
/// restore, a caller holding an earlier revision must not obtain a candidate.
pub fn check_buffers(runtime: &mut Runtime, cases: &[Case]) -> Result<()> {
    let initial = runtime.index().revision();
    let moved: Vec<_> = cases.iter().map(|case| shifted(&case.source)).collect();
    for offset in [1, 0] {
        let previous = runtime.index().revision();
        let edits = cases.iter().zip(&moved).map(|(case, shifted)| {
            let body = if offset == 1 { shifted } else { &case.source };
            Edit {
                path: &case.path,
                content: Some((digest(body.as_bytes()), Some(body))),
            }
        });
        let batch = runtime
            .apply(previous, edits, || true)
            .map_err(|_| "CORE_BUFFER_SCAN")?;
        if batch.scanned != cases.len() {
            return Err("CORE_BUFFER_INVENTORY");
        }
        let index = runtime.index();
        let revision = batch.update.revision;
        for (case, shifted) in cases.iter().zip(&moved) {
            let id = path_key(&case.path).map_err(|_| "CORE_PATH")?;
            let (module, _) = index
                .lookup(revision, &id)
                .map_err(|_| "CORE_REVISION")?
                .ok_or("CORE_LOOKUP")?;
            let body = if offset == 1 { shifted } else { &case.source };
            let mut expected = case.callbacks.clone();
            for row in expected.values_mut().flatten() {
                for stale in [initial, previous] {
                    if index.candidate(stale, &id, row.ordinal) != Err(Error::Stale) {
                        return Err("CORE_CALLBACK_STALE");
                    }
                }
                row.position.0 += offset;
                row.declaration += offset;
            }
            if module.digest != digest(body.as_bytes())
                || callbacks(index, revision, &id, module)? != expected
            {
                return Err("CORE_CALLBACK_BUFFER");
            }
        }
    }
    Ok(())
}

#[test]
fn export_changes_notification_candidates_without_changing_the_literal_sample() {
    use super::positions::{lines, literal, CallbackKind::*};
    let path = "base/form.bsl";
    let mut runtime = Runtime::new(
        [1; 32],
        Limits {
            modules: 1,
            facts: 32,
        },
    );
    for exported in [true, false] {
        // The first dispatch is not a callback. Filtered ordinals would point
        // at the wrong expression even though all three literals are identical.
        let source = format!(
            r#"Процедура Старт()
Выполнить(Команда);
Готово();
А = Новый ОписаниеОповещения("Готово", ЭтотОбъект);
Б = Новый ОписаниеОповещения("Готово", ЭтаФорма);
ПодключитьОбработчикОжидания("Готово", 1);
КонецПроцедуры
Процедура Готово(){}
КонецПроцедуры"#,
            if exported { " Экспорт" } else { "" }
        );
        let revision = runtime
            .apply(
                runtime.index().revision(),
                [Edit {
                    path,
                    content: Some((digest(source.as_bytes()), Some(&source))),
                }],
                || true,
            )
            .unwrap()
            .update
            .revision;
        let index = runtime.index();
        let (module, direct) = index.lookup(revision, path).unwrap().unwrap();
        let [Ok(target)] = direct else {
            panic!("expected one direct call");
        };
        assert_eq!(target.line, 8);
        let found = callbacks(index, revision, path, module).unwrap();
        assert_eq!(found.len(), 1);
        let rows = lines(&source);
        let observed: Vec<_> = found["готово"]
            .iter()
            .map(|callback| {
                let (span, kind) =
                    literal(&rows, callback.position, "готово", callback.idle).unwrap();
                (span.line + 1, kind, callback.candidate)
            })
            .collect();
        assert_eq!(
            observed,
            [
                (4, ThisObject, exported),
                (5, ThisForm, exported),
                (6, Idle, true)
            ]
        );
        let mut case = Case {
            path: path.into(),
            source,
            sha: hex(module.digest),
            events: vec![],
            declarations: BTreeMap::new(),
            callbacks: found,
            calls: BTreeMap::new(),
        };
        check_buffers(&mut runtime, std::slice::from_ref(&case)).unwrap();
        case.callbacks.get_mut("готово").unwrap()[0].declaration += 1;
        assert_eq!(
            check_buffers(&mut runtime, &[case]),
            Err("CORE_CALLBACK_BUFFER")
        );
    }
}

#[test]
fn no_unpinned_input_can_be_substituted() {
    let fake = serde_json::json!({"query":"unlinked","snapshot":SNAPSHOT,"rows_sha256":ROWS,
        "rows":vec![serde_json::json!({"module":"../../other.bsl"});82]});
    assert_eq!(cases(&fake).unwrap_err(), "ROW_DRIFT");
}
