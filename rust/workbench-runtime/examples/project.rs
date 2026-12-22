//! Offline timing on an owned Designer export. Never executes the project.
use rentgen_workbench_index::{Key, Limits, Target, Unresolved};
use rentgen_workbench_runtime::{
    digest, key,
    navigation::{agrees_with_graph, line, linked},
    path_key, Edit, Runtime,
};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, env, fs, path::Path, time::Instant};
use xml::reader::{EventReader, XmlEvent};
type Files = BTreeMap<String, String>;

// Run this same harness with both engines. Skip only unbound built-ins
// reclassified as dispatchers. An actual bound call must never disappear.
fn static_evidence(rt: &Runtime, keys: &[Key]) -> (String, usize) {
    let mut hash = Sha256::new();
    let mut dispatchers = 0;
    let rev = rt.index().revision();
    for path in keys {
        let (module, bindings) = rt.index().lookup(rev, path).unwrap().unwrap();
        hash.update(format!(
            "{path:?} {:?} {:?}\n",
            module.digest, module.definitions
        ));
        assert_eq!(module.sites.len(), bindings.len());
        for (site, b) in module.sites.iter().zip(bindings) {
            if matches!(b, Err(Unresolved::UnknownTarget))
                && matches!(&site.target,Target::Direct(n) if matches!(&**n,"вычислить"|"eval"|"подключитьобработчикожидания"|"attachidlehandler"))
            {
                dispatchers += 1;
                continue;
            }
            hash.update(format!("{site:?} "));
            match b {
                Ok(s) => hash.update(format!("{:?} {:?} {}\n", s.module, s.digest, s.line)),
                Err(reason) => hash.update(format!("{reason:?}\n")),
            }
        }
    }
    (format!("{:x}", hash.finalize()), dispatchers)
}

fn read(root: &Path, dir: &Path, files: &mut Files) {
    assert!(dir.symlink_metadata().unwrap().is_dir());
    for item in fs::read_dir(dir).unwrap() {
        let file = item.unwrap();
        let kind = file.file_type().unwrap();
        let path = file.path();
        if kind.is_dir() {
            read(root, &path, files);
            continue;
        }
        assert!(kind.is_file());
        let name = path
            .strip_prefix(root)
            .unwrap()
            .to_str()
            .unwrap()
            .replace('\\', "/");
        if name.ends_with(".bsl") || name.ends_with("/Ext/Form.xml") {
            assert!(file.metadata().unwrap().len() <= 16 * 1024 * 1024);
            files.insert(name, fs::read_to_string(path).unwrap());
        }
    }
}
fn new() -> Runtime {
    Runtime::new(
        [1; 32],
        Limits {
            modules: 20000,
            facts: 3_000_000,
        },
    )
}
fn edits(files: &Files) -> impl Iterator<Item = Edit<'_>> {
    files.iter().map(|(path, text)| Edit {
        path,
        content: Some((digest(text.as_bytes()), Some(text))),
    })
}
fn event_names(xml: &str) -> Vec<String> {
    assert!(!xml.contains("<!DOCTYPE"));
    let mut events = vec![];
    let mut in_event = false;
    for event in EventReader::from_str(xml.trim_start_matches('\u{feff}')) {
        match event.unwrap() {
            XmlEvent::StartElement { name, .. } => in_event = name.local_name == "Event",
            XmlEvent::EndElement { .. } => in_event = false,
            XmlEvent::Characters(text) | XmlEvent::CData(text)
                if in_event && !text.trim().is_empty() =>
            {
                events.push(text.trim().to_string())
            }
            _ => {}
        }
    }
    events
}
// Textual evidence only. No inference about runtime handlers or preprocessing.
fn missing_evidence(text: &str, name: &str) -> &'static str {
    let name = key(name);
    let mut result = "absent";
    let ident = |c: char| c == '_' || c.is_alphanumeric();
    for row in text.trim_start_matches('\u{feff}').split(['\r', '\n']) {
        let row = key(row.trim_start());
        for (offset, _) in row.match_indices(&*name) {
            if row.starts_with("//") {
                if result == "absent" {
                    result = "only_comment_lines";
                }
            } else if row[..offset].ends_with(ident)
                || row[offset + name.len()..].starts_with(ident)
            {
                result = "inside_identifier";
            } else {
                return "other_occurrence";
            }
        }
    }
    result
}

#[test]
fn classify_missing_without_guessing_a_target() {
    assert_eq!(
        missing_evidence(" // Пример()", "пример"),
        "only_comment_lines"
    );
    assert_eq!(missing_evidence("Пример2()", "пример"), "inside_identifier");
    assert_eq!(
        missing_evidence("НеПример();\rПример();", "пример"),
        "other_occurrence"
    );
    assert_eq!(missing_evidence("Другой()", "пример"), "absent");
}

