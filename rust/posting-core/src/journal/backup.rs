//! Canonical, separately verifiable copies of the full request journal.
use super::*;
use rentgen_posting_core::model::Report;
use std::os::unix::fs::PermissionsExt;

pub(super) mod compare;
pub(super) mod delta;

const SCHEMA: &str = "rentgen.expense.backup/1";
const UNSAFE_BACKUP: &str = "UNSAFE_BACKUP";
const CORRUPT_BACKUP: &str = "CORRUPT_BACKUP";

#[derive(Serialize)]
pub(super) struct Summary {
    sha256: String,
    bytes: usize,
    warehouse: String,
    entries: usize,
}

fn location(path: &Path, writing: bool) -> Result<(File, &OsStr)> {
    // Path::file_name strips trailing separators and '/.'. Reject directory
    // spellings rather than publishing an unintended regular file.
    let raw = path.as_os_str().as_bytes();
    if raw.ends_with(b"/") || raw.ends_with(b"/.") {
        return Err(UNSAFE_BACKUP);
    }
    if writing {
        return output_parent(path, &["checkpoint.json", "publication.json"])
            .map_err(|_| UNSAFE_BACKUP);
    }
    // Keep legacy backup names such as access.json readable.
    let (parent, name) = parent_and_name(path).map_err(|_| UNSAFE_BACKUP)?;
    if name == "-" || name == "history.json" || staging_name(name) {
        return Err(UNSAFE_BACKUP);
    }
    Ok((parent, name))
}

pub(super) fn staged_file(path: &Path, file: &File) -> bool {
    let Ok(meta) = file.metadata() else {
        return false;
    };
    fs::symlink_metadata(path).is_ok_and(|check| {
        check.is_file()
            && check.nlink() == 1
            && (check.dev(), check.ino()) == (meta.dev(), meta.ino())
    })
}

fn checked_bytes(history: &History) -> Result<Vec<u8>> {
    let report = history.report()?;
    delta::check_pairs(history, &report, 0).map_err(|_| CORRUPT)?;
    encode(history, Some(SCHEMA))
}

pub(super) fn fingerprint(history: &History) -> Result<String> {
    Ok(digest(&checked_bytes(history)?))
}

pub(super) fn create(dir: &Path, path: &Path) -> Result<Summary> {
    let lock = Locked::open(dir)?;
    let history = lock.load()?;
    let bytes = checked_bytes(&history)?;
    publish(path, &bytes)?;
    Ok(Summary {
        sha256: digest(&bytes),
        bytes: bytes.len(),
        warehouse: history.initial.warehouse,
        entries: history.entries.len(),
    })
}

fn publish(path: &Path, bytes: &[u8]) -> Result<()> {
    let (parent, name) = location(path, true)?;
    let root = pinned(&parent);
    ensure_absent(&root, name)?;
    let (tmp, mut file) = temporary(&root, ".expense-backup-")?;
    #[cfg(test)]
    tests::interrupt("backup-created");
    let publish = (|| {
        file.set_permissions(fs::Permissions::from_mode(0o600))
            .and_then(|_| file.write_all(bytes))
            .and_then(|_| file.sync_all())
            .map_err(|_| STORAGE)?;
        #[cfg(test)]
        tests::interrupt("backup-prepared");
        if !staged_file(&tmp, &file) {
            return Err(STORAGE);
        }
        publish_new(&parent, tmp.file_name().ok_or(STORAGE)?, name)
    })();
    if let Err(error) = publish {
        if staged_file(&tmp, &file) {
            let _ = fs::remove_file(tmp);
        }
        return Err(error);
    }
    #[cfg(test)]
    tests::interrupt("backup-published");
    parent.sync_all().map_err(|_| "COMMIT_UNKNOWN")?;
    #[cfg(test)]
    tests::interrupt("backup-synced");
    Ok(())
}

fn pinned_bytes(
    path: &Path,
    trusted: &OsStr,
    damaged: &'static str,
    mismatch: &'static str,
) -> Result<Vec<u8>> {
    let trusted = trusted.as_bytes();
    if trusted.len() != 64
        || !trusted
            .iter()
            .all(|&b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    {
        return Err("INVALID_SHA256");
    }
    let (parent, name) = location(path, false)?;
    let bytes = read_private(&pinned(&parent).join(name), UNSAFE_BACKUP, damaged)?;
    // Verify the separately retained digest before parsing any supplied history.
    if digest(&bytes).as_bytes() != trusted {
        return Err(mismatch);
    }
    Ok(bytes)
}

fn verified(path: &Path, trusted: &OsStr) -> Result<(History, Report)> {
    let bytes = pinned_bytes(path, trusted, CORRUPT_BACKUP, "BACKUP_MISMATCH")?;
    let history = decode(&bytes, Some(SCHEMA)).map_err(|_| CORRUPT_BACKUP)?;
    let report = history.report().map_err(|_| CORRUPT_BACKUP)?;
    Ok((history, report))
}

pub(super) fn restore(dir: &Path, path: &Path, trusted: &OsStr) -> Result<Report> {
    let (history, report) = verified(path, trusted)?;
    delta::check_pairs(&history, &report, 0).map_err(|_| CORRUPT_BACKUP)?;
    init(dir, history)?;
    Ok(report)
}
