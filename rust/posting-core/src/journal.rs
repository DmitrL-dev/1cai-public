//! One private owner on Linux. Other UIDs must use the optional local channel.
//! A complete new history is published in one rename. Receipts are replayable
//! even if the caller loses stdout after the rename.

use rentgen_posting_core::{
    application,
    history::{History, Operation, Receipt, RequestScope},
    operation, replay, MAX_OPERATION, MAX_SCENARIO,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::ffi::{CString, OsStr, OsString};
use std::fs::{self, DirBuilder, File, OpenOptions, TryLockError};
use std::io::{ErrorKind, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

mod access;
mod backup;
mod channel;
mod correction;
mod shared;
mod transfer;
mod transfer_publish;

type Result<T> = std::result::Result<T, &'static str>;
const CORRUPT: &str = "CORRUPT_HISTORY";
const STORAGE: &str = "JOURNAL_IO";
const UNSAFE: &str = "UNSAFE_JOURNAL";
const MAX_BYTES: u64 = 512 * 1024;
const WAIT: Duration = Duration::from_secs(5);

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    // The live journal has no outer schema field. A backup must have one.
    #[serde(skip_serializing_if = "Option::is_none")]
    schema: Option<String>,
    history: History,
    sha256: String,
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn encode(history: &History, schema: Option<&str>) -> Result<Vec<u8>> {
    let canonical = serde_json::to_vec(history).map_err(|_| CORRUPT)?;
    let record = Envelope {
        schema: schema.map(str::to_owned),
        history: history.clone(),
        sha256: digest(&canonical),
    };
    let mut bytes = serde_json::to_vec(&record).map_err(|_| CORRUPT)?;
    bytes.push(b'\n');
    if bytes.len() as u64 > MAX_BYTES {
        return Err(CORRUPT);
    }
    Ok(bytes)
}

fn decode(bytes: &[u8], schema: Option<&str>) -> Result<History> {
    let record: Envelope = serde_json::from_slice(bytes).map_err(|_| CORRUPT)?;
    if record.schema.as_deref() != schema || encode(&record.history, schema)? != bytes {
        return Err(CORRUPT);
    }
    Ok(record.history)
}

fn owner_only(meta: &fs::Metadata) -> bool {
    // SAFETY: geteuid takes no arguments and has no failure return.
    meta.uid() == unsafe { libc::geteuid() } && meta.mode() & 0o077 == 0
}

fn read_private(path: &Path, unsafe_file: &'static str, damaged: &'static str) -> Result<Vec<u8>> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_NOCTTY)
        .open(path)
        .map_err(|_| unsafe_file)?;
    let meta = file.metadata().map_err(|_| unsafe_file)?;
    if !meta.is_file() || !owner_only(&meta) || meta.nlink() != 1 {
        return Err(unsafe_file);
    }
    if meta.len() > MAX_BYTES {
        return Err(damaged);
    }
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| damaged)?;
    if bytes.len() as u64 != meta.len() {
        return Err(damaged);
    }
    Ok(bytes)
}

fn temporary(root: &Path, prefix: &str) -> Result<(PathBuf, File)> {
    // Ignore private staging files left by an interrupted writer.
    for suffix in 0..128 {
        let tmp = root.join(format!("{prefix}{}-{suffix}", std::process::id()));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)
        {
            Ok(file) => return Ok((tmp, file)),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(_) => return Err(STORAGE),
        }
    }
    Err(STORAGE)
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
        Self::acquire(directory(path)?)
    }

    fn acquire(dir: File) -> Result<Self> {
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
        decode(&read_private(&path, CORRUPT, CORRUPT)?, None)
    }

    fn write(&self, history: &History) -> Result<()> {
        let bytes = encode(history, None)?;
        let root = pinned(&self.dir);
        let (tmp, mut file) = temporary(&root, ".pending-")?;
        #[cfg(test)]
        tests::interrupt("created");
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(0o600))
            .and_then(|_| file.write_all(&bytes))
            .and_then(|_| file.sync_all())
            .map_err(|_| STORAGE)?;
        #[cfg(test)]
        tests::interrupt("prepared");
        if !backup::staged_file(&tmp, &file) {
            return Err(STORAGE);
        }
        fs::rename(&tmp, root.join("history.json")).map_err(|_| STORAGE)?;
        #[cfg(test)]
        tests::interrupt("renamed");
        self.durable()?;
        #[cfg(test)]
        tests::interrupt("synced");
        Ok(())
    }

    fn durable(&self) -> Result<()> {
        self.dir.sync_all().map_err(|_| "COMMIT_UNKNOWN")
    }
}

