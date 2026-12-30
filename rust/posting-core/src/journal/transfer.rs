//! A checkpoint is never a live journal. Hold its directory lock from
//! validation of the previous prefix through publication by the caller.
use super::*;
use rentgen_posting_core::transfer::Plan;
use std::os::unix::fs::PermissionsExt;
use std::sync::OnceLock;

const SCHEMA: &str = "rentgen.expense.checkpoint/1";
const CHECKPOINT: &str = "checkpoint.json";
const PUBLICATION: &str = "publication.json";
const PUBLICATION_SCHEMA: &str = "rentgen.expense.publication/1";
const PREFIX: &str = ".expense-transfer-";
const PENDING: &str = ".pending-transfer-";
const CONFLICT: &str = "TRANSFER_CONFLICT";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record<H> {
    schema: String,
    parent_sha256: String,
    destination_sha256: String,
    plan_sha256: String,
    through: usize,
    history: H,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Publication {
    schema: String,
    plan_sha256: String,
    checkpoint_sha256: String,
    temporary_name: String,
    marker_sha256: String,
}

pub(super) struct Stage {
    pub(super) history: History,
    pub(super) resumed_from: usize,
    parent: File,
    name: OsString,
    lock: Locked,
    checkpoint: File,
    plan_sha256: String,
    steps: usize,
    // Pin both the inode and the contents for the lifetime of the lock.
    publication: OnceLock<(File, Publication)>,
}

fn destination(name: &OsStr) -> Result<String> {
    let bytes = name.as_bytes();
    if bytes.is_empty()
        || bytes == b"."
        || bytes == b".."
        || bytes.contains(&b'/')
        || bytes.contains(&0)
        || bytes.starts_with(PREFIX.as_bytes())
    {
        return Err(UNSAFE);
    }
    Ok(digest(bytes))
}

fn canonical(parent: &File, target: &str, plan: &str, history: &History) -> Result<Vec<u8>> {
    let meta = parent.metadata().map_err(|_| STORAGE)?;
    if !meta.is_dir() || !owner_only(&meta) || meta.mode() & 0o7777 != 0o700 || meta.nlink() == 0 {
        return Err(UNSAFE);
    }
    // Keep the lookup name stable while binding the contents to the opened
    // parent. Both Linux identifiers are fixed-width little-endian u64s.
    let identity = [meta.dev().to_le_bytes(), meta.ino().to_le_bytes()].concat();
    let record = Record {
        schema: SCHEMA.into(),
        parent_sha256: digest(&identity),
        destination_sha256: target.into(),
        plan_sha256: plan.into(),
        through: history.entries.len(),
        history,
    };
    record_bytes(&record)
}

fn record_bytes(record: &impl Serialize) -> Result<Vec<u8>> {
    let mut bytes = serde_json::to_vec(record).map_err(|_| CONFLICT)?;
    bytes.push(b'\n');
    if bytes.len() as u64 > MAX_BYTES {
        return Err(CONFLICT);
    }
    Ok(bytes)
}

fn same_directory(path: &Path, lock: &Locked) -> bool {
    let Ok(meta) = lock.dir.metadata() else {
        return false;
    };
    owner_only(&meta)
        && meta.mode() & 0o7777 == 0o700
        && meta.nlink() != 0
        && fs::symlink_metadata(path).is_ok_and(|current| {
            current.is_dir() && (meta.dev(), meta.ino()) == (current.dev(), current.ino())
        })
}

fn same_file(path: &Path, file: &File) -> bool {
    file.metadata()
        .is_ok_and(|meta| owner_only(&meta) && meta.mode() & 0o7777 == 0o600)
        && backup::staged_file(path, file)
}

fn pin_file(path: &Path) -> Result<Option<File>> {
    match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_PATH | libc::O_NOFOLLOW)
        .open(path)
    {
        Ok(file) if same_file(path, &file) => Ok(Some(file)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        _ => Err(CONFLICT),
    }
}

fn read_pinned(path: &Path, file: &File) -> Result<Vec<u8>> {
    if !same_file(path, file) {
        return Err(CONFLICT);
    }
    let bytes = read_private(path, CONFLICT, CONFLICT)?;
    if !same_file(path, file) {
        return Err(CONFLICT);
    }
    Ok(bytes)
}

fn numbered(name: &str, prefix: &str) -> bool {
    let Some((pid, suffix)) = name.strip_prefix(prefix).and_then(|s| s.split_once('-')) else {
        return false;
    };
    pid.parse::<u32>()
        .is_ok_and(|n| n != 0 && n.to_string() == pid)
        && suffix
            .parse::<u32>()
            .is_ok_and(|n| n < 128 && n.to_string() == suffix)
}

fn inspect_directory(path: &Path, lock: &Locked, armed: bool) -> Result<()> {
    if !same_directory(path, lock) {
        return Err(CONFLICT);
    }
    for item in fs::read_dir(pinned(&lock.dir)).map_err(|_| CONFLICT)? {
        let item = item.map_err(|_| CONFLICT)?;
        let name = item.file_name();
        if name == CHECKPOINT || (armed && name == PUBLICATION) {
            continue;
        }
        // A crash before rename can leave a private temporary file. Never
        // read or clean it. Reject other names, including live journal files.
        let meta = fs::symlink_metadata(item.path()).map_err(|_| CONFLICT)?;
        if !name.to_str().is_some_and(|s| numbered(s, PENDING))
            || !meta.is_file()
            || !owner_only(&meta)
            || meta.mode() & 0o7777 != 0o600
            || meta.nlink() != 1
        {
            return Err(CONFLICT);
        }
    }
    Ok(())
}

fn prepare(file: &mut File, bytes: &[u8]) -> Result<()> {
    file.set_permissions(fs::Permissions::from_mode(0o600))
        .and_then(|_| file.write_all(bytes))
        .and_then(|_| file.sync_all())
        .map_err(|_| STORAGE)
}

// Publish a complete zero prefix without ever adopting an empty directory.
// None means a competing creator published first. Its checkpoint still has
// to pass the normal locked resume checks.
fn initialize(parent: &File, stage: &OsStr, zero: &[u8]) -> Result<Option<Locked>> {
    let root = pinned(parent);
    for suffix in 0..128 {
        let tmp = format!("{PREFIX}new-{}-{suffix}", std::process::id());
        let path = root.join(&tmp);
        match DirBuilder::new().mode(0o700).create(&path) {
            Ok(()) => (),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(_) => return Err(STORAGE),
        }
        let lock = lock_new(&path)?;
        let file_path = pinned(&lock.dir).join(CHECKPOINT);
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&file_path)
            .map_err(|_| STORAGE)?;
        prepare(&mut file, zero)?;
        lock.durable()?;
        inspect_directory(&path, &lock, false)?;
        if !same_file(&file_path, &file) {
            return Err(CONFLICT);
        }
        match publish_new(parent, OsStr::new(&tmp), stage) {
            Ok(()) => return Ok(Some(lock)),
            Err(error) => {
                if same_directory(&path, &lock)
                    && same_file(&file_path, &file)
                    && fs::remove_file(&file_path).is_ok()
                    && same_directory(&path, &lock)
                {
                    let _ = fs::remove_dir(&path);
                }
                return if error == "ALREADY_EXISTS" {
                    Ok(None)
                } else {
                    Err(error)
                };
            }
        }
    }
    Err(STORAGE)
}

