//! GitHub Actions only. Input mounts are fixed and read-only, with no network.
#![forbid(unsafe_code)]

#[cfg(not(target_os = "linux"))]
fn main() {
    panic!("the owned fixture probe requires a Linux container");
}

#[cfg(target_os = "linux")]
fn main() {
    linux::run()
}

#[cfg(target_os = "linux")]
mod linux {
    use nix::sys::resource::{getrusage, UsageWho};
    use rentgen_platform_research::{
        bind_archive_selection,
        diff::{compare, View, MAX_REPLY, PROFILE},
        resolve, select, Error, Selected, MAX_BYTES,
    };
    use serde_json::{json, Value};
    use std::fs;
    use std::io::Read;
    use std::process::{Command, Stdio};
    use std::time::Instant;

    const XML: &str = include_str!("../fixtures/MANIFEST.XML");
    const BUNDLE: &[u8] = include_bytes!("../fixtures/bundle.xml");
    const ORACLE: &str = include_str!("../fixtures/expected.json");
    const BSL: &str = include_str!("../fixtures/ambiguous.bsl");
    const OLD: &str = "/case/old/delivery.so";
    const NEW: &str = "/case/new/delivery.so";
    const ENGINE: &str = "/engine/zword";

    fn image(path: &str, archived: bool) -> Selected {
        let mut bytes = Vec::new();
        fs::File::open(path)
            .unwrap()
            .take(MAX_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .unwrap();
        let pinned = fs::read_to_string(format!("{path}.sha256")).unwrap();
        if archived {
            let mut claim = Vec::new();
            fs::File::open(format!("{path}.selected"))
                .unwrap()
                .take(513)
                .read_to_end(&mut claim)
                .unwrap();
            return bind_archive_selection(XML.as_bytes(), &bytes, pinned.trim(), &claim).unwrap();
        }
        let manifest_pin = fs::read_to_string("/case/bundle.sha256").unwrap();
        let target = resolve(BUNDLE, manifest_pin.trim()).unwrap();
        assert_eq!(target.file(), "delivery.so");
        target.verify(&bytes, pinned.trim()).unwrap()
    }

    fn probe(
        old: &Selected,
        new: &Selected,
        path: &str,
        view: View,
        archived: bool,
    ) -> Result<Vec<u8>, Error> {
        let mut child = Command::new(ENGINE)
            .env_clear()
            .env("HOME", "/tmp")
            .env("RAYON_NUM_THREADS", "2")
            .args([
                "diff",
                OLD,
                path,
                "--view",
                view.argument(),
                "--name-contains",
                "rentgen_delivery_",
                "--limit",
                "2",
                "--max-input-bytes",
                "1048576",
                "--budget-ms",
                "10000",
                "--store",
                "/tmp/store",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut data = Vec::new();
        let read = child
            .stdout
            .take()
            .unwrap()
            .take(MAX_REPLY as u64 + 1)
            .read_to_end(&mut data);
        if read.is_err() || data.len() > MAX_REPLY {
            let _ = child.kill();
        }
        let status = child.wait().unwrap();
        if data.len() > MAX_REPLY {
            return Err(Error::Limit);
        }
        if read.is_err() || !status.success() {
            return Err(Error::Page);
        }
        assert_eq!(old, &image(OLD, archived));
        assert_eq!(new, &image(path, archived));
        Ok(data)
    }

    pub fn run() {
        let mode = std::env::args().nth(1).unwrap();
        assert!(matches!(
            mode.as_str(),
            "bare" | "idle" | "diff" | "same" | "rejected" | "archive" | "observe"
        ));
        assert_eq!(fs::exists(ENGINE).unwrap(), mode != "bare");
        let expected: Value = serde_json::from_str(ORACLE).unwrap();
        assert_eq!(expected["schema"], 1);
        assert_eq!(expected["before"], "old/delivery.so");
        assert_eq!(expected["after"], "new/delivery.so");
        let bsl = &expected["bsl"];
        assert!(bsl["confirmed"].is_null());
        assert_eq!(bsl["candidates"].as_array().unwrap().len(), 2);
        for name in bsl["candidates"].as_array().unwrap() {
            assert!(BSL.contains(name.as_str().unwrap()));
        }
        assert!(BSL
            .lines()
            .nth(bsl["line"].as_u64().unwrap() as usize - 1)
            .unwrap()
            .contains(bsl["method"].as_str().unwrap()));
        let started = Instant::now();
        let archived = matches!(mode.as_str(), "archive" | "observe");
        let mut raw = Vec::new();
        let old = image(OLD, archived);
        let new = image(NEW, archived);
        assert_ne!(old.sha256, new.sha256);
        let pages = match mode.as_str() {
            "diff" | "archive" | "observe" => {
                let [changed, identical] = compare(PROFILE, &old, &new, |view| {
                    let reply = probe(&old, &new, NEW, view, archived)?;
                    if mode == "observe" {
                        raw.push(String::from_utf8(reply.clone()).map_err(|_| Error::Schema)?);
                    }
                    Ok(reply)
                })
                .unwrap();
                assert_eq!(json!(changed.inferred), expected["changed"]);
                assert_eq!(json!(identical.inferred), expected["identical"]);
                vec![changed, identical]
            }
            "same" => {
                let [control, equal] = compare(PROFILE, &old, &old, |view| {
                    probe(&old, &old, OLD, view, archived)
                })
                .unwrap();
                assert_eq!(json!(control.inferred), expected["same_file_changed"]);
                assert_eq!(
                    equal.inferred,
                    ["rentgen_delivery_days", "rentgen_delivery_fee"]
                );
                vec![control, equal]
            }
            "rejected" => {
                let raw = fs::read(OLD).unwrap();
                let target = resolve(BUNDLE, &old.manifest_sha256).unwrap();
                assert_eq!(target.verify(&raw, &new.sha256), Err(Error::Digest));
                assert_eq!(
                    resolve(XML.as_bytes(), &old.manifest_sha256),
                    Err(Error::Digest)
                );
                let bad = XML.replace("x86_64", "i386");
                assert_eq!(
                    select(bad.as_bytes(), &raw, &old.sha256),
                    Err(Error::Target)
                );
                assert_eq!(
                    select(XML.as_bytes(), &raw, &new.sha256),
                    Err(Error::Digest)
                );
                vec![]
            }
            _ => vec![],
        };
        let elapsed = started.elapsed().as_nanos() as u64;
        let rss = |who| getrusage(who).unwrap().max_rss() * 1024;
        let host = rss(UsageWho::RUSAGE_SELF);
        let children = rss(UsageWho::RUSAGE_CHILDREN);
        assert_eq!(pages.is_empty(), children == 0);
        assert_eq!(pages.is_empty(), !fs::exists("/tmp/store").unwrap());
        assert!(host > 0 && elapsed > 0);
        if mode == "observe" {
            // Separate private pipe for the hosted readback. The measured
            // public rows never carry engine text or store locations.
            assert_eq!(raw.len(), 2);
            println!(
                "{}",
                json!({"mode":mode,"profile":PROFILE,"observations":raw})
            );
            return;
        }
        println!(
            "{}",
            json!({
                "mode":mode, "old":old, "new":new, "pages":pages,
                "elapsed_ns":elapsed, "probe_rss_bytes":host, "child_peak_rss_bytes":children,
                "profile":PROFILE, "schema":1
            })
        );
    }
}
