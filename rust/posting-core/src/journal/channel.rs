//! One EOF-delimited request per Linux stream. Only the owner can change
//! names inside the channel. The parent and the owner are trusted.
use super::{pinned, shared, Result};
use rentgen_posting_core::{MAX_OPERATION, MAX_REPORT};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::mem::size_of;
use std::net::Shutdown;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::time::{Duration, Instant};

const NAME: &str = "expense.sock";
const UNAVAILABLE: &str = "SERVICE_UNAVAILABLE";
const UNTRUSTED: &str = "UNTRUSTED_SERVICE";
const UNSAFE: &str = "UNSAFE_CHANNEL";
const UNKNOWN: &str = "COMMIT_UNKNOWN";
const SESSION: Duration = Duration::from_secs(10);
const LIFETIME: Duration = Duration::from_secs(120);
const MAX_REPLY: usize = MAX_REPORT + br#"{"ok":}"#.len();

fn public_error(code: &str) -> &'static str {
    const CODES: &[&str] = &[
        "ACCESS_DENIED",
        "INVALID_REQUEST",
        "REQUEST_CONFLICT",
        "STALE_SCENARIO",
        "WAREHOUSE_MISMATCH",
        "INSUFFICIENT_STOCK",
        "NOT_POSTED",
        "UNKNOWN_SKU",
        "STALE_REVISION",
        "HISTORY_FULL",
        "INVALID_OPERATION",
        "INVALID_QUERY",
        "INVALID_QUERY_SYNTAX",
        "INVALID_QUERY_PARAMETER",
        "INVALID_QUERY_OPERATOR",
        "UNKNOWN_QUERY_FIELD",
        "UNKNOWN_QUERY_TABLE",
        "DUPLICATE_QUERY_FIELD",
        "QUERY_TOO_LARGE",
        "INVALID_RANGE",
        "INVALID_CORRECTION",
        "INVALID_REQUEST_ID",
        "INVALID_SCENARIO_HASH",
        "JOURNAL_BUSY",
        UNKNOWN,
    ];
    CODES
        .iter()
        .copied()
        .find(|&s| s == code)
        .unwrap_or(UNAVAILABLE)
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Reply {
    Ok(Value),
    Error(String),
}

fn encode(result: Result<Value>) -> Vec<u8> {
    let reply = match result {
        Ok(value) => Reply::Ok(value),
        Err(code) => Reply::Error(public_error(code).into()),
    };
    serde_json::to_vec(&reply)
        .ok()
        .filter(|bytes| bytes.len() <= MAX_REPLY)
        .unwrap_or_else(|| br#"{"error":"COMMIT_UNKNOWN"}"#.to_vec())
}

fn number(raw: &OsStr, max: u32) -> Option<u32> {
    let text = raw.to_str()?;
    text.parse::<u32>()
        .ok()
        .filter(|n| (1..=max).contains(n) && n.to_string() == text)
}

fn valid_uid(uid: u32) -> bool {
    (1..=2_147_483_647).contains(&uid) && uid != 65_534
}

fn peer(stream: &UnixStream) -> Result<libc::ucred> {
    let mut cred = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let mut len = size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: the connected stream stays open. Both output buffers are
    // writable and len describes exactly the storage passed for SO_PEERCRED.
    let rc = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&raw mut cred).cast(),
            &mut len,
        )
    };
    if rc != 0 || len as usize != size_of::<libc::ucred>() {
        return Err(UNAVAILABLE);
    }
    Ok(cred)
}

fn channel_dir(path: &Path, owner: u32) -> Result<(File, u32)> {
    // O_PATH works for group members with search permission only. Resolve
    // each component without following symlinks, including names ending in /.
    let mut dir = None;
    for part in path.components() {
        let next = dir
            .as_ref()
            .map(pinned)
            .unwrap_or_default()
            .join(part.as_os_str());
        dir = Some(
            OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_PATH | libc::O_NOFOLLOW | libc::O_DIRECTORY)
                .open(next)
                .map_err(|_| UNSAFE)?,
        );
    }
    let dir = dir.ok_or(UNSAFE)?;
    let meta = dir.metadata().map_err(|_| UNSAFE)?;
    if !meta.is_dir() || meta.nlink() == 0 || meta.uid() != owner || meta.mode() & 0o7777 != 0o710 {
        return Err(UNSAFE);
    }
    Ok((dir, meta.gid()))
}

