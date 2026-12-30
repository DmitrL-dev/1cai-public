//! Single-owner, cooperative process profile on a local Linux filesystem.
//! A complete new history is published in one rename. Receipts are replayable
//! even if the caller loses stdout after the rename.

use rentgen_posting_core::{
    history::{History, Operation, Receipt},
    operation, replay, MAX_OPERATION, MAX_SCENARIO,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::ffi::{CString, OsString};
use std::fs::{self, DirBuilder, File, OpenOptions, TryLockError};
use std::io::{ErrorKind, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

type Result<T> = std::result::Result<T, &'static str>;
const CORRUPT: &str = "CORRUPT_HISTORY";
const STORAGE: &str = "JOURNAL_IO";
const UNSAFE: &str = "UNSAFE_JOURNAL";
const MAX_BYTES: u64 = 512 * 1024;
const WAIT: Duration = Duration::from_secs(5);

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    history: History,
    sha256: String,
}

fn encode(history: &History) -> Result<Vec<u8>> {
    let canonical = serde_json::to_vec(history).map_err(|_| CORRUPT)?;
    let record = Envelope {
        history: history.clone(),
        sha256: format!("{:x}", Sha256::digest(canonical)),
    };
    let mut bytes = serde_json::to_vec(&record).map_err(|_| CORRUPT)?;
    bytes.push(b'\n');
    if bytes.len() as u64 > MAX_BYTES {
        return Err(CORRUPT);
    }
    Ok(bytes)
}

fn owner_only(meta: &fs::Metadata) -> bool {
    // SAFETY: geteuid takes no arguments and has no failure return.
    meta.uid() == unsafe { libc::geteuid() } && meta.mode() & 0o077 == 0
}

fn directory(path: &Path) -> Result<File> {
    // Keep the final name final even when a caller supplies "name/" or
    // "name/.". Resolution above the named directory is trusted in this profile.
    let path = path.components().collect::<PathBuf>();
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(|_| UNSAFE)
}

// All subsequent names are relative to the open directory, never resolved
// again from a caller-supplied string. This profile requires Linux procfs.
fn pinned(file: &File) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()))
}

struct Locked {
    dir: File,
}

impl Locked {
    fn open(path: &Path) -> Result<Self> {
        let dir = directory(path)?;
        let start = Instant::now();
        loop {
            match dir.try_lock() {
                Ok(()) => break,
                Err(TryLockError::WouldBlock) if start.elapsed() < WAIT => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(TryLockError::WouldBlock) => return Err("JOURNAL_BUSY"),
                Err(TryLockError::Error(_)) => return Err(STORAGE),
            }
        }
        let meta = dir.metadata().map_err(|_| STORAGE)?;
        if !owner_only(&meta) || meta.nlink() == 0 {
            return Err(UNSAFE);
        }
        Ok(Self { dir })
    }

    fn load(&self) -> Result<History> {
        let path = pinned(&self.dir).join("history.json");
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_NOCTTY)
            .open(&path)
            .map_err(|_| CORRUPT)?;
        let meta = file.metadata().map_err(|_| CORRUPT)?;
        if !meta.is_file() || !owner_only(&meta) || meta.nlink() != 1 || meta.len() > MAX_BYTES {
            return Err(CORRUPT);
        }
        let mut bytes = Vec::new();
        file.take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| CORRUPT)?;
        if bytes.len() as u64 != meta.len() {
            return Err(CORRUPT);
        }
        let record: Envelope = serde_json::from_slice(&bytes).map_err(|_| CORRUPT)?;
        if encode(&record.history)? != bytes {
            return Err(CORRUPT);
        }
        Ok(record.history)
    }

    fn write(&self, history: &History) -> Result<()> {
        let bytes = encode(history)?;
        let root = pinned(&self.dir);
        let target = root.join("history.json");
        // A dead writer can leave a private, unpublished file behind. Never
        // follow, delete, promote or reuse such a file on a later operation.
        for suffix in 0..128 {
            let tmp = root.join(format!(".pending-{}-{suffix}", std::process::id()));
            let mut file = match OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&tmp)
            {
                Ok(file) => file,
                Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
                Err(_) => return Err(STORAGE),
            };
            #[cfg(test)]
            tests::interrupt("created");
            file.write_all(&bytes)
                .and_then(|_| file.sync_all())
                .map_err(|_| STORAGE)?;
            #[cfg(test)]
            tests::interrupt("prepared");
            fs::rename(&tmp, &target).map_err(|_| STORAGE)?;
            #[cfg(test)]
            tests::interrupt("renamed");
            self.durable()?;
            #[cfg(test)]
            tests::interrupt("synced");
            return Ok(());
        }
        Err(STORAGE)
    }

    fn durable(&self) -> Result<()> {
        self.dir.sync_all().map_err(|_| "COMMIT_UNKNOWN")
    }
}

