//! Synthetic qualified and local calls with the same spelling. Change one
//! open module at a time. No user sources or native runtime are involved.
#[path = "closed.rs"]
mod closed;

use super::positions::{lines, local, locations, table, Span};
use super::protocol::{self, Client, Result};
use rentgen_workbench_index::{Error, Limits, Target, Unresolved};
use rentgen_workbench_runtime::{digest, path_key, semantic::hex, Edit, Runtime};
use serde_json::{json, Value};
use std::{fs, path::Path};

const FILES: [&str; 2] = [
    "CommonModules/Receiving/Ext/Module.bsl",
    "CommonModules/Shipping/Ext/Module.bsl",
];
const NAME: &str = "принятьпартию";
const EXPECTED: [&str; 7] = [
    "export", "moved", "private", "renamed", "missing", "restored", "export",
];

fn bodies(step: usize) -> [String; 2] {
    let receiver = if matches!(step, 4 | 5) {
        "NoSupply"
    } else {
        "Shipping"
    };
    let gap = if (1..=4).contains(&step) { "\n\n" } else { "" };
    let export = if step == 2 { "" } else { " Экспорт" };
    let name = if matches!(step, 3 | 4) {
        "ОтдатьПартию"
    } else {
        "ПринятьПартию"
    };
    [format!("Процедура Проверить() Экспорт\n    ПринятьПартию();\n    {receiver}.ПринятьПартию();\nКонецПроцедуры\n\nПроцедура ПринятьПартию()\nКонецПроцедуры\n"),
     format!("{gap}Процедура {name}(){export}\nКонецПроцедуры\n")]
}

fn runtime() -> Runtime {
    Runtime::new(
        [73; 32],
        Limits {
            modules: 2,
            facts: 32,
        },
    )
}

fn core(runtime: &mut Runtime, step: usize, bodies: &[String; 2]) -> Result<&'static str> {
    let [caller, callee] = FILES.map(|path| path_key(path).expect("fixed relative path"));
    let prior = runtime.index().revision();
    let batch = runtime
        .apply(
            prior,
            FILES.iter().zip(bodies).map(|(&path, text)| Edit {
                path,
                content: Some((digest(text.as_bytes()), Some(text.as_str()))),
            }),
            || true,
        )
        .map_err(|_| "CROSS_APPLY")?;
    let index = runtime.index();
    let revision = index.revision();
    if revision == prior
        || batch.scanned != if step == 0 { 2 } else { 1 }
        || [&caller, &callee]
            .iter()
            .any(|name| !matches!(index.lookup(prior, name), Err(Error::Stale)))
    {
        return Err("CROSS_REVISION");
    }
    let (module, bindings) = index
        .lookup(revision, &caller)
        .map_err(|_| "CROSS_REVISION")?
        .ok_or("CROSS_CALLER")?;
    let ([a, b], [Ok(here), there]) = (module.sites.as_slice(), bindings) else {
        return Err("CROSS_SITES");
    };
    let receiver = if matches!(step, 4 | 5) {
        "nosupply"
    } else {
        "shipping"
    };
    if (a.line, a.column, b.line, b.column) != (2, 5, 3, 5)
        || !matches!(&a.target,Target::Direct(n) if &**n==NAME)
        || !matches!(&b.target,Target::Qualified{receiver:r,name:n} if &**n==NAME && &**r==receiver)
        || here.module != caller
        || here.line != 6
        || here.digest != digest(bodies[0].as_bytes())
    {
        return Err("CROSS_LOCAL");
    }
    match (step, there) {
        (0 | 1 | 6, Ok(to))
            if to.module == callee
                && to.digest == digest(bodies[1].as_bytes())
                && to.line == if step == 1 { 3 } else { 1 } =>
        {
            Ok("other_module")
        }
        (2, Err(Unresolved::NotExported)) => Ok("not_exported"),
        (3, Err(Unresolved::UnknownTarget)) => Ok("unknown_target"),
        (4 | 5, Err(Unresolved::UnknownReceiver)) => Ok("unknown_receiver"),
        _ => Err("CROSS_BINDING"),
    }
}

fn at(uri: &str, point: Span) -> Value {
    json!({"textDocument":{"uri":uri},"position":{"line":point.line,"character":point.start}})
}

