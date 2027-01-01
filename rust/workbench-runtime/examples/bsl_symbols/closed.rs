//! Discard changes on one side without touching the other editor. The
//! document version starts over at 1 on reopen, and 0 means closed here.
use super::{bodies, observe, runtime, Client, Layout, Result, FILES};
use rentgen_workbench_index::{Error, Unresolved};
use rentgen_workbench_runtime::{
    buffers::{Buffer, Buffers},
    digest, path_key,
    semantic::hex,
    Edit,
};
use serde_json::{json, Value};
use std::{fs, path::Path};

const EVENTS: [(&str, [u32; 2]); 12] = [
    ("open", [1, 1]),
    ("move_provider", [1, 2]),
    ("move_caller", [2, 2]),
    ("close_provider", [2, 0]),
    ("open_private", [2, 1]),
    ("close_provider", [2, 0]),
    ("open_provider", [2, 1]),
    ("close_caller", [0, 1]),
    ("open_moved", [1, 1]),
    ("change_receiver", [2, 1]),
    ("close_caller", [0, 1]),
    ("open_caller", [1, 1]),
];

// In a separate server process replay the same twelve edits. After each
// discard query the still open peer again with no intervening notification,
// then reopen the saved bytes and close them without editing either side.
fn schedule(reopen: bool) -> Vec<(usize, &'static str, [u32; 2])> {
    let mut actions = Vec::new();
    for (step, (event, versions)) in EVENTS.into_iter().enumerate() {
        actions.push((step, event, versions));
        if reopen && versions.contains(&0) {
            actions.push((step, "repeat_peer", versions));
            actions.push((step, "reopen_saved", versions.map(|v| v.max(1))));
            actions.push((step, "close_saved", versions));
        }
    }
    actions
}

fn scene(step: usize, versions: [u32; 2]) -> ([String; 2], Layout) {
    let mut texts = bodies(0);
    let shifted = matches!(step, 2..=6 | 8 | 9);
    if step == 9 {
        texts[0] = bodies(5)[0].clone();
    }
    if shifted {
        texts[0].insert(0, '\n');
    }
    if step == 4 {
        texts[1] = bodies(2)[1].clone();
    }
    if matches!(step, 1 | 2) {
        texts[1] = bodies(1)[1].clone();
    }
    let layout = Layout {
        opened: versions.map(|v| v != 0),
        caller_offset: u32::from(shifted),
        declaration: if matches!(step, 1 | 2 | 4) { 3 } else { 1 },
        renamed: false,
    };
    (texts, layout)
}

fn binding(
    state: &Buffers,
    texts: &[String; 2],
    layout: &Layout,
    step: usize,
) -> Result<&'static str> {
    let [caller, callee] = FILES.map(|p| path_key(p).expect("fixed path"));
    let index = state.index();
    let current = index.revision();
    let (module, targets) = index
        .lookup(current, &caller)
        .map_err(|_| "CLOSE_LOOKUP")?
        .ok_or("CLOSE_CALLER")?;
    let (provider, _) = index
        .lookup(current, &callee)
        .map_err(|_| "CLOSE_LOOKUP")?
        .ok_or("CLOSE_PROVIDER")?;
    let ([a, b], [Ok(local), remote]) = (module.sites.as_slice(), targets) else {
        return Err("CLOSE_SITES");
    };
    let shift = layout.caller_offset;
    if module.digest != digest(texts[0].as_bytes())
        || provider.digest != digest(texts[1].as_bytes())
        || (a.line, a.column, b.line, b.column) != (2 + shift, 5, 3 + shift, 5)
        || local.module != caller
        || local.line != 6 + shift
        || local.digest != module.digest
    {
        return Err("CLOSE_LOCAL");
    }
    match (step, remote) {
        (4, Err(Unresolved::NotExported)) => Ok("not_exported"),
        (9, Err(Unresolved::UnknownReceiver)) => Ok("unknown_receiver"),
        (_, Ok(to))
            if !matches!(step, 4 | 9)
                && to.module == callee
                && to.digest == provider.digest
                && to.line == layout.declaration =>
        {
            Ok("other_module")
        }
        _ => Err("CLOSE_BINDING"),
    }
}