fn parent_and_name(path: &Path) -> Result<(File, &OsStr)> {
    let parent = path.parent().ok_or(UNSAFE)?;
    let parent = directory(if parent.as_os_str().is_empty() {
        Path::new(".")
    } else {
        parent
    })?;
    Ok((parent, path.file_name().ok_or(UNSAFE)?))
}

const STORAGE_FILES: &[&str] = &[
    "history.json",
    "access.json",
    "transfer.json",
    "checkpoint.json",
    "publication.json",
];

fn reserved_name(name: &OsStr) -> bool {
    name == "-" || STORAGE_FILES.iter().any(|&file| name == file)
}

fn staging_name(name: &OsStr) -> bool {
    let bytes = name.as_bytes();
    bytes.starts_with(b".expense-transfer-")
        || bytes.starts_with(b".expense-init-")
        || bytes.starts_with(b".expense-backup-")
        || bytes.starts_with(b".pending-")
}

fn reject_markers(parent: &File, names: &[&str]) -> Result<()> {
    let root = pinned(parent);
    for name in names {
        match fs::symlink_metadata(root.join(name)) {
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Ok(_) => return Err(UNSAFE),
            Err(_) => return Err(STORAGE),
        }
    }
    Ok(())
}

fn output_parent<'a>(path: &'a Path, markers: &[&str]) -> Result<(File, &'a OsStr)> {
    let (parent, name) = parent_and_name(path)?;
    // Even a bare filename may target staging storage through the working
    // directory or an ancestor alias. Inspect the open parent, never reopen it.
    let actual = fs::read_link(pinned(&parent)).map_err(|_| UNSAFE)?;
    if reserved_name(name)
        || staging_name(name)
        || !actual.is_absolute()
        || actual
            .components()
            .any(|part| staging_name(part.as_os_str()))
    {
        return Err(UNSAFE);
    }
    reject_markers(&parent, markers)?;
    Ok((parent, name))
}

fn ensure_absent(root: &Path, name: &OsStr) -> Result<()> {
    match fs::symlink_metadata(root.join(name)) {
        Ok(_) => Err("ALREADY_EXISTS"),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(_) => Err(STORAGE),
    }
}

fn publish_new(parent: &File, from: &OsStr, to: &OsStr) -> Result<()> {
    let from = CString::new(from.as_bytes()).map_err(|_| UNSAFE)?;
    let to = CString::new(to.as_bytes()).map_err(|_| UNSAFE)?;
    let fd = parent.as_raw_fd();
    // SAFETY: both names are single NUL-terminated components, the directory
    // remains open, and no pointer outlives the call. Never fall back to a
    // replacing rename if the destination appeared after the initial check.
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
    if renamed == 0 {
        Ok(())
    } else if std::io::Error::last_os_error().kind() == ErrorKind::AlreadyExists {
        Err("ALREADY_EXISTS")
    } else {
        Err(STORAGE)
    }
}

// A strict inherited umask may even remove the owner's access bits. Pin the
// newly created private directory before restoring those bits. Never chmod a
// caller-supplied name or change the process umask.
fn lock_new(path: &Path) -> Result<Locked> {
    use std::os::unix::fs::PermissionsExt;
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_PATH | libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(path)
        .map_err(|_| STORAGE)?;
    let meta = file.metadata().map_err(|_| STORAGE)?;
    if !meta.is_dir() || !owner_only(&meta) {
        return Err(UNSAFE);
    }
    let anchor = pinned(&file);
    fs::set_permissions(&anchor, fs::Permissions::from_mode(0o700)).map_err(|_| STORAGE)?;
    let dir = File::open(&anchor).map_err(|_| STORAGE)?;
    Locked::acquire(dir)
}