// Classify the wire coordinates even when they still refer to the previous
// revision. Do not silently drop another location or use an empty result as
// positive evidence. Paths and source text never enter the report.
fn classify(
    raw: &Value,
    uris: &[String; 2],
    expected: &[(usize, Span, &'static str)],
) -> Result<Vec<&'static str>> {
    let mut result = Vec::new();
    let entries = raw.as_array().ok_or("CROSS_LOCATIONS")?;
    if entries.len() > 4 {
        return Err("CROSS_COUNT");
    }
    for item in entries {
        let side = uris
            .iter()
            .position(|uri| item["uri"] == *uri)
            .ok_or("CROSS_URI")?;
        let range = &item["range"];
        let number = |p: &Value| {
            p.as_u64()
                .and_then(|v| u32::try_from(v).ok())
                .ok_or("CROSS_RANGE")
        };
        let point = Span {
            line: number(&range["start"]["line"])?,
            start: number(&range["start"]["character"])?,
            end: number(&range["end"]["character"])?,
        };
        if number(&range["end"]["line"])? != point.line || point.start >= point.end {
            return Err("CROSS_RANGE");
        }
        let label = expected
            .iter()
            .find(|(i, spot, _)| *i == side && *spot == point)
            .map(|entry| entry.2)
            .unwrap_or("other_range");
        result.push(label);
    }
    result.sort_unstable();
    Ok(result)
}

struct Layout {
    opened: [bool; 2],
    caller_offset: u32,
    declaration: u32,
    renamed: bool,
}

fn observe(
    client: &mut Client,
    uris: &[String; 2],
    texts: &[String; 2],
    layout: Layout,
) -> Result<Value> {
    let rows = [lines(&texts[0]), lines(&texts[1])];
    let symbol = |side: usize, name: &str, point: Span, client: &mut Client| -> Result<()> {
        let raw = client.request(
            "textDocument/documentSymbol",
            json!({"textDocument":{"uri":uris[side]}}),
        )?;
        let all = table(&raw, &rows[side])?;
        if all.len() != 2 - side || all.get(name).map(Vec::as_slice) != Some(&[point][..]) {
            return Err("CROSS_SYMBOL");
        }
        Ok(())
    };
    let Layout {
        opened,
        caller_offset: offset,
        declaration,
        renamed,
    } = layout;
    let here = local(&rows[0], (6 + offset, 11), NAME)?;
    let name = if renamed {
        "отдатьпартию"
    } else {
        NAME
    };
    let there = local(&rows[1], (declaration, 11), name)?;
    // An updated documentSymbol is the synchronization point before either
    // direction is queried, including edits to the unchanged caller's target.
    // Never ask for a closed document. Querying it could mask a stale
    // index by implicitly loading its saved contents into the server.
    if opened[1] {
        symbol(1, name, there, client)?;
    }
    let direct = local(&rows[0], (2 + offset, 5), NAME)?;
    let call = local(&rows[0], (3 + offset, 14), NAME)?;
    let forward = if opened[0] {
        symbol(0, NAME, here, client)?;
        let own = client.request("textDocument/definition", at(&uris[0], direct))?;
        if locations(&own, &uris[0], &rows[0], NAME, false)? != [here] {
            return Err("CROSS_LOCAL_LSP");
        }
        let definition = client.request("textDocument/definition", at(&uris[0], call))?;
        let mut targets = vec![
            (1, there, if renamed { "renamed" } else { "provider" }),
            (0, here, "local"),
        ];
        if !opened[1] {
            targets.push((
                1,
                Span {
                    line: there.line + 2,
                    ..there
                },
                "discarded_provider",
            ));
        }
        Some(classify(&definition, uris, &targets)?)
    } else {
        None
    };
    let mut references = |side: usize, point: Span| {
        let mut request = at(&uris[side], point);
        request["context"] = json!({"includeDeclaration":false});
        let found = client.request("textDocument/references", request)?;
        let mut sites = vec![(0, call, "qualified"), (0, direct, "direct")];
        if !opened[0] {
            sites.push((
                0,
                Span {
                    line: call.line + 1,
                    ..call
                },
                "discarded_call",
            ));
            sites.push((
                0,
                Span {
                    line: direct.line + 1,
                    ..direct
                },
                "discarded_direct",
            ));
        }
        classify(&found, uris, &sites)
    };
    let local_refs = opened[0].then(|| references(0, here)).transpose()?;
    if local_refs
        .as_ref()
        .is_some_and(|links| !links.contains(&"direct"))
    {
        return Err("CROSS_LOCAL_REFERENCES");
    }
    let reverse = opened[1].then(|| references(1, there)).transpose()?;
    Ok(json!({"forward":forward,"reverse":reverse,"local":local_refs}))
}

fn probe(client: &mut Client, root: &str) -> Result<Value> {
    super::initialize(client, root)?;
    let uris = FILES.map(|path| format!("{root}/{path}"));
    let mut versions = [0u32; 2];
    let mut last = [String::new(), String::new()];
    let mut observations = vec![];
    let mut live = runtime();
    for (step, change) in EXPECTED.into_iter().enumerate() {
        let texts = bodies(step);
        let binding = core(&mut live, step, &texts)?;
        for side in 0..2 {
            let text = &texts[side];
            if *text == last[side] {
                continue;
            }
            versions[side] += 1;
            let uri = &uris[side];
            let version = versions[side];
            if version == 1 {
                client.notify(
                    "textDocument/didOpen",
                    json!({"textDocument":{"uri":uri,
                    "languageId":"bsl","version":version,"text":text}}),
                )?;
            } else {
                client.notify(
                    "textDocument/didChange",
                    json!({"textDocument":{"uri":uri,
                    "version":version},"contentChanges":[{"text":text}]}),
                )?;
            }
        }
        let lsp = observe(
            client,
            &uris,
            &texts,
            Layout {
                opened: [true, true],
                caller_offset: 0,
                declaration: if (1..=4).contains(&step) { 3 } else { 1 },
                renamed: matches!(step, 3 | 4),
            },
        )
        .inspect_err(|_| eprintln!("Cross step {step}"))?;
        let hashes = texts.each_ref().map(|s| hex(digest(s.as_bytes())));
        observations.push(
            json!({"change":change,"versions":versions,"sha256":hashes,"core":binding,"lsp":lsp}),
        );
        last = texts;
    }
    for uri in uris {
        client.notify("textDocument/didClose", json!({"textDocument":{"uri":uri}}))?;
    }
    client.request("shutdown", Value::Null)?;
    client.notify("exit", Value::Null)?;
    Ok(
        json!({"schema":1,"scope":"bsl-common-module-edits","jar_sha256":super::JAR,
        "native_executed":false,"observations":observations}),
    )
}

fn sources() -> Vec<(String, String)> {
    let xml = |element: &str, uuid: &str, name: &str, props: &str, children: &str| {
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses" version="2.20">
<{element} uuid="{uuid}"><Properties><Name>{name}</Name>{props}</Properties>{children}</{element}>
</MetaDataObject>
"#
        )
    };
    let mut all=vec![("Configuration.xml".to_owned(),xml("Configuration","01f323d4-a4f2-411d-b3c8-e5f788b17d2f",
        "RentgenDemo","","<ChildObjects><CommonModule>Receiving</CommonModule><CommonModule>Shipping</CommonModule></ChildObjects>"))];
    let props="<Global>false</Global><ClientManagedApplication>true</ClientManagedApplication><Server>true</Server><ExternalConnection>false</ExternalConnection><ServerCall>false</ServerCall>";
    let ids = [
        "0657875e-6f4d-45db-964d-09d22a70ad6f",
        "928b6c84-37fe-4301-95ab-f0b3554a9485",
    ];
    for (side, text) in bodies(0).into_iter().enumerate() {
        let name = ["Receiving", "Shipping"][side];
        all.push((
            format!("CommonModules/{name}.xml"),
            xml("CommonModule", ids[side], name, props, ""),
        ));
        all.push((FILES[side].to_owned(), text));
    }
    all
}

