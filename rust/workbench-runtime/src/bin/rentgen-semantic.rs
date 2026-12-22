//! Native client of the installed Core. All snapshot access goes through
//! source-list and source-read. The client never opens a project source tree.
#![forbid(unsafe_code)]
use base64::{engine::general_purpose::STANDARD, Engine};
use rentgen_workbench_runtime::{
    digest,
    semantic::{hex, Capture, Entry, Failure, Query, Request, Result},
};
use serde::Deserialize;
use std::{
    env,
    io::Read,
    path::Path,
    process::{Command, ExitCode, Stdio},
    thread,
    time::{Duration, Instant},
};

#[derive(Deserialize)]
struct Envelope<T> {
    result: T,
}
#[derive(Deserialize)]
struct Snapshot {
    project_id: String,
    snapshot_id: String,
    manifest_hash: String,
}
#[derive(Deserialize)]
struct Source {
    snapshot: Snapshot,
    layer_id: String,
    relative_path: String,
    raw_sha256: String,
}
#[derive(Deserialize)]
struct Row {
    r#ref: Source,
    size_bytes: usize,
}
#[derive(Deserialize)]
struct Page {
    entries: Vec<Row>,
    next_cursor: Option<String>,
}
#[derive(Deserialize)]
struct Bytes {
    r#ref: Source,
    raw_sha256: String,
    size_bytes: usize,
    encoding: String,
    data: String,
}
fn hash(text: &str) -> Result<[u8; 32]> {
    if text.len() != 64
        || !text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(Failure::InvalidSource);
    }
    let mut out = [0; 32];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).map_err(|_| Failure::InvalidSource)?;
    }
    Ok(out)
}

struct Core<'a> {
    python: &'a str,
    registry: &'a str,
    project: &'a str,
    snapshot: &'a str,
    deadline: Instant,
}
impl Core<'_> {
    fn call<T: serde::de::DeserializeOwned>(&self, command: &str, args: &[&str]) -> Result<T> {
        if !self.active() {
            return Err(Failure::Cancelled);
        }
        let mut child = Command::new(self.python)
            .args([
                "-I",
                "-B",
                "-X",
                "utf8",
                "-m",
                "rentgen_core",
                command,
                "--registry",
                self.registry,
                "--project",
                self.project,
                "--snapshot",
                self.snapshot,
            ])
            .args(args)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|_| Failure::Access)?;
        let stdout = child.stdout.take().ok_or(Failure::Access)?;
        const MAX: u64 = 24 * 1024 * 1024;
        let reader = thread::spawn(move || {
            let mut buf = vec![];
            stdout.take(MAX + 1).read_to_end(&mut buf).map(|_| buf)
        });
        let end = self.deadline.min(Instant::now() + Duration::from_secs(90));
        let ok = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status.success(),
                Ok(None) if Instant::now() < end => thread::sleep(Duration::from_millis(10)),
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break false;
                }
            }
        };
        let bytes = reader
            .join()
            .map_err(|_| Failure::Access)?
            .map_err(|_| Failure::Access)?;
        if !ok || bytes.len() as u64 > MAX {
            return Err(Failure::Access);
        }
        Ok(serde_json::from_slice::<Envelope<T>>(&bytes)
            .map_err(|_| Failure::Access)?
            .result)
    }
    fn entry(&self, source: Source, size: usize) -> Result<Entry> {
        let s = source.snapshot;
        if s.project_id != self.project
            || s.snapshot_id != self.snapshot
            || s.manifest_hash != self.snapshot
            || source.layer_id.contains('/')
            || source.relative_path.starts_with('/')
        {
            return Err(Failure::InvalidSource);
        }
        Ok(Entry {
            path: format!("{}/{}", source.layer_id, source.relative_path),
            sha: hash(&source.raw_sha256)?,
            size,
        })
    }
}
impl Capture for Core<'_> {
    fn active(&self) -> bool {
        Instant::now() < self.deadline
    }
    fn authorize(&mut self) -> Result<()> {
        let page: Page = self.call("source-list", &["--limit", "1"])?;
        for e in page.entries {
            self.entry(e.r#ref, e.size_bytes)?;
        }
        Ok(())
    }
    fn inventory(&mut self) -> Result<Vec<Entry>> {
        let mut result = vec![];
        let mut cursor = None::<String>;
        loop {
            let mut args = vec!["--limit", "100"];
            if let Some(c) = cursor.as_deref() {
                args.extend(["--cursor", c]);
            }
            let page: Page = self.call("source-list", &args)?;
            if page.entries.len() > 100 || (page.next_cursor.is_some() && page.entries.is_empty()) {
                return Err(Failure::InvalidSource);
            }
            for e in page.entries {
                if result.len() >= 100_000 {
                    return Err(Failure::Limit);
                }
                result.push(self.entry(e.r#ref, e.size_bytes)?);
            }
            let Some(next) = page.next_cursor else {
                return Ok(result);
            };
            if next.len() > 16384 || cursor.as_ref() == Some(&next) {
                return Err(Failure::InvalidSource);
            }
            cursor = Some(next);
        }
    }
    fn read(&mut self, e: &Entry) -> Result<Vec<u8>> {
        let (layer, path) = e.path.split_once('/').ok_or(Failure::InvalidSource)?;
        let data: Bytes = self.call(
            "source-read",
            &["--layer", layer, &format!("--path={path}"), "--base64"],
        )?;
        let actual = self.entry(data.r#ref, data.size_bytes)?;
        if data.encoding != "base64"
            || data.raw_sha256 != hex(e.sha)
            || actual.path != e.path
            || actual.sha != e.sha
            || actual.size != e.size
        {
            return Err(Failure::InvalidSource);
        }
        STANDARD
            .decode(data.data)
            .map_err(|_| Failure::InvalidSource)
    }
}

fn run(args: &[String]) -> Result<()> {
    let [python, registry, project, snapshot, cache, offset, command, extra @ ..] = args else {
        return Err(Failure::InvalidQuery);
    };
    if !Path::new(python).is_absolute() || !Path::new(registry).is_absolute() {
        return Err(Failure::InvalidQuery);
    }
    let query = match (command.as_str(), extra) {
        ("summary", []) => Query::Summary,
        ("dynamic", []) => Query::Dynamic,
        ("handlers", []) => Query::Handlers,
        ("definitions", [name]) => Query::Definitions(name),
        ("module", [path]) => Query::Module(path),
        ("references", [path, name]) => Query::References(path, name),
        _ => return Err(Failure::InvalidQuery),
    };
    let mut core = Core {
        python,
        registry,
        project,
        snapshot,
        deadline: Instant::now() + Duration::from_secs(1800),
    };
    let scope = digest(format!("semantic-v1\0{registry}\0{project}").as_bytes());
    let request = Request {
        cache: Path::new(cache),
        scope,
        snapshot: hash(snapshot)?,
        query,
        offset: offset.parse().map_err(|_| Failure::InvalidQuery)?,
    };
    let reply = request.run(&mut core)?;
    println!(
        "{}",
        serde_json::to_string(&reply).map_err(|_| Failure::Limit)?
    );
    Ok(())
}
fn main() -> ExitCode {
    match run(&env::args().skip(1).collect::<Vec<_>>()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("rentgen-semantic: {error:?}");
            ExitCode::FAILURE
        }
    }
}
