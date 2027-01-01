//! Two owned, simultaneously open modules. Only the receiver or export
//! changes, never the literal or its coordinates. No user files are read.
use super::positions::{lines, local, locations, table, Span};
use super::protocol::{self, Client, Result};
use rentgen_workbench_index::{DispatchKind, Error, Limits, Receiver, Revision, Unresolved};
use rentgen_workbench_runtime::{digest, semantic::hex, Edit, Runtime};
use serde::Serialize;
use serde_json::{json, Value};
use std::{fs, path::Path};

const PATHS: [&str; 2] = ["base/first.bsl", "base/second.bsl"];
const NAME: &str = "откликнавыбор";

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Variant {
    Object,
    Form,
    Argument,
    Private,
}

use Variant::*;

// The untouched module is queried again after every edit to the other one.
const STEPS: [[Variant; 2]; 7] = [
    [Object, Object],
    [Form, Object],
    [Argument, Object],
    [Private, Object],
    [Private, Argument],
    [Object, Argument],
    [Object, Object],
];

fn source(side: usize, variant: Variant) -> String {
    let receiver = match variant {
        Object | Private => "ЭтотОбъект",
        Form => "ЭтаФорма",
        Argument => "Получатель",
    };
    let gap = if side == 0 { "" } else { "\n\n" };
    let export = if variant == Private {
        ""
    } else {
        " Экспорт"
    };
    format!(
        r#"Процедура Проверить(Получатель)
    ОткликНаВыбор(1, 2);
    Ответ = Новый ОписаниеОповещения("ОткликНаВыбор", {receiver});
КонецПроцедуры

{gap}Процедура ОткликНаВыбор(Результат, Параметры){export}
КонецПроцедуры
"#
    )
}

fn apply(runtime: &mut Runtime, bodies: &[String; 2], step: usize) -> Result<Revision> {
    let previous = runtime.index().revision();
    let edits = PATHS.iter().zip(bodies).map(|(&path, text)| Edit {
        path,
        content: Some((digest(text.as_bytes()), Some(text.as_str()))),
    });
    let batch = runtime
        .apply(previous, edits, || true)
        .map_err(|_| "PAIR_SCAN")?;
    let changed = if step == 0 { 2 } else { 1 };
    if batch.scanned != changed || batch.update.revision == previous {
        return Err("PAIR_CHANGED_SET");
    }
    for path in PATHS {
        if runtime.index().candidate(previous, path, 0) != Err(Error::Stale) {
            return Err("PAIR_OLD_REVISION");
        }
    }
    Ok(batch.update.revision)
}

// Check a regular call in the same body first. It must remain local and
// usable even if a notification can no longer name a candidate.
fn core(runtime: &Runtime, side: usize, variant: Variant, body: &str) -> Result<&'static str> {
    let path = PATHS[side];
    let index = runtime.index();
    let rev = index.revision();
    let (module, bindings) = index
        .lookup(rev, path)
        .map_err(|_| "PAIR_REVISION")?
        .ok_or("PAIR_MODULE")?;
    let ([Ok(target)], [call], [dispatch]) =
        (bindings, module.sites.as_slice(), module.dynamic.as_slice())
    else {
        return Err("PAIR_SITES");
    };
    if target.module.as_ref() != path
        || target.digest != digest(body.as_bytes())
        || target.line != [6, 8][side]
        || (call.line, call.column) != (2, 5)
        || dispatch.kind != DispatchKind::Notification
        || dispatch.line != 3
        || dispatch.name.as_deref() != Some(NAME)
        || dispatch.receiver
            != if variant == Argument {
                Receiver::Unknown
            } else {
                Receiver::ThisObject
            }
    {
        return Err("PAIR_ORIGIN");
    }
    match (variant, index.candidate(rev, path, 0)) {
        (Object | Form, Ok(Ok(symbol))) if &symbol == target => Ok("local"),
        (Argument, Ok(Err(Unresolved::ComputedReceiver))) => Ok("computed"),
        (Private, Ok(Err(Unresolved::NotExported))) => Ok("not_exported"),
        _ => Err("PAIR_BINDING"),
    }
}

