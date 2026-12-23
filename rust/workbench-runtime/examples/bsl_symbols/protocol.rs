//! A bounded stdio client for the pinned, offline BSL language server.
//! Never issue workspace writes or answer a server request with local data.
use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Read, Write},
    path::Path,
    process::{ChildStdin, ChildStdout, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
pub(super) type Result<T> = std::result::Result<T, &'static str>;
const HEADER: u64 = 2048;
const MESSAGE: usize = 8 * 1024 * 1024;
fn receive(reader: &mut impl BufRead) -> Result<Value> {
    let mut remaining = HEADER;
    let mut size = None;
    loop {
        let mut line = String::new();
        let n = reader
            .by_ref()
            .take(remaining)
            .read_line(&mut line)
            .map_err(|_| "LSP_HEADER")?;
        if n == 0 || !line.ends_with("\r\n") {
            return Err("LSP_HEADER");
        }
        remaining -= n as u64;
        if n == 2 {
            break;
        }
        let (key, value) = line.trim_end().split_once(':').ok_or("LSP_HEADER")?;
        if key.eq_ignore_ascii_case("Content-Length") {
            if size.is_some() {
                return Err("LSP_HEADER");
            }
            let len = value.trim().parse::<usize>().map_err(|_| "LSP_SIZE")?;
            if !(2..=MESSAGE).contains(&len) {
                return Err("LSP_SIZE");
            }
            size = Some(len);
        } else if !key.eq_ignore_ascii_case("Content-Type") {
            return Err("LSP_HEADER");
        }
    }
    let mut bytes = vec![0; size.ok_or("LSP_SIZE")?];
    reader.read_exact(&mut bytes).map_err(|_| "LSP_TRUNCATED")?;
    serde_json::from_slice(&bytes).map_err(|_| "LSP_JSON")
}

fn send(writer: &mut impl Write, body: &Value) -> Result<()> {
    let bytes = serde_json::to_vec(body).map_err(|_| "LSP_JSON")?;
    if bytes.len() > MESSAGE {
        return Err("LSP_SIZE");
    }
    write!(writer, "Content-Length: {}\r\n\r\n", bytes.len())
        .and_then(|_| writer.write_all(&bytes))
        .and_then(|_| writer.flush())
        .map_err(|_| "LSP_WRITE")
}
pub(super) struct Client {
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    id: u32,
}
impl Client {
    pub fn notify(&mut self, method: &str, params: Value) -> Result<()> {
        send(
            &mut self.input,
            &json!({"jsonrpc":"2.0","method":method,"params":params}),
        )
    }
    pub fn request(&mut self, method: &str, params: Value) -> Result<Value> {
        self.id += 1;
        send(
            &mut self.input,
            &json!({"jsonrpc":"2.0","id":self.id,"method":method,"params":params}),
        )?;
        for _ in 0..256 {
            let mut message = receive(&mut self.output)?;
            if message["jsonrpc"] != "2.0" {
                return Err("LSP_PROTOCOL");
            }
            if let Some(op) = message.get("method").and_then(Value::as_str) {
                if message.get("result").is_some() || message.get("error").is_some() {
                    return Err("LSP_PROTOCOL");
                }
                if let Some(id) = message.get("id") {
                    let answer = match op {
                        "window/workDoneProgress/create" => {
                            json!({"jsonrpc":"2.0","id":id,"result":null})
                        }
                        _ => {
                            json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"Unsupported request"}})
                        }
                    };
                    send(&mut self.input, &answer)?;
                }
                continue;
            }
            if message["id"] != self.id
                || message.get("error").is_some()
                || message.get("result").is_none()
            {
                return Err("LSP_REPLY");
            }
            return Ok(message["result"].take());
        }
        Err("LSP_NOTIFICATIONS")
    }
}

/// The owner retains the process handle even if reading or writing a frame stalls.
pub(super) fn run<T: Send + 'static>(
    java: &Path,
    jar: &Path,
    work: &Path,
    tier1: bool,
    action: impl FnOnce(&mut Client) -> Result<T> + Send + 'static,
) -> Result<T> {
    let mut child = Command::new(java)
        .env_clear()
        .env("HOME", work)
        .env("TMPDIR", work)
        .env("PATH", "/usr/bin:/bin")
        .env("LC_ALL", "C")
        .current_dir(work)
        .args([
            "-Xms64m",
            "-Xmx640m",
            "-XX:ActiveProcessorCount=2",
            "-Djava.awt.headless=true",
            "-Dfile.encoding=UTF-8",
            "-Duser.home=.",
            "-Djava.io.tmpdir=.",
        ])
        // Short-lived verification only. Keep the user's editor JVM untouched.
        .args(tier1.then_some("-XX:TieredStopAtLevel=1"))
        .arg("-jar")
        .arg(jar)
        .arg("lsp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "LSP_SPAWN")?;
    let (tx, rx) = mpsc::sync_channel(1);
    let mut client = Client {
        input: child.stdin.take().unwrap(),
        output: BufReader::new(child.stdout.take().unwrap()),
        id: 0,
    };
    let worker = thread::spawn(move || {
        let _ = tx.send(action(&mut client));
    });
    let answer = rx
        .recv_timeout(Duration::from_secs(150))
        .unwrap_or(Err("LSP_DEADLINE"));
    let deadline = Instant::now() + Duration::from_secs(6);
    let clean = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None) if answer.is_ok() && Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(20))
            }
            _ => {
                let _ = child.kill();
                child.wait().map_err(|_| "LSP_WAIT")?;
                break false;
            }
        }
    };
    worker.join().map_err(|_| "LSP_WORKER")?;
    let data = answer?;
    if !clean {
        return Err("LSP_EXIT");
    }
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn length_is_in_bytes_and_a_second_frame_is_preserved() {
        let mut out = Vec::new();
        let row = json!({"name":"Объект 🛠"});
        send(&mut out, &row).unwrap();
        send(&mut out, &json!({"id":1})).unwrap();
        let mut source = out.as_slice();
        assert_eq!(receive(&mut source).unwrap(), row);
        assert_eq!(receive(&mut source).unwrap(), json!({"id":1}));
        assert_eq!(receive(&mut source), Err("LSP_HEADER"));
    }
    #[test]
    fn reject_partial_duplicate_or_large_frames() {
        for message in [
            "\r\n",
            "Content-Length: 2\n\n{}",
            "Content-Length: 2\r\nContent-Length: 2\r\n\r\n{}",
            "Content-Length: 9\r\n\r\n{}",
            "Content-Length: 999999999999\r\n\r\n",
            "Content-Length: 2\r\n\r\nxx",
            &format!("Content-Length: 2{}\r\n\r\n{{}}", " ".repeat(2048)),
        ] {
            assert!(receive(&mut message.as_bytes()).is_err());
        }
    }
}