fn socket_node(path: &Path, owner: u32, group: u32) -> Result<File> {
    let node = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_PATH | libc::O_NOFOLLOW)
        .open(path)
        .map_err(|_| UNAVAILABLE)?;
    let meta = node.metadata().map_err(|_| UNAVAILABLE)?;
    if !meta.file_type().is_socket()
        || meta.nlink() != 1
        || meta.uid() != owner
        || meta.gid() != group
    {
        return Err(UNTRUSTED);
    }
    Ok(node)
}

fn same_socket(path: &Path, node: &File) -> bool {
    let Ok(saved) = node.metadata() else {
        return false;
    };
    fs::symlink_metadata(path).is_ok_and(|current| {
        current.file_type().is_socket()
            && (current.dev(), current.ino()) == (saved.dev(), saved.ino())
    })
}

struct Binding {
    dir: File,
    node: File,
}

impl Drop for Binding {
    fn drop(&mut self) {
        // Keep both inodes pinned through the check. A stale socket from a
        // previous process is never adopted, displaced or cleaned up here.
        let path = pinned(&self.dir).join(NAME);
        if same_socket(&path, &self.node) {
            let _ = fs::remove_file(path);
        }
    }
}

// Use nonblocking sockets from creation. A blocking connect could otherwise
// hang on a full local listen queue before any stream timeout was installed.
fn socket(path: &Path, bind: bool) -> Result<OwnedFd> {
    let mut addr = libc::sockaddr_un {
        sun_family: libc::AF_UNIX as _,
        sun_path: [0; 108],
    };
    let bytes = path.as_os_str().as_bytes();
    if bytes.len() >= addr.sun_path.len() || bytes.contains(&0) {
        return Err(UNSAFE);
    }
    for (dst, &byte) in addr.sun_path.iter_mut().zip(bytes) {
        *dst = byte as _;
    }
    let flags = libc::SOCK_STREAM | libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC;
    // SAFETY: socket takes only integers and returns a fresh descriptor on success.
    let fd = unsafe { libc::socket(libc::AF_UNIX, flags, 0) };
    if fd < 0 {
        return Err(UNAVAILABLE);
    }
    // SAFETY: exactly one owner for the new descriptor, including error paths.
    let socket = unsafe { OwnedFd::from_raw_fd(fd) };
    let len = size_of::<libc::sockaddr_un>() as libc::socklen_t;
    // SAFETY: the descriptor is live. The initialized address contains a
    // NUL-terminated pathname and is borrowed only for this syscall.
    let rc = unsafe {
        if bind {
            // Linux derives the new pathname's permissions from the socket
            // inode and the process umask. Never change the process-wide mask.
            if libc::fchmod(fd, 0o660) != 0 {
                return Err(UNAVAILABLE);
            }
            libc::bind(fd, (&raw const addr).cast(), len)
        } else {
            libc::connect(fd, (&raw const addr).cast(), len)
        }
    };
    if rc == 0 {
        Ok(socket)
    } else if bind && io::Error::last_os_error().kind() == ErrorKind::AddrInUse {
        Err("ALREADY_EXISTS")
    } else {
        Err(UNAVAILABLE)
    }
}

fn listen(path: &Path) -> Result<(UnixListener, Binding)> {
    // SAFETY: geteuid and getegid take no arguments and cannot fail.
    let (uid, gid) = unsafe { (libc::geteuid(), libc::getegid()) };
    if !valid_uid(uid) {
        return Err(UNSAFE);
    }
    let (dir, group) = channel_dir(path, uid)?;
    if group != gid {
        return Err(UNSAFE);
    }
    let path = pinned(&dir).join(NAME);
    let fd = socket(&path, true)?;
    let node = socket_node(&path, uid, gid).map_err(|_| UNSAFE)?;
    let binding = Binding { dir, node };
    // A restrictive umask may have removed group access. Adjust only the
    // inode we pinned after bind, before admitting any connections.
    fs::set_permissions(pinned(&binding.node), fs::Permissions::from_mode(0o660))
        .map_err(|_| UNSAFE)?;
    if !same_socket(&path, &binding.node)
        || binding.node.metadata().map_err(|_| UNSAFE)?.mode() & 0o7777 != 0o660
    {
        return Err(UNSAFE);
    }
    // SAFETY: fd is the bound AF_UNIX stream socket and remains open.
    if unsafe { libc::listen(fd.as_raw_fd(), 128) } != 0 {
        return Err(UNAVAILABLE);
    }
    Ok((UnixListener::from(fd), binding))
}

