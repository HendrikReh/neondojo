//! Exclusive ownership of a library file, held through a lock file beside it.
//!
//! The lock is a POSIX record lock (`fcntl`), not `flock`. A child process that
//! another thread starts briefly shares every open file description of this
//! process, close-on-exec ones included. Such a child keeps a `flock` held after
//! the library closes its descriptor, so an immediate reopen fails with "already
//! open". A record lock belongs to this process alone and `close` releases it.
//!
//! Record locks never exclude their own process, and closing any descriptor of
//! the file releases them. The in-process registry therefore rejects a second
//! open of the same library and keeps at most one descriptor of each lock file.

use anyhow::{Context, Result};
use std::{
    collections::BTreeSet,
    fs::{File, OpenOptions},
    io,
    path::PathBuf,
    sync::Mutex,
};

static OPEN: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

pub(crate) struct FileLock {
    path: PathBuf,
    file: Option<File>,
}

impl FileLock {
    /// Locks `path`, creating it if needed. `path` must be derived from the
    /// library's canonical path so every open of one library uses the same key.
    /// A lock that is already held fails with `already_open`.
    pub(crate) fn acquire(path: PathBuf, already_open: &str) -> Result<Self> {
        Self::acquire_or(path, || already_open.to_owned())
    }

    /// [`acquire`](Self::acquire) failing with the error `already_open`
    /// makes, which callers can downcast to.
    pub(crate) fn acquire_or<C>(path: PathBuf, already_open: impl Fn() -> C) -> Result<Self>
    where
        C: std::fmt::Display + std::fmt::Debug + Send + Sync + 'static,
    {
        let mut open = OPEN.lock().unwrap_or_else(|e| e.into_inner());
        if open.contains(&path) {
            return Err(anyhow::Error::msg(already_open()));
        }
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&path)?;
        lock_exclusive(&file).with_context(already_open)?;
        open.insert(path.clone());
        Ok(Self {
            path,
            file: Some(file),
        })
    }
}

impl Drop for FileLock {
    fn drop(&mut self) {
        let mut open = OPEN.lock().unwrap_or_else(|e| e.into_inner());
        // Closing the only descriptor releases the record lock.
        drop(self.file.take());
        open.remove(&self.path);
    }
}

#[cfg(unix)]
fn lock_exclusive(file: &File) -> io::Result<()> {
    use std::os::fd::AsRawFd;

    // SAFETY: `flock` is plain data and all zeroes is valid. A zero start and
    // length cover the whole file.
    let mut range: libc::flock = unsafe { std::mem::zeroed() };
    range.l_type = libc::F_WRLCK as libc::c_short;
    range.l_whence = libc::SEEK_SET as libc::c_short;
    // SAFETY: `file` keeps the descriptor open for the call, and F_SETLK only
    // reads `range`.
    if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_SETLK, &range) } == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(not(unix))]
fn lock_exclusive(file: &File) -> io::Result<()> {
    file.try_lock().map_err(io::Error::from)
}