pub(super) enum Exercise {
    Links,
    Close,
    Reopen,
}

pub(super) fn run(java: &Path, jar: &Path, work: &Path, exercise: Exercise) -> Result<()> {
    if !java.is_absolute() || !java.is_file() || !jar.is_absolute() {
        return Err("RUNTIME");
    }
    super::sample::check_jar(jar)?;
    fs::create_dir(work).map_err(|_| "WORK_EXISTS")?;
    let work = work.canonicalize().map_err(|_| "WORK")?;
    let files = sources();
    for (name, text) in &files {
        let path = work.join(name);
        fs::create_dir_all(path.parent().ok_or("CROSS_PATH")?).map_err(|_| "CROSS_PARENT")?;
        fs::write(path, text.as_bytes()).map_err(|_| "CROSS_STAGE")?;
    }
    let root = super::file_uri(&work)?;
    let disk = work.clone();
    let report = protocol::run(java, jar, &work, true, move |client| match exercise {
        Exercise::Links => probe(client, &root),
        Exercise::Close => closed::probe(client, &root, &disk, false),
        Exercise::Reopen => closed::probe(client, &root, &disk, true),
    })?;
    for (name, text) in files {
        if fs::read(work.join(name)).map_err(|_| "CROSS_DISK")? != text.as_bytes() {
            return Err("CROSS_DISK_CHANGED");
        }
    }
    println!("{report}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_moves_export_and_receiver_changes_rebind_the_untouched_caller() {
        let mut state = runtime();
        let mut results = vec![];
        for step in 0..7 {
            let texts = bodies(step);
            local(&lines(&texts[0]), (3, 14), NAME).unwrap();
            local(&lines(&texts[0]), (6, 11), NAME).unwrap();
            results.push(core(&mut state, step, &texts).unwrap());
        }
        assert_eq!(
            results,
            [
                "other_module",
                "other_module",
                "not_exported",
                "unknown_target",
                "unknown_receiver",
                "unknown_receiver",
                "other_module"
            ]
        );
        assert_eq!(bodies(0), bodies(6));
    }

    #[test]
    fn positions_are_bound_to_one_document_and_the_current_range() {
        let uris = ["file:///here".to_string(), "file:///there".to_string()];
        let row = |uri: &str, line: u32| json!({"uri":uri,"range":{"start":{"line":line,"character":4},"end":{"line":line,"character":8}}});
        let point = Span {
            line: 2,
            start: 4,
            end: 8,
        };
        let expected = [(1, point, "provider"), (0, point, "local")];
        assert_eq!(
            classify(
                &json!([row(&uris[1], 2), row(&uris[0], 2), row(&uris[1], 0)]),
                &uris,
                &expected
            )
            .unwrap(),
            ["local", "other_range", "provider"]
        );
        assert!(classify(&json!([row("file:///unknown", 2)]), &uris, &expected).is_err());
        assert!(classify(&json!([{"uri":uris[0]}]), &uris, &expected).is_err());
    }
}