fn timed<T>(
    fd: RawFd,
    events: i16,
    until: Instant,
    mut op: impl FnMut() -> io::Result<T>,
) -> Result<T> {
    let mut pollfd = libc::pollfd {
        fd,
        events,
        revents: 0,
    };
    while Instant::now() < until {
        match op() {
            Ok(value) => return Ok(value),
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) if e.kind() == ErrorKind::WouldBlock => (),
            Err(_) => return Err(UNAVAILABLE),
        }
        // A slow sender cannot reset the deadline by dribbling bytes.
        let remaining = until.saturating_duration_since(Instant::now());
        let ms = remaining.as_millis() as i32 + 1;
        // SAFETY: exactly one pollfd, valid for this call, bounded by LIFETIME.
        if unsafe { libc::poll(&mut pollfd, 1, ms) } < 0
            && io::Error::last_os_error().kind() != ErrorKind::Interrupted
        {
            return Err(UNAVAILABLE);
        }
    }
    Err(UNAVAILABLE)
}

fn receive(mut stream: &UnixStream, max: usize, until: Instant) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut buf = [0; 4096];
    loop {
        let size = buf.len().min(max + 1 - bytes.len());
        let n = timed(stream.as_raw_fd(), libc::POLLIN, until, || {
            stream.read(&mut buf[..size])
        })?;
        if n == 0 {
            return Ok(bytes);
        }
        if bytes.len() + n > max {
            return Err("INVALID_REQUEST");
        }
        bytes.extend_from_slice(&buf[..n]);
    }
}

fn send(mut stream: &UnixStream, mut bytes: &[u8], until: Instant) -> Result<()> {
    while !bytes.is_empty() {
        let n = timed(stream.as_raw_fd(), libc::POLLOUT, until, || {
            stream.write(bytes)
        })?;
        if n == 0 {
            return Err(UNAVAILABLE);
        }
        bytes = &bytes[n..];
    }
    Ok(())
}

pub(super) fn serve(dir: &Path, channel: &Path, limit: &OsStr) -> Result<()> {
    let count = number(limit, 128).ok_or("INVALID_LIMIT")?;
    let (listener, _binding) = listen(channel)?;
    let end = Instant::now() + LIFETIME;
    {
        let mut stdout = io::stdout().lock();
        stdout
            .write_all(b"READY\n")
            .and_then(|_| stdout.flush())
            .map_err(|_| UNAVAILABLE)?;
    }
    for _ in 0..count {
        let (stream, _) = timed(listener.as_raw_fd(), libc::POLLIN, end, || {
            match listener.accept() {
                Err(e)
                    if matches!(
                        e.kind(),
                        ErrorKind::ConnectionAborted | ErrorKind::ConnectionReset
                    ) =>
                {
                    Err(ErrorKind::Interrupted.into())
                }
                other => other,
            }
        })?;
        let until = end.min(Instant::now() + SESSION);
        if stream.set_nonblocking(true).is_err() {
            continue;
        }
        let result = peer(&stream).and_then(|cred| {
            // Reserve the journal's lock budget. An idle peer cannot occupy
            // the entire client timeout of the next connection in the queue.
            let cutoff = until.checked_sub(super::WAIT).ok_or(UNAVAILABLE)?;
            let input = receive(&stream, MAX_OPERATION, cutoff)?;
            shared::handle(dir, cred.uid, &input)
        });
        // A failed reply consumes this connection. Never replay the operation.
        let _ = send(&stream, &encode(result), until);
    }
    Ok(())
}

