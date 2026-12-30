//! Publish a verified import as a new, unshared Linux journal. A completed
//! transfer retry checks the published bytes and never rewrites a live copy.
use super::*;
use rentgen_posting_core::transfer::Plan;
use std::os::unix::fs::PermissionsExt;

pub(super) const MARKER: &str = "transfer.json";
const CONFLICT: &str = "TRANSFER_CONFLICT";

#[derive(Debug, Serialize)]
pub(super) struct Progress {
    schema: &'static str,
    plan_sha256: String,
    through: usize,
    steps: usize,
    resumed_from: usize,
    published: bool,
    already_published: bool,
}

#[derive(Serialize)]
struct Origin<'a> {
    schema: &'static str,
    plan_sha256: &'a str,
    destination_sha256: String,
    parent_sha256: String,
    journal_sha256: String,
}

fn directory_digest(file: &File) -> Result<String> {
    let meta = file.metadata().map_err(|_| STORAGE)?;
    Ok(digest(
        &[meta.dev().to_le_bytes(), meta.ino().to_le_bytes()].concat(),
    ))
}

fn marker(lock: &Locked, parent: &File, name: &OsStr, pin: &str) -> Result<Vec<u8>> {
    // A same-filesystem rename preserves the directory identity. A copy,
    // including one with the same basename, is a different import target.
    let origin = Origin {
        schema: "rentgen.expense.origin/1",
        plan_sha256: pin,
        destination_sha256: digest(name.as_bytes()),
        parent_sha256: directory_digest(parent)?,
        journal_sha256: directory_digest(&lock.dir)?,
    };
    let mut bytes = serde_json::to_vec(&origin).map_err(|_| STORAGE)?;
    bytes.push(b'\n');
    Ok(bytes)
}

fn write_marker(lock: &Locked, parent: &File, name: &OsStr, pin: &str) -> Result<()> {
    let bytes = marker(lock, parent, name, pin)?;
    let path = pinned(&lock.dir).join(MARKER);
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)
        .map_err(|_| STORAGE)?;
    file.set_permissions(fs::Permissions::from_mode(0o600))
        .and_then(|_| file.write_all(&bytes))
        .and_then(|_| file.sync_all())
        .map_err(|_| STORAGE)?;
    if !backup::staged_file(&path, &file) || read_private(&path, UNSAFE, STORAGE)? != bytes {
        return Err(UNSAFE);
    }
    lock.durable()
}

// The stage pins the journal directory identity via the exact marker. Never
// republish a fresh copy if the one that was armed has disappeared.
fn check_directory(path: &Path, lock: &Locked) -> Result<()> {
    let meta = lock.dir.metadata().map_err(|_| STORAGE)?;
    let current = fs::symlink_metadata(path).map_err(|_| CONFLICT)?;
    if !current.is_dir()
        || !owner_only(&current)
        || current.mode() & 0o7777 != 0o700
        || (meta.dev(), meta.ino()) != (current.dev(), current.ino())
    {
        return Err(CONFLICT);
    }
    Ok(())
}

fn check_bytes(path: &Path, expected: &[u8]) -> Result<()> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_PATH | libc::O_NOFOLLOW)
        .open(path)
        .map_err(|_| CONFLICT)?;
    let meta = file.metadata().map_err(|_| CONFLICT)?;
    if !owner_only(&meta)
        || meta.mode() & 0o7777 != 0o600
        || !backup::staged_file(path, &file)
        || read_private(path, CONFLICT, CONFLICT)? != expected
        || !backup::staged_file(path, &file)
    {
        return Err(CONFLICT);
    }
    Ok(())
}

fn exists(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(_) => Err(STORAGE),
    }
}

fn open_journal(dir: &Path) -> Result<Locked> {
    Locked::open(dir).map_err(|error| if error == UNSAFE { CONFLICT } else { error })
}

struct Publication<'a> {
    parent: &'a File,
    name: &'a OsStr,
    pin: &'a str,
    stage: &'a transfer::Stage,
}

