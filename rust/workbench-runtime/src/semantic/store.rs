use super::{
    codec::{self, Reader},
    Failure, Result,
};
use crate::digest;
use rentgen_workbench_index::Digest;
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

const MAGIC: &[u8] = b"RGSEM\x01";
const MAX_IMAGE: usize = 128 * 1024 * 1024;

pub(super) struct Store {
    path: PathBuf,
    _lock: File,
    scope: Digest,
}

fn regular(path: &Path) -> Result<bool> {
    match path.symlink_metadata() {
        Ok(meta) if meta.is_file() => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        _ => Err(Failure::Storage),
    }
}

fn private() -> OpenOptions {
    let mut options = OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.write(true);
    options
}
impl Store {
    // The parent is a private directory controlled by the caller. No input
    // path from a source reference or a cached record is used for filesystem IO.
    pub fn acquire(dir: &Path, scope: Digest) -> Result<Self> {
        if !dir.symlink_metadata()?.is_dir() {
            return Err(Failure::Storage);
        }
        let path = dir.join(format!("{}.rgs", super::hex(scope)));
        let lock = path.with_extension("lock");
        regular(&lock)?;
        let file = private()
            .read(true)
            .create(true)
            .truncate(false)
            .open(lock)?;
        file.try_lock().map_err(|_| Failure::Busy)?;
        regular(&path)?;
        Ok(Self {
            path,
            scope,
            _lock: file,
        })
    }
    pub fn load(&self) -> Result<Vec<u8>> {
        self.load_bounded(MAX_IMAGE)
    }
    pub fn load_bounded(&self, limit: usize) -> Result<Vec<u8>> {
        if !regular(&self.path)? {
            return Ok(Vec::new());
        }
        let file = File::open(&self.path)?;
        let n = file.metadata()?.len();
        if n > limit.min(MAX_IMAGE) as u64 {
            return Ok(Vec::new());
        }
        let mut bytes = Vec::with_capacity(n as usize);
        file.take(n + 1).read_to_end(&mut bytes)?;
        if bytes.len() != n as usize {
            return Err(Failure::Storage);
        }
        Ok(bytes)
    }
    pub fn parse<'a>(&self, bytes: &'a [u8]) -> Result<Records<'a>> {
        let mut entries = BTreeMap::new();
        let snapshot = self.visit(bytes, |path, sha, raw| {
            if entries.insert(path, (sha, raw)).is_some() {
                return Err(Failure::Corrupt);
            }
            Ok(())
        })?;
        Ok(Records { snapshot, entries })
    }
    // Callers must discard every borrowed row on failure. The identity
    // directory has sorted paths and can merge directly with its inventory.
    pub fn visit<'a>(
        &self,
        bytes: &'a [u8],
        mut visit: impl FnMut(&'a str, Digest, &'a [u8]) -> Result<()>,
    ) -> Result<Digest> {
        let (data, expected) = bytes
            .split_at_checked(bytes.len().checked_sub(32).ok_or(Failure::Corrupt)?)
            .ok_or(Failure::Corrupt)?;
        if digest(data) != expected {
            return Err(Failure::Corrupt);
        }
        let mut reader = Reader(data);
        if reader.take(MAGIC.len())? != MAGIC || reader.take(32)? != self.scope {
            return Err(Failure::Corrupt);
        }
        let snapshot: Digest = reader.take(32)?.try_into().unwrap();
        let mut count = 0;
        while !reader.0.is_empty() {
            let path = reader.text()?;
            if count >= super::MAX_FILES || path.len() > 8192 {
                return Err(Failure::Corrupt);
            }
            visit(path, reader.take(32)?.try_into().unwrap(), reader.blob()?)?;
            count += 1;
        }
        Ok(snapshot)
    }
    pub fn start(&self, snapshot: Digest) -> Vec<u8> {
        [MAGIC, &self.scope, &snapshot].concat()
    }
    pub fn record(
        out: &mut Vec<u8>,
        path: &str,
        sha: Digest,
        encode: impl FnOnce(&mut Vec<u8>) -> Result<()>,
    ) -> Result<()> {
        codec::blob(out, path.as_bytes());
        out.extend(sha);
        let offset = out.len();
        codec::number(out, 0);
        encode(out)?;
        if out.len() > MAX_IMAGE - 32 {
            return Err(Failure::Limit);
        }
        let len = out.len() - offset - 4;
        out[offset..offset + 4].copy_from_slice(&(len as u32).to_le_bytes());
        Ok(())
    }
    pub fn commit(&self, bytes: &[u8], authorize: &mut impl FnMut() -> Result<()>) -> Result<()> {
        let tmp = self
            .path
            .with_extension(format!("{}.tmp", std::process::id()));
        let mut f = private().create_new(true).open(&tmp)?;
        let staged: Result<()> = (|| {
            f.write_all(bytes)?;
            f.write_all(&digest(bytes))?;
            f.sync_all()?;
            drop(f);
            authorize()?;
            fs::rename(&tmp, &self.path)?;
            Ok(())
        })();
        if staged.is_err() {
            let _ = fs::remove_file(tmp);
        }
        staged?;
        #[cfg(unix)]
        File::open(self.path.parent().unwrap())?.sync_all()?;
        Ok(())
    }
}
#[derive(Default)]
pub(super) struct Records<'a> {
    pub snapshot: Digest,
    pub entries: BTreeMap<&'a str, (Digest, &'a [u8])>,
}