fn exchange(stream: &UnixStream, owner: u32, group: u32, input: &[u8]) -> Result<Value> {
    let until = Instant::now() + SESSION;
    let cred = peer(stream).map_err(|_| UNTRUSTED)?;
    if cred.uid != owner || cred.gid != group {
        return Err(UNTRUSTED);
    }
    send(stream, input, until).map_err(|_| UNKNOWN)?;
    stream.shutdown(Shutdown::Write).map_err(|_| UNKNOWN)?;
    let bytes = receive(stream, MAX_REPLY, until).map_err(|_| UNKNOWN)?;
    match serde_json::from_slice(&bytes).map_err(|_| UNKNOWN)? {
        Reply::Ok(value) => Ok(value),
        Reply::Error(code) => Err(public_error(&code)),
    }
}

pub(super) fn call(channel: &Path, owner: &OsStr, input: &[u8]) -> Result<Value> {
    let owner = number(owner, u32::MAX)
        .filter(|&uid| valid_uid(uid))
        .ok_or(UNTRUSTED)?;
    if input.len() > MAX_OPERATION {
        return Err("INVALID_REQUEST");
    }
    let (dir, group) = channel_dir(channel, owner).map_err(|_| UNTRUSTED)?;
    let path = pinned(&dir).join(NAME);
    let node = socket_node(&path, owner, group)?;
    if node.metadata().map_err(|_| UNTRUSTED)?.mode() & 0o7777 != 0o660 {
        return Err(UNTRUSTED);
    }
    let stream = UnixStream::from(socket(&path, false)?);
    if !same_socket(&path, &node) {
        return Err(UNTRUSTED);
    }
    exchange(&stream, owner, group, input)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::journal::tests::Case;
    use std::os::unix::fs::{symlink, DirBuilderExt};

    fn pair() -> (UnixStream, UnixStream) {
        let (a, b) = UnixStream::pair().unwrap();
        a.set_nonblocking(true).unwrap();
        b.set_nonblocking(true).unwrap();
        (a, b)
    }

    #[test]
    fn only_canonical_counts_and_nonprivileged_owners() {
        for raw in ["", "0", "01", "+1", "-1", "1 ", "129", "4294967296"] {
            assert_eq!(number(OsStr::new(raw), 128), None, "{raw}");
        }
        assert_eq!(number(OsStr::new("1"), 128), Some(1));
        assert_eq!(number(OsStr::new("128"), 128), Some(128));
        for uid in [0, 65_534, 2_147_483_648, u32::MAX] {
            assert!(!valid_uid(uid));
        }
        assert!(valid_uid(1) && valid_uid(2_147_483_647));
    }

    #[test]
    fn verify_kernel_identity_before_sending_any_bytes() {
        let (client, mut other) = pair();
        let cred = peer(&client).unwrap();
        // SAFETY: these accessors take no arguments and cannot fail.
        assert_eq!((cred.uid, cred.gid), unsafe {
            (libc::geteuid(), libc::getegid())
        });
        assert_eq!(
            exchange(&client, cred.uid ^ 1, cred.gid, b"secret"),
            Err(UNTRUSTED)
        );
        assert_eq!(
            exchange(&client, cred.uid, cred.gid ^ 1, b"secret"),
            Err(UNTRUSTED)
        );
        assert_eq!(
            other.read(&mut [0]).unwrap_err().kind(),
            ErrorKind::WouldBlock
        );
    }

    #[test]
    fn require_eof_even_at_the_exact_limit() {
        for n in [MAX_OPERATION, MAX_OPERATION + 1] {
            let (client, other) = pair();
            let until = Instant::now() + SESSION;
            let input = vec![b'x'; n];
            send(&client, &input, until).unwrap();
            client.shutdown(Shutdown::Write).unwrap();
            let received = receive(&other, MAX_OPERATION, until);
            if n == MAX_OPERATION {
                assert_eq!(received, Ok(input));
            } else {
                assert_eq!(received, Err("INVALID_REQUEST"));
            }
        }
        let (client, other) = pair();
        send(&client, b"{}", Instant::now() + SESSION).unwrap();
        let expires = Instant::now() + Duration::from_millis(10);
        assert_eq!(receive(&other, MAX_OPERATION, expires), Err(UNAVAILABLE));
    }

    #[test]
    fn bounded_replies_hide_storage_errors_and_never_retry() {
        let value = serde_json::json!({"position":7});
        assert_eq!(encode(Ok(value.clone())), br#"{"ok":{"position":7}}"#);
        assert_eq!(
            encode(Err("CORRUPT_HISTORY")),
            br#"{"error":"SERVICE_UNAVAILABLE"}"#
        );
        assert_eq!(
            encode(Err("STALE_SCENARIO")),
            br#"{"error":"STALE_SCENARIO"}"#
        );
        for private in [
            "REGISTER_MISMATCH",
            "OUTPUT_TOO_LARGE",
            "INVALID_QUERY: secret",
        ] {
            assert_eq!(encode(Err(private)), br#"{"error":"SERVICE_UNAVAILABLE"}"#);
        }
        let over = Value::String("x".repeat(MAX_REPORT));
        assert_eq!(encode(Ok(over)), br#"{"error":"COMMIT_UNKNOWN"}"#);
        for (reply, expected) in [
            (encode(Ok(value.clone())), Ok(value)),
            (encode(Err("ACCESS_DENIED")), Err("ACCESS_DENIED")),
            (
                encode(Err("INVALID_QUERY_SYNTAX")),
                Err("INVALID_QUERY_SYNTAX"),
            ),
            (Vec::new(), Err(UNKNOWN)),
            (br#"{"ok":0}{"ok":1}"#.to_vec(), Err(UNKNOWN)),
            (
                br#"{"ok":0,"error":"INVALID_REQUEST"}"#.to_vec(),
                Err(UNKNOWN),
            ),
        ] {
            let (client, other) = pair();
            let cred = peer(&client).unwrap();
            let until = Instant::now() + SESSION;
            send(&other, &reply, until).unwrap();
            other.shutdown(Shutdown::Write).unwrap();
            assert_eq!(exchange(&client, cred.uid, cred.gid, b"{}"), expected);
            assert_eq!(receive(&other, MAX_OPERATION, until).unwrap(), b"{}");
        }
    }

    #[test]
    fn filesystem_socket_uses_pinned_directories_and_preserves_replacements() {
        // SAFETY: geteuid takes no arguments and cannot fail.
        let uid = unsafe { libc::geteuid() };
        if !valid_uid(uid) {
            return;
        }
        let case = Case::create();
        let path = case
            .store()
            .canonicalize()
            .unwrap()
            .with_file_name("channel");
        fs::DirBuilder::new().mode(0o700).create(&path).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        assert!(matches!(listen(&path), Err(UNSAFE)));
        fs::set_permissions(&path, fs::Permissions::from_mode(0o710)).unwrap();
        let name = path.join(NAME);
        symlink(".", &name).unwrap();
        assert!(matches!(listen(&name.join(".")), Err(UNSAFE)));
        assert!(matches!(listen(&path), Err("ALREADY_EXISTS")));
        assert!(name.is_symlink());
        fs::remove_file(&name).unwrap();
        let first = listen(&path).unwrap();
        assert_eq!(fs::symlink_metadata(&name).unwrap().mode() & 0o7777, 0o660);
        let wrong = OsStr::new(if uid == 1 { "2" } else { "1" });
        assert_eq!(call(&path, wrong, b"secret"), Err(UNTRUSTED));
        assert_eq!(first.0.accept().unwrap_err().kind(), ErrorKind::WouldBlock);
        {
            // The client and listener can have different /proc/self/fd names
            // for the same directory. The filesystem socket must still match.
            let (dir, gid) = channel_dir(&path, uid).unwrap();
            let alias = pinned(&dir).join(NAME);
            assert_ne!(alias, pinned(&first.1.dir).join(NAME));
            let client = UnixStream::from(socket(&alias, false).unwrap());
            let (server, _) = first.0.accept().unwrap();
            for stream in [&client, &server] {
                let cred = peer(stream).unwrap();
                assert_eq!((cred.uid, cred.gid), (uid, gid));
            }
        }
        assert!(matches!(listen(&path), Err("ALREADY_EXISTS")));
        fs::remove_file(&name).unwrap();
        let replacement = listen(&path).unwrap();
        drop(first);
        assert!(same_socket(&name, &replacement.1.node));
        drop(replacement);
        assert!(!name.try_exists().unwrap());
        fs::remove_dir(&path).unwrap();
    }
}