impl Publication<'_> {
    fn check(&self, lock: &Locked, name: &OsStr, marker_sha256: &str) -> Result<()> {
        let dir = pinned(self.parent).join(name);
        check_directory(&dir, lock)?;
        let root = pinned(&lock.dir);
        let expected = marker(lock, self.parent, self.name, self.pin)?;
        if digest(&expected) != marker_sha256 || exists(&root.join("access.json"))? {
            return Err(CONFLICT);
        }
        check_bytes(&root.join(MARKER), &expected)?;
        check_bytes(
            &root.join("history.json"),
            &encode(&self.stage.history, None)?,
        )?;
        // Only the two files we prepared may cross the publication boundary.
        if name != self.name {
            for entry in fs::read_dir(&root).map_err(|_| CONFLICT)? {
                let file = entry.map_err(|_| CONFLICT)?.file_name();
                if file != MARKER && file != "history.json" {
                    return Err(CONFLICT);
                }
            }
        }
        self.stage.confirm(self.parent, self.name)?;
        check_directory(&dir, lock)
    }

    fn already_published(&self) -> Result<()> {
        let (_, stamp) = self.stage.intent()?.ok_or(CONFLICT)?;
        let lock = open_journal(&pinned(self.parent).join(self.name))?;
        self.check(&lock, self.name, &stamp)?;
        // Finish a writer interrupted between rename and the parent fsync.
        lock.durable()?;
        self.parent.sync_all().map_err(|_| "COMMIT_UNKNOWN")
    }

    fn publish(&self) -> Result<()> {
        let (tmp, lock, stamp) = match self.stage.intent()? {
            Some((tmp, stamp)) => {
                let lock = open_journal(&pinned(self.parent).join(&tmp))?;
                (tmp, lock, stamp)
            }
            None => {
                let (tmp, lock) = prepare_new(self.parent, self.name, &self.stage.history)?;
                write_marker(&lock, self.parent, self.name, self.pin)?;
                let stamp = digest(&marker(&lock, self.parent, self.name, self.pin)?);
                self.check(&lock, &tmp, &stamp)?;
                self.parent.sync_all().map_err(|_| "COMMIT_UNKNOWN")?;
                self.stage.arm(&tmp, &stamp)?;
                (tmp, lock, stamp)
            }
        };
        #[cfg(test)]
        super::tests::interrupt("transfer-armed");
        self.check(&lock, &tmp, &stamp)?;
        if self.stage.intent()? != Some((tmp.clone(), stamp)) {
            return Err(CONFLICT);
        }
        // Retain the armed copy on any error, including a competing creator.
        // Hold the same journal lock until the successful rename is durable.
        publish_new(self.parent, &tmp, self.name).map_err(|error| {
            if error == "ALREADY_EXISTS" {
                CONFLICT
            } else {
                error
            }
        })?;
        #[cfg(test)]
        super::tests::interrupt("transfer-published");
        check_directory(&pinned(self.parent).join(self.name), &lock)
            .map_err(|_| "COMMIT_UNKNOWN")?;
        self.parent.sync_all().map_err(|_| "COMMIT_UNKNOWN")
    }
}

fn target(path: &Path) -> Result<(File, &OsStr)> {
    // A transfer also stores a checkpoint next to the new journal. Never
    // use a shared parent or another transfer's private storage for that.
    let raw = path.as_os_str().as_bytes();
    if raw.ends_with(b"/")
        || raw.ends_with(b"/.")
        || path.components().any(|part| {
            let component = part.as_os_str().as_bytes();
            component.starts_with(b".expense-transfer-")
                || component.starts_with(b".expense-init-")
                || component.starts_with(b".expense-backup-")
                || component.starts_with(b".pending-")
                || component == b".."
        })
    {
        return Err(UNSAFE);
    }
    let (parent, name) = parent_and_name(path)?;
    let meta = parent.metadata().map_err(|_| STORAGE)?;
    if !owner_only(&meta)
        || meta.mode() & 0o7777 != 0o700
        || meta.nlink() == 0
        || matches!(
            name.as_bytes(),
            b"-" | b"history.json"
                | b"access.json"
                | b"transfer.json"
                | b"checkpoint.json"
                | b"publication.json"
        )
    {
        return Err(UNSAFE);
    }
    let root = pinned(&parent);
    for reserved in [
        "history.json",
        "access.json",
        "transfer.json",
        "checkpoint.json",
        "publication.json",
    ] {
        match fs::symlink_metadata(root.join(reserved)) {
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Ok(_) => return Err(UNSAFE),
            Err(_) => return Err(STORAGE),
        }
    }
    Ok((parent, name))
}

pub(super) fn execute(
    path: &Path,
    plan: &Plan,
    input: &[u8],
    expected: &OsStr,
    through: usize,
) -> Result<Progress> {
    let pin = plan.digest()?;
    if expected.as_bytes() != pin.as_bytes() {
        return Err("TRANSFER_PIN_MISMATCH");
    }
    let steps = plan.steps();
    if through > steps {
        return Err("INVALID_STEP");
    }
    let (parent, name) = target(path)?;
    let live = pinned(&parent).join(name);
    let stage = if exists(&live)? {
        // Never create or advance a checkpoint to adopt an existing journal.
        if through != steps {
            return Err(CONFLICT);
        }
        transfer::completed(&parent, name, plan, input)?
    } else {
        transfer::advance(&parent, name, plan, input, through)?
    };
    stage.confirm(&parent, name)?;
    // A competing transfer may have published while we waited for the stage.
    let already_published = exists(&live)?;
    if through == steps {
        if plan.verify_prefix(input, &stage.history)? != steps {
            return Err(CONFLICT);
        }
        let publication = Publication {
            parent: &parent,
            name,
            pin: &pin,
            stage: &stage,
        };
        if already_published {
            publication.already_published()?;
        } else {
            publication.publish()?;
        }
    } else if already_published {
        return Err(CONFLICT);
    }
    Ok(Progress {
        schema: "rentgen.expense.transfer-progress/1",
        plan_sha256: pin,
        through,
        steps,
        resumed_from: stage.resumed_from,
        published: through == steps,
        already_published,
    })
}

#[cfg(test)]
mod tests;