fn positions(body: &str) -> Result<(Span, Span)> {
    let rows = lines(body);
    let call = local(&rows, (2, 5), NAME)?;
    let (prefix, rest) = rows
        .get(2)
        .and_then(|s| s.split_once('"'))
        .ok_or("PAIR_LITERAL")?;
    let (name, _) = rest.split_once('"').ok_or("PAIR_LITERAL")?;
    if name.to_lowercase() != NAME {
        return Err("PAIR_NAME");
    }
    let start = prefix.encode_utf16().count() as u32;
    let site = Span {
        line: 2,
        start,
        end: start + 2 + name.encode_utf16().count() as u32,
    };
    Ok((call, site))
}

fn server(client: &mut Client, uri: &str, body: &str, side: usize) -> Result<bool> {
    let rows = lines(body);
    let document = json!({"uri":uri});
    let symbols = client.request(
        "textDocument/documentSymbol",
        json!({"textDocument":document}),
    )?;
    let table = table(&symbols, &rows)?;
    let Some([point]) = table.get(NAME).map(Vec::as_slice) else {
        return Err("PAIR_SYMBOL");
    };
    if table.len() != 2 || point.line != [5, 7][side] {
        return Err("PAIR_DECLARATION");
    }
    let (call, literal) = positions(body)?;
    let mut definition = |site: Span, offset: u32| -> Result<Vec<Span>> {
        let response = client.request("textDocument/definition", json!({
            "textDocument":document, "position":{"line":site.line,"character":site.start + offset}
        }))?;
        locations(&response, uri, &rows, NAME, false)
    };
    if definition(call, 0)? != [*point] {
        return Err("PAIR_DIRECT_DEFINITION");
    }
    let found = definition(literal, 1)?;
    let refs = client.request(
        "textDocument/references",
        json!({
            "textDocument":document, "position":{"line":point.line,"character":point.start},
            "context":{"includeDeclaration":false}
        }),
    )?;
    let refs = locations(&refs, uri, &rows, NAME, true)?;
    directions(*point, call, literal, &found, &refs)
}

fn directions(
    point: Span,
    call: Span,
    literal: Span,
    found: &[Span],
    refs: &[Span],
) -> Result<bool> {
    if found == [point] && refs == [call, literal] {
        Ok(true)
    } else if found.is_empty() && refs == [call] {
        Ok(false)
    } else {
        Err("PAIR_CALLBACK_DIRECTIONS")
    }
}

fn probe(client: &mut Client, root: &str) -> Result<Value> {
    super::initialize(client, root)?;
    let mut runtime = Runtime::new(
        [42; 32],
        Limits {
            modules: 2,
            facts: 64,
        },
    );
    let mut observations = Vec::new();
    let uris = PATHS.map(|path| format!("{root}/{path}"));
    let mut versions = [0; 2];
    let mut first = None;
    for (step, variants) in STEPS.iter().enumerate() {
        let bodies = [source(0, variants[0]), source(1, variants[1])];
        let rev = apply(&mut runtime, &bodies, step)?;
        let initial = *first.get_or_insert(rev);
        for side in 0..2 {
            if step != 0 && variants[side] == STEPS[step - 1][side] {
                continue;
            }
            versions[side] += 1;
            let text = &bodies[side];
            let uri = &uris[side];
            let version = versions[side];
            if step == 0 {
                client.notify(
                    "textDocument/didOpen",
                    json!({
                        "textDocument":{"uri":uri,"version":version,"languageId":"bsl","text":text}
                    }),
                )?;
            } else {
                client.notify("textDocument/didChange", json!({
                    "textDocument":{"uri":uri,"version":version},"contentChanges":[{"text":text}]
                }))?;
            }
        }
        let mut pair = Vec::new();
        for side in 0..2 {
            if step != 0 && runtime.index().candidate(initial, PATHS[side], 0) != Err(Error::Stale)
            {
                return Err("PAIR_INITIAL_REVISION");
            }
            let body = &bodies[side];
            let variant = variants[side];
            let context =
                |_err: &&str| eprintln!("Pair step {step}, module {side}, variant {variant:?}");
            let state = core(&runtime, side, variant, body).inspect_err(context)?;
            let bound = server(client, &uris[side], body, side).inspect_err(context)?;
            pair.push(
                json!({"version":versions[side],"variant":variant,"core":state,
                "lsp_both":bound,"sha256":hex(digest(body.as_bytes()))}),
            );
        }
        observations.push(pair);
    }
    for uri in uris {
        client.notify("textDocument/didClose", json!({"textDocument":{"uri":uri}}))?;
    }
    client.request("shutdown", Value::Null)?;
    client.notify("exit", Value::Null)?;
    Ok(
        json!({"schema":1,"scope":"bsl-notification-receivers","jar_sha256":super::JAR,
        "native_executed":false,"observations":observations}),
    )
}