impl Publication {
    fn checked_bytes(&self, stage: &Stage, checkpoint: &[u8]) -> Result<Vec<u8>> {
        if stage.history.entries.len() != stage.steps
            || self.schema != PUBLICATION_SCHEMA
            || self.plan_sha256 != stage.plan_sha256
            || self.checkpoint_sha256 != digest(checkpoint)
            || !numbered(&self.temporary_name, ".expense-init-")
            || self.marker_sha256.len() != 64
            || !self
                .marker_sha256
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        {
            return Err(CONFLICT);
        }
        record_bytes(self)
    }
}

impl Stage {
    fn checked_checkpoint(&self, parent: &File, name: &OsStr) -> Result<Vec<u8>> {
        let target = destination(name)?;
        let path = pinned(parent).join(format!("{PREFIX}{target}"));
        inspect_directory(&path, &self.lock, self.publication.get().is_some())?;
        let file = pinned(&self.lock.dir).join(CHECKPOINT);
        let expected = canonical(parent, &target, &self.plan_sha256, &self.history)?;
        if read_pinned(&file, &self.checkpoint)? != expected {
            return Err(CONFLICT);
        }
        Ok(expected)
    }

    pub(super) fn confirm(&self, parent: &File, name: &OsStr) -> Result<()> {
        let checkpoint = self.checked_checkpoint(parent, name)?;
        if let Some((file, publication)) = self.publication.get() {
            let path = pinned(&self.lock.dir).join(PUBLICATION);
            if read_pinned(&path, file)? != publication.checked_bytes(self, &checkpoint)? {
                return Err(CONFLICT);
            }
        }
        Ok(())
    }

    pub(super) fn intent(&self) -> Result<Option<(OsString, String)>> {
        self.confirm(&self.parent, &self.name)?;
        Ok(self.publication.get().map(|(_, p)| {
            (
                OsString::from(p.temporary_name.as_str()),
                p.marker_sha256.clone(),
            )
        }))
    }