fn init(dir: &Path, initial: History) -> Result<()> {
    // An ordinary backup file can live in a journal, a second journal cannot.
    let markers = ["history.json", "checkpoint.json", "publication.json"];
    let (parent, name) = output_parent(dir, &markers)?;
    let (tmp, lock) = prepare_new(&parent, name, &initial)?;
    if let Err(error) = publish_new(&parent, &tmp, name) {
        // Only a newly created, unpublished copy is safe to discard.
        let path = pinned(&parent).join(&tmp);
        let meta = lock.dir.metadata().map_err(|_| STORAGE)?;
        if fs::symlink_metadata(&path).is_ok_and(|check| {
            check.is_dir() && (meta.dev(), meta.ino()) == (check.dev(), check.ino())
        }) {
            let _ = fs::remove_file(pinned(&lock.dir).join("history.json"));
            let _ = fs::remove_dir(path);
        }
        return Err(error);
    }
    #[cfg(test)]
    tests::interrupt("published");
    parent.sync_all().map_err(|_| "COMMIT_UNKNOWN")
}

// Return the lock with the prepared directory. The caller decides when to
// publish it, without allowing another writer between preparation and rename.
fn prepare_new(parent: &File, name: &OsStr, initial: &History) -> Result<(OsString, Locked)> {
    let root = pinned(parent);
    ensure_absent(&root, name)?;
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
        let lock = lock_new(&path)?;
        lock.write(initial)?;
        let target = lock.dir.metadata().map_err(|_| STORAGE)?;
        if !fs::symlink_metadata(&path).is_ok_and(|info| {
            info.is_dir() && (target.dev(), target.ino()) == (info.dev(), info.ino())
        }) {
            return Err(UNSAFE);
        }
        return Ok((tmp.into(), lock));
    }
    Err(STORAGE)
}

fn apply(dir: &Path, operation: Operation) -> Result<Receipt> {
    let lock = Locked::open(dir)?;
    apply_locked(&lock, lock.load()?, RequestScope::Owner, operation)
}

fn apply_locked(
    lock: &Locked,
    mut history: History,
    scope: RequestScope,
    operation: Operation,
) -> Result<Receipt> {
    let (receipt, appended) = history.apply_scoped(scope, operation)?;
    if appended {
        lock.write(&history)?;
    } else {
        // Also cover the case where the first writer exited just after rename.
        lock.durable()?;
    }
    Ok(receipt)
}

fn snapshot(dir: &Path) -> Result<Vec<u8>> {
    // Capture one validated generation, then release the lock before running
    // the interpreter or writing to a potentially slow stdout consumer.
    let scenario = Locked::open(dir)?.load()?.report()?.scenario;
    serde_json::to_vec(&scenario).map_err(|_| CORRUPT)
}