/// Keep the extra workload out of the fixed fourteen-module comparison.
pub fn run(java: &Path, jar: &Path, work: &Path) -> Result<()> {
    if !java.is_absolute() || !java.is_file() || !jar.is_absolute() {
        return Err("RUNTIME");
    }
    super::sample::check_jar(jar)?;
    fs::create_dir(work).map_err(|_| "WORK_EXISTS")?;
    let work = work.canonicalize().map_err(|_| "WORK")?;
    fs::create_dir(work.join("base")).map_err(|_| "PAIR_FOLDER")?;
    for (side, path) in PATHS.iter().enumerate() {
        fs::write(work.join(path), source(side, Object)).map_err(|_| "PAIR_STAGE")?;
    }
    let uri = super::file_uri(&work)?;
    let result = protocol::run(java, jar, &work, true, move |client| probe(client, &uri))?;
    for (side, path) in PATHS.iter().enumerate() {
        if fs::read(work.join(path)).map_err(|_| "PAIR_DISK")? != source(side, Object).as_bytes() {
            return Err("PAIR_DISK_CHANGED");
        }
    }
    println!("{result}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_and_coordinates_survive_but_bindings_depend_on_the_current_receiver() {
        let mut runtime = Runtime::new(
            [42; 32],
            Limits {
                modules: 2,
                facts: 64,
            },
        );
        let mut revisions = vec![];
        let reference = positions(&source(0, Object)).unwrap();
        for (step, variants) in STEPS.iter().enumerate() {
            let bodies = [source(0, variants[0]), source(1, variants[1])];
            let rev = apply(&mut runtime, &bodies, step).unwrap();
            for side in 0..2 {
                assert_eq!(positions(&bodies[side]).unwrap(), reference);
                core(&runtime, side, variants[side], &bodies[side]).unwrap();
                for &old in &revisions {
                    assert_eq!(
                        runtime.index().candidate(old, PATHS[side], 0),
                        Err(Error::Stale)
                    );
                }
            }
            revisions.push(rev);
        }
        assert_eq!(STEPS[0], *STEPS.last().unwrap());
        // Remove the first declaration without changing the other form.
        let original = source(0, Object);
        let body = original.split_once("\n\n").unwrap().0;
        let rev = runtime
            .apply(
                runtime.index().revision(),
                [Edit {
                    path: PATHS[0],
                    content: Some((digest(body.as_bytes()), Some(body))),
                }],
                || true,
            )
            .unwrap()
            .update
            .revision;
        assert_eq!(
            runtime.index().candidate(rev, PATHS[0], 0),
            Ok(Err(Unresolved::UnknownTarget))
        );
        assert_eq!(core(&runtime, 1, Object, &source(1, Object)), Ok("local"));
    }

    #[test]
    fn neither_a_namesake_nor_a_one_way_edge_proves_navigation() {
        let (call, literal) = positions(&source(0, Object)).unwrap();
        let point = Span {
            line: 5,
            start: 10,
            end: 23,
        };
        let other = Span { line: 7, ..point };
        assert_eq!(
            directions(point, call, literal, &[point], &[call, literal]),
            Ok(true)
        );
        assert_eq!(directions(point, call, literal, &[], &[call]), Ok(false));
        for (defs, refs) in [
            (vec![other], vec![call, literal]),
            (vec![point], vec![call]),
            (vec![], vec![call, literal]),
            (vec![point], vec![literal]),
            (vec![point, point], vec![call, literal]),
            (vec![], vec![]),
        ] {
            assert!(directions(point, call, literal, &defs, &refs).is_err());
        }
    }
}