    // After this rename only the recorded directory can finish the transfer.
    // Never replace an intent, even if the caller supplies identical bytes.
    pub(super) fn arm(&self, temporary_name: &OsStr, marker_sha256: &str) -> Result<()> {
        if self.publication.get().is_some() {
            return Err(CONFLICT);
        }
        let checkpoint = self.checked_checkpoint(&self.parent, &self.name)?;
        let publication = Publication {
            schema: PUBLICATION_SCHEMA.into(),
            plan_sha256: self.plan_sha256.clone(),
            checkpoint_sha256: digest(&checkpoint),
            temporary_name: temporary_name.to_str().ok_or(CONFLICT)?.into(),
            marker_sha256: marker_sha256.into(),
        };
        let bytes = publication.checked_bytes(self, &checkpoint)?;
        let root = pinned(&self.lock.dir);
        let (tmp, mut file) = temporary(&root, PENDING)?;
        prepare(&mut file, &bytes)?;
        #[cfg(test)]
        super::tests::interrupt("publication-prepared");
        self.confirm(&self.parent, &self.name)?;
        if read_pinned(&tmp, &file)? != bytes {
            return Err(CONFLICT);
        }
        publish_new(
            &self.lock.dir,
            tmp.file_name().ok_or(STORAGE)?,
            OsStr::new(PUBLICATION),
        )
        .map_err(|e| if e == "ALREADY_EXISTS" { CONFLICT } else { e })?;
        #[cfg(test)]
        super::tests::interrupt("publication-renamed");
        self.lock.durable()?;
        self.publication
            .set((file, publication))
            .map_err(|_| CONFLICT)?;
        self.confirm(&self.parent, &self.name)
    }

    fn replace(&mut self, parent: &File, name: &OsStr, next: History) -> Result<()> {
        let bytes = canonical(parent, &destination(name)?, &self.plan_sha256, &next)?;
        let root = pinned(&self.lock.dir);
        let (tmp, mut file) = temporary(&root, PENDING)?;
        prepare(&mut file, &bytes)?;
        #[cfg(test)]
        super::tests::interrupt("transfer-prepared");
        self.confirm(parent, name)?;
        if !same_file(&tmp, &file) {
            return Err(CONFLICT);
        }
        fs::rename(&tmp, root.join(CHECKPOINT)).map_err(|_| STORAGE)?;
        #[cfg(test)]
        super::tests::interrupt("transfer-renamed");
        self.lock.durable()?;
        self.checkpoint = file;
        self.history = next;
        Ok(())
    }
}

fn load(parent: &File, name: &OsStr, plan: &Plan, input: &[u8], create: bool) -> Result<Stage> {
    let target = destination(name)?;
    let plan_sha256 = plan.digest()?;
    let stage = OsString::from(format!("{PREFIX}{target}"));
    let path = pinned(parent).join(&stage);
    let created = match fs::symlink_metadata(&path) {
        Ok(_) => None,
        Err(e) if e.kind() == ErrorKind::NotFound => {
            if !create {
                return Err(CONFLICT);
            }
            let zero = canonical(parent, &target, &plan_sha256, &plan.prefix(input, 0)?)?;
            initialize(parent, &stage, &zero)?
        }
        Err(_) => return Err(STORAGE),
    };
    let lock = match created {
        Some(lock) => lock,
        None => Locked::open(&path).map_err(|e| if e == UNSAFE { CONFLICT } else { e })?,
    };
    if !same_directory(&path, &lock) {
        return Err(CONFLICT);
    }
    let root = pinned(&lock.dir);
    let file = root.join(CHECKPOINT);
    let checkpoint = pin_file(&file)?.ok_or(CONFLICT)?;
    let raw = read_pinned(&file, &checkpoint)?;
    let saved: Record<History> = serde_json::from_slice(&raw).map_err(|_| CONFLICT)?;
    if raw != canonical(parent, &target, &plan_sha256, &saved.history)? {
        return Err(CONFLICT);
    }
    let resumed_from = plan.verify_prefix(input, &saved.history)?;
    let publication = OnceLock::new();
    let path = root.join(PUBLICATION);
    if let Some(file) = pin_file(&path)? {
        let raw = read_pinned(&path, &file)?;
        let record: Publication = serde_json::from_slice(&raw).map_err(|_| CONFLICT)?;
        publication.set((file, record)).map_err(|_| CONFLICT)?;
    }
    let result = Stage {
        history: saved.history,
        resumed_from,
        parent: parent.try_clone().map_err(|_| STORAGE)?,
        name: name.to_owned(),
        lock,
        checkpoint,
        plan_sha256,
        steps: plan.steps(),
        publication,
    };
    result.confirm(parent, name)?;
    Ok(result)
}

// An already visible journal must have its original, complete evidence.
// A missing stage is a conflict. A read must never repair or recreate it.
pub(super) fn completed(parent: &File, name: &OsStr, plan: &Plan, input: &[u8]) -> Result<Stage> {
    let stage = load(parent, name, plan, input, false)?;
    if stage.publication.get().is_none() {
        return Err(CONFLICT);
    }
    Ok(stage)
}

pub(super) fn advance(
    parent: &File,
    name: &OsStr,
    plan: &Plan,
    input: &[u8],
    through: usize,
) -> Result<Stage> {
    if through > plan.steps() {
        return Err("INVALID_STEP");
    }
    let mut result = load(parent, name, plan, input, true)?;
    if through < result.resumed_from {
        return Err(CONFLICT);
    }
    // Also finish the syncs of a writer interrupted just after either rename.
    result.lock.durable()?;
    parent.sync_all().map_err(|_| "COMMIT_UNKNOWN")?;
    for step in result.resumed_from + 1..=through {
        result.replace(parent, name, plan.prefix(input, step)?)?;
    }
    result.confirm(parent, name)?;
    Ok(result)
}

#[cfg(test)]
mod tests;