fn main() {
    let root = std::path::PathBuf::from(env::args_os().nth(1).expect("directory containing base/"));
    let mut files = Files::new();
    let start = Instant::now();
    read(&root, &root, &mut files);
    let mut forms = Vec::<(Key, Vec<String>)>::new();
    files.retain(|path, text| {
        if path.ends_with(".bsl") {
            return true;
        }
        let (layer, form) = path.split_once('/').unwrap();
        let owner = format!(
            "{}.xml",
            form.split('/').take(2).collect::<Vec<_>>().join("/")
        );
        assert!(root
            .join(layer)
            .join(&owner)
            .symlink_metadata()
            .unwrap()
            .is_file());
        let module = format!("{}/Module.bsl", form.strip_suffix(".xml").unwrap());
        assert!(linked(&owner, form, &module));
        forms.push((
            path_key(&format!("{layer}/{module}")).unwrap(),
            event_names(text),
        ));
        false
    });
    let load_ms = start.elapsed().as_secs_f64() * 1000.;
    let mut rt = new();
    let start = Instant::now();
    let first = rt
        .apply(rt.index().revision(), edits(&files), || true)
        .unwrap();
    let initial_ms = start.elapsed().as_secs_f64() * 1000.;
    let sources: BTreeMap<_, _> = files
        .iter()
        .map(|(path, text)| (path_key(path).unwrap(), text))
        .collect();
    assert_eq!(sources.len(), files.len());
    let mut names = 0;
    for (id, text) in &sources {
        let (graph, _) = rt
            .index()
            .lookup(first.update.revision, id)
            .unwrap()
            .unwrap();
        assert!(agrees_with_graph(graph, text).unwrap());
        names += graph.definitions.len();
    }
    let mut counts = [0usize; 4];
    let mut evidence = BTreeMap::new();
    for (id, events) in &forms {
        let module = rt.index().lookup(first.update.revision, id).unwrap();
        for name in events {
            counts[match module {
                None => 3,
                Some((m, _)) => match line(m, name) {
                    Ok(_) => 0,
                    Err("FORM_HANDLER_NOT_FOUND") => {
                        *evidence
                            .entry(missing_evidence(sources[id], name))
                            .or_insert(0usize) += 1;
                        1
                    }
                    Err("AMBIGUOUS_FORM_HANDLER") => 2,
                    _ => unreachable!(),
                },
            }] += 1;
        }
    }
    let keys: Vec<_> = sources.into_keys().collect();
    let (static_sha256, dispatcher_sites) = static_evidence(&rt, &keys);
    let calls: usize = keys
        .iter()
        .map(|p| {
            rt.index()
                .lookup(first.update.revision, p)
                .unwrap()
                .unwrap()
                .1
                .len()
        })
        .sum();
    // Choose the common module with the most bound incoming sites, not a leaf.
    let mut uses = BTreeMap::<Key, usize>::new();
    for p in &keys {
        let (_, bindings) = rt
            .index()
            .lookup(first.update.revision, p)
            .unwrap()
            .unwrap();
        for s in bindings.iter().flatten().filter(|s| s.module != *p) {
            *uses.entry(s.module.clone()).or_default() += 1
        }
    }
    let (id, fan_in) = uses
        .into_iter()
        .max_by_key(|(_, n)| *n)
        .expect("need cross-module calls");
    let path = files
        .keys()
        .find(|p| path_key(p).unwrap() == id)
        .unwrap()
        .clone();
    let original = files[&path].clone();
    let changed = format!(
        "// measurement\n{}",
        original.trim_start_matches('\u{feff}')
    );
    println!(
        "{}",
        json!({"modules":files.len(),"bytes":files.values().map(String::len).sum::<usize>(),"sites":calls,
       "forms":forms.len(),"resolved":counts[0],"missing":counts[1],"ambiguous":counts[2],"without_module":counts[3],
       "matched_module_names":names,"matched_modules":keys.len(),"missing_evidence":evidence,
       "static_sha256":static_sha256,"dispatcher_sites":dispatcher_sites,
       "load_xml_ms":load_ms,"initial_ms":initial_ms,"incoming_sites":fan_in,"edited_bytes":original.len()})
    );
    for i in 0..8 {
        files.insert(
            path.clone(),
            if i % 2 == 0 {
                changed.clone()
            } else {
                original.clone()
            },
        );
        let mut full = new();
        let mut elapsed = [0.; 2];
        let mut rebound = 0;
        for mode in [i % 2, 1 - i % 2] {
            let start = Instant::now();
            if mode == 0 {
                let result = full
                    .apply(full.index().revision(), edits(&files), || true)
                    .unwrap();
                assert_eq!(result.scanned, files.len());
            } else {
                let text = &files[&path];
                let change = Edit {
                    path: &path,
                    content: Some((digest(text.as_bytes()), Some(text))),
                };
                let result = rt.apply(rt.index().revision(), [change], || true).unwrap();
                assert_eq!(result.scanned, 1);
                rebound = result.update.rebound;
            }
            elapsed[mode] = start.elapsed().as_secs_f64() * 1000.;
        }
        for key in &keys {
            assert_eq!(
                full.index().lookup(full.index().revision(), key).unwrap(),
                rt.index().lookup(rt.index().revision(), key).unwrap()
            );
        }
        println!(
            "{}",
            json!({"iteration":i,"full_ms":elapsed[0],"delta_ms":elapsed[1],"scanned":1,"rebound":rebound,"equal":true})
        );
    }
}
