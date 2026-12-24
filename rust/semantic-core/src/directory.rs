//! Check the same descriptor chain at every existing POSIX read boundary.
//! The enclosing host owns the descriptors, closes them in reverse order,
//! and requests separate private mode and ACL checks. No duplicate descriptors,
//! directory reopens, or successful decisions survive between calls.
use nix::fcntl::AtFlags;
use nix::sys::stat::{fstat, fstatat, FileStat, SFlag};
use pyo3::{
    exceptions::{PyOSError, PyValueError},
    prelude::*,
};
use std::{
    ffi::{CString, OsString},
    os::unix::{
        ffi::{OsStrExt, OsStringExt},
        io::RawFd,
    },
};

type Identity = (i128, u64, u32, u32, u32);
pub(crate) type Input = (RawFd, Option<RawFd>, OsString, Identity);

struct Member {
    fd: RawFd,
    parent: Option<RawFd>,
    name: CString,
    identity: Identity,
}

fn matches(info: &FileStat, expected: &Identity) -> bool {
    let (dev, inode, mode, uid, gid) = *expected;
    info.st_mode & SFlag::S_IFMT.bits() == SFlag::S_IFDIR.bits()
        && i128::from(info.st_dev) == dev
        && info.st_ino == inode
        && u64::from(info.st_mode) == u64::from(mode)
        && info.st_uid == uid
        && info.st_gid == gid
}

#[pyclass(frozen, module = "_rentgen_semantic")]
pub(crate) struct DirectoryChain {
    members: Vec<Member>,
}

impl DirectoryChain {
    pub fn bind(chain: Vec<Input>) -> PyResult<Self> {
        let invalid = || PyValueError::new_err("Expected the complete open directory chain");
        if chain.is_empty() {
            return Err(invalid());
        }
        let mut members = Vec::with_capacity(chain.len());
        let mut previous = None;
        for (fd, parent, name, identity) in chain {
            let bytes = name.as_os_str().as_bytes();
            if fd < 0
                || parent != previous
                || if previous.is_none() {
                    bytes != b"/"
                } else {
                    bytes.is_empty() || matches!(bytes, b"." | b"..") || bytes.contains(&b'/')
                }
            {
                return Err(invalid());
            }
            let name = CString::new(bytes).map_err(|_| invalid())?;
            members.push(Member {
                fd,
                parent,
                name,
                identity,
            });
            previous = Some(fd);
        }
        Ok(Self { members })
    }
}

/// Only pinned Linux snapshot sessions opt in. Other callers, platforms and
/// older modules still use DirectoryChain and the host ACL implementation.
#[cfg(target_os = "linux")]
#[pyclass(frozen, module = "_rentgen_semantic")]
pub(crate) struct SnapshotChain(pub(super) DirectoryChain);

#[cfg(target_os = "linux")]
#[pymethods]
impl SnapshotChain {
    fn __call__(&self) -> PyResult<bool> {
        self.0.__call__()
    }

    fn private_directories(&self, descriptors: Vec<RawFd>) -> PyResult<bool> {
        use nix::{errno::Errno, unistd::geteuid};
        use std::os::fd::AsRawFd;
        use xattr::FileExt;

        // Each borrow lives only between the fresh fstat and the end of this
        // iteration, with the GIL held. Never convert a path or take ownership.
        struct Held<'a>(&'a Member);
        impl AsRawFd for Held<'_> {
            fn as_raw_fd(&self) -> RawFd {
                self.0.fd
            }
        }
        impl FileExt for Held<'_> {}

        // Retained generations start at a private root. Every descendant
        // opened by a snapshot session must be private as well.
        if descriptors.is_empty() || descriptors.len() > self.0.members.len() {
            return Ok(false);
        }
        let first = self.0.members.len() - descriptors.len();
        for (member, fd) in self.0.members[first..].iter().zip(descriptors) {
            if member.fd != fd {
                return Ok(false);
            }
            let info = fstat(fd).map_err(|e| PyOSError::new_err((e as i32, e.desc())))?;
            if !matches(&info, &member.identity)
                || info.st_uid != geteuid().as_raw()
                || info.st_mode & 0o7777 != 0o700
            {
                return Ok(false);
            }
            let held = Held(member);
            for name in ["system.posix_acl_access", "system.posix_acl_default"] {
                match held.get_xattr(name) {
                    Ok(None) => (),
                    Err(e) if e.raw_os_error() == Some(Errno::EOPNOTSUPP as i32) => (),
                    Ok(Some(_)) => return Ok(false),
                    Err(e) => return Err(e.into()),
                }
            }
        }
        Ok(true)
    }
}

#[pymethods]
impl DirectoryChain {
    // Hold the GIL throughout the walk. Do not release, duplicate or own a
    // borrowed descriptor. Even the final component is checked without links.
    fn __call__(&self) -> PyResult<bool> {
        for member in &self.members {
            // Pass the errno as an integer so CPython selects the same OSError
            // subclass and keeps .errno just as os.fstat / os.stat would.
            let info = fstat(member.fd).map_err(|e| PyOSError::new_err((e as i32, e.desc())))?;
            if !matches(&info, &member.identity) {
                return Ok(false);
            }
            if let Some(parent) = member.parent {
                let entry = fstatat(
                    Some(parent),
                    member.name.as_c_str(),
                    AtFlags::AT_SYMLINK_NOFOLLOW,
                )
                .map_err(|e| {
                    let name = OsString::from_vec(member.name.as_bytes().to_owned());
                    PyOSError::new_err((e as i32, e.desc(), name))
                })?;
                if !matches(&entry, &member.identity) {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }
}