fn init(dir: &Path, initial: History) -> Result<()> {
    let parent = dir.parent().ok_or(UNSAFE)?;
    let parent = directory(if parent.as_os_str().is_empty() {
        Path::new(".")
    } else {
        parent
    })?;
    let name = dir.file_name().ok_or(UNSAFE)?;
    let root = pinned(&parent);
    match fs::symlink_metadata(root.join(name)) {
        Ok(_) => return Err("ALREADY_EXISTS"),
        Err(e) if e.kind() == ErrorKind::NotFound => (),
        Err(_) => return Err(STORAGE),
    }
    let to = CString::new(name.as_bytes()).map_err(|_| UNSAFE)?;
    for suffix in 0..128 {
        let tmp = format!(".expense-init-{}-{suffix}", std::process::id());
        if name.as_bytes() == tmp.as_bytes() {
            continue;
        }
        let path = root.join(&tmp);
        match DirBuilder::new().mode(0o700).create(&path) {
            Ok(()) => (),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(_) => return Err(STORAGE),
        }
        let lock = Locked::open(&path)?;
        lock.write(&initial)?;
        let from = CString::new(tmp).map_err(|_| UNSAFE)?;
        let fd = parent.as_raw_fd();
        // SAFETY: both names are single NUL-terminated components, both fds
        // remain open, and no pointer outlives the call. Refuse to fall back
        // to a replacing rename even for an empty competing directory.
        let renamed = unsafe {
            libc::syscall(
                libc::SYS_renameat2,
                fd,
                from.as_ptr(),
                fd,
                to.as_ptr(),
                libc::RENAME_NOREPLACE,
            )
        };
        if renamed != 0 {
            let conflict = std::io::Error::last_os_error().kind() == ErrorKind::AlreadyExists;
            // Only this newly created, unpublished copy can be discarded.
            let meta = lock.dir.metadata().map_err(|_| STORAGE)?;
            if fs::symlink_metadata(&path).is_ok_and(|check| {
                check.is_dir() && (meta.dev(), meta.ino()) == (check.dev(), check.ino())
            }) {
                let _ = fs::remove_file(pinned(&lock.dir).join("history.json"));
                let _ = fs::remove_dir(path);
            }
            return Err(if conflict { "ALREADY_EXISTS" } else { STORAGE });
        }
        #[cfg(test)]
        tests::interrupt("published");
        return parent.sync_all().map_err(|_| "COMMIT_UNKNOWN");
    }
    Err(STORAGE)
}

fn apply(dir: &Path, operation: Operation) -> Result<Receipt> {
    let lock = Locked::open(dir)?;
    let mut history = lock.load()?;
    let (receipt, appended) = history.apply(operation)?;
    if appended {
        lock.write(&history)?;
    } else {
        // Also cover the case where the first writer exited just after rename.
        lock.durable()?;
    }
    Ok(receipt)
}

pub(super) fn execute(args: &[OsString]) -> Result<()> {
    match args {
        [cmd, dir, input] if cmd == "init" => {
            let report = replay(&super::read(input, MAX_SCENARIO, "INVALID_SCENARIO")?)?;
            let history = History::new(report.scenario.clone())?;
            init(Path::new(dir), history)?;
            super::print(report)
        }
        [cmd, dir, input] if cmd == "apply" => {
            // Consume and validate stdin before acquiring the directory lock.
            let op = operation(&super::read(input, MAX_OPERATION, "INVALID_OPERATION")?)?;
            let receipt = apply(Path::new(dir), op)?;
            super::print(receipt)
        }
        [cmd, dir] if cmd == "report" || cmd == "export" => {
            let report = Locked::open(Path::new(dir))?.load()?.report()?;
            if cmd == "export" {
                super::print(report.scenario)
            } else {
                super::print(report)
            }
        }
        _ => Err("USAGE: journal init DIR INPUT | apply DIR OPERATION | report DIR | export DIR"),
    }
}

#[cfg(test)]
mod tests;