pub(super) fn probe(client: &mut Client, root: &str, work: &Path, reopen: bool) -> Result<Value> {
    super::super::initialize(client, root)?;
    let uris = FILES.map(|path| format!("{root}/{path}"));
    let saved = bodies(0);
    let mut base = runtime();
    let initial = FILES.iter().zip(&saved).map(|(&path, text)| Edit {
        path,
        content: Some((digest(text.as_bytes()), Some(text.as_str()))),
    });
    base.apply(base.index().revision(), initial, || true)
        .map_err(|_| "CLOSE_INITIAL")?;
    let mut state = Buffers::new(base);
    let mut handles: [Option<Buffer>; 2] = [None, None];
    let mut versions = [0u32; 2];
    let mut last = saved;
    let mut observations = Vec::new();
    for (step, event, next) in schedule(reopen) {
        let (texts, layout) = scene(step, next);
        let mut scanned = 0;
        for side in 0..2 {
            let old = versions[side];
            let version = next[side];
            let text = texts[side].as_str();
            if old == version {
                if last[side] != text {
                    return Err("CLOSE_UNTOUCHED");
                }
                continue;
            }
            let uri = &uris[side];
            let before = state.index().revision();
            let content = (digest(text.as_bytes()), text);
            let batch = if version == 0 {
                client.notify("textDocument/didClose", json!({"textDocument":{"uri":uri}}))?;
                let buffer = handles[side].take().ok_or("CLOSE_NO_HANDLE")?;
                let disk = fs::read_to_string(work.join(FILES[side])).map_err(|_| "CLOSE_DISK")?;
                if disk != text {
                    return Err("CLOSE_CHANGED");
                }
                state
                    .close(before, &buffer, &disk, || true)
                    .map_err(|_| "CLOSE_RESTORE")?
            } else {
                let (buffer, batch) = if old == 0 {
                    if event == "reopen_saved"
                        && fs::read_to_string(work.join(FILES[side])).map_err(|_| "REOPEN_DISK")?
                            != text
                    {
                        return Err("REOPEN_CHANGED");
                    }
                    client.notify("textDocument/didOpen",json!({"textDocument":{"uri":uri,"languageId":"bsl","version":version,"text":text}}))?;
                    state
                        .open(before, FILES[side], version, content, || true)
                        .map_err(|_| "CLOSE_OPEN")?
                } else {
                    client.notify("textDocument/didChange",json!({"textDocument":{"uri":uri,"version":version},"contentChanges":[{"text":text}]}))?;
                    let buffer = handles[side].as_ref().ok_or("CLOSE_NO_HANDLE")?;
                    state
                        .change(before, buffer, version, content, || true)
                        .map_err(|_| "CLOSE_CHANGE")?
                };
                handles[side] = Some(buffer);
                batch
            };
            if batch.scanned != usize::from(last[side] != text)
                || !matches!(
                    state
                        .index()
                        .lookup(before, &path_key(FILES[side]).unwrap()),
                    Err(Error::Stale)
                )
            {
                return Err("CLOSE_REVISION");
            }
            scanned += batch.scanned;
        }
        let core = binding(&state, &texts, &layout, step)?;
        let lsp = observe(client, &uris, &texts, layout)
            .inspect_err(|_| eprintln!("Close step {step}"))?;
        observations.push(json!({"change":event,"versions":next,"generation":state.index().revision().generation,
            "sha256":texts.each_ref().map(|s|hex(digest(s.as_bytes()))),"scanned":scanned,"core":core,"lsp":lsp}));
        last = texts;
        versions = next;
    }
    for uri in uris {
        client.notify("textDocument/didClose", json!({"textDocument":{"uri":uri}}))?;
    }
    client.request("shutdown", Value::Null)?;
    client.notify("exit", Value::Null)?;
    let scope = if reopen {
        "bsl-common-module-reopen"
    } else {
        "bsl-common-module-close"
    };
    Ok(
        json!({"schema":1,"scope":scope,"jar_sha256":super::super::JAR,
              "native_executed":false,"observations":observations}),
    )
}

#[test]
fn reopening_brackets_an_unchanged_peer_and_never_resumes_a_dirty_version() {
    let control = schedule(false);
    let experiment = schedule(true);
    assert_eq!(control.len(), 12);
    assert_eq!(experiment.len(), 24);
    let mut visits = experiment.into_iter();
    for (step, event, versions) in control {
        assert_eq!(visits.next(), Some((step, event, versions)));
        if !matches!(step, 3 | 5 | 7 | 10) {
            continue;
        }
        let saved = bodies(0);
        let (text, layout) = scene(step, versions);
        let side = if step < 7 { 1 } else { 0 };
        assert!(!layout.opened[side] && layout.opened[1 - side]);
        assert_eq!(text[side], saved[side]);
        let mut fresh = versions;
        fresh[side] = 1;
        assert_eq!(visits.next(), Some((step, "repeat_peer", versions)));
        assert_eq!(visits.next(), Some((step, "reopen_saved", fresh)));
        assert_eq!(visits.next(), Some((step, "close_saved", versions)));
    }
    assert!(visits.next().is_none());
}