pub(super) fn execute(args: &[OsString]) -> Result<()> {
    match args {
        [cmd, dir, scenario, report, run, pin, through] if cmd == "transfer" => {
            let (input, plan) = super::transfer_plan(scenario, report, run)?;
            let through = super::position(through, 0, "INVALID_STEP")?;
            super::print(transfer_publish::execute(Path::new(dir), &plan, &input, pin, through)?)
        }
        [cmd, dir] if cmd == "history-users" => super::print(access::identities::inventory(Path::new(dir))?),
        [cmd, dir, input] if cmd == "bind-users" => {
            let raw = super::read(input, MAX_OPERATION, "INVALID_IDENTITIES")?;
            super::print(access::identities::bind(Path::new(dir), &raw)?)
        }
        [cmd, dir, revision, input] if cmd == "access" => {
            let raw = super::read(input, MAX_OPERATION, "INVALID_ACCESS")?;
            super::print(access::replace(Path::new(dir),revision,&raw)?)
        }
        [cmd, dir] if cmd == "permissions" => super::print(access::inspect(Path::new(dir))?),
        [cmd, dir, path, count] if cmd == "serve" => shared::serve(Path::new(dir),Path::new(path),count),
        [cmd, path, owner, input] if cmd == "call" => {
            let raw=super::read(input,MAX_OPERATION,"INVALID_REQUEST")?;
            super::print(channel::call(Path::new(path),owner,&raw)?)
        }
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
        [cmd, dir] if cmd == "attest" => {
            super::print(application::attest(&snapshot(Path::new(dir))?)?)
        }
        [cmd, dir, id, sha256, input] if cmd == "correct" => {
            let raw = super::read(input, MAX_OPERATION, "INVALID_CORRECTION")?;
            let change = rentgen_posting_core::correction::parse(&raw)?;
            super::print(correction::apply(Path::new(dir), id, sha256, &change)?)
        }
        [cmd, dir] if cmd == "report" || cmd == "export" => {
            let report = Locked::open(Path::new(dir))?.load()?.report()?;
            if cmd == "export" {
                super::print(report.scenario)
            } else {
                super::print(report)
            }
        }
        [cmd, dir, after, through] if cmd == "register" => {
            super::show_register(&snapshot(Path::new(dir))?, after, through)
        }
        [cmd, dir, input] if cmd == "query" => {
            let request = super::read(input, MAX_OPERATION, "INVALID_QUERY")?;
            let scenario = snapshot(Path::new(dir))?;
            super::print(rentgen_posting_core::query::execute(&scenario, &request)?)
        }
        [cmd, dir, step] if cmd == "print-form" => {
            super::show_form(&snapshot(Path::new(dir))?, step)
        }
        [cmd, file, pin] if cmd == "check-backup" => {
            super::print(backup::check(Path::new(file), pin)?)
        }
        [cmd, base, base_pin, current, current_pin] if cmd == "compare-backups" => {
            super::print(backup::compare::inspect(Path::new(base), base_pin, Path::new(current), current_pin)?)
        }
        [cmd, dir, base, pin, out] if cmd == "backup-delta" => {
            super::print(backup::delta::create(Path::new(dir), Path::new(base), pin, Path::new(out))?)
        }
        [cmd, dir, base, pin, delta, delta_pin] if cmd == "restore-delta" => {
            super::print(backup::delta::restore(Path::new(dir), Path::new(base), pin, Path::new(delta), delta_pin)?)
        }
        [cmd, dir, file] if cmd == "backup" => {
            super::print(backup::create(Path::new(dir), Path::new(file))?)
        }
        [cmd, dir, file, sha256] if cmd == "restore" => {
            super::print(backup::restore(Path::new(dir), Path::new(file), sha256)?)
        }
        _ => Err("USAGE: journal init DIR INPUT | apply DIR OPERATION | attest DIR | correct DIR REQUEST_ID SCENARIO_SHA256 INPUT | report DIR | export DIR | register DIR AFTER THROUGH | query DIR INPUT | transfer NEW_DIR SCENARIO REPORT RUN_ID TRUSTED_PLAN_SHA256 THROUGH | print-form DIR STEP | backup DIR FILE | check-backup FILE TRUSTED_SHA256 | restore NEW_DIR FILE TRUSTED_SHA256 | compare-backups BASE_FILE BASE_SHA256 CURRENT_FILE CURRENT_SHA256 | backup-delta DIR BASE_FILE BASE_SHA256 DELTA_FILE | restore-delta NEW_DIR BASE_FILE BASE_SHA256 DELTA_FILE DELTA_SHA256 | history-users DIR | bind-users DIR INPUT | access DIR EXPECTED_REVISION INPUT | permissions DIR | serve DIR CHANNEL CONNECTIONS | call CHANNEL OWNER_UID INPUT"),
    }
}

#[cfg(test)]
mod tests;
