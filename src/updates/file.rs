//! The AppImage's own file: fetching a new one beside it, putting that in its
//! place, and starting it.
//!
//! The new file gets the old one's name, so menu entries and scripts still
//! find it. The version that runs goes on undisturbed: it holds the old file
//! open, and the system deletes that once it is closed.

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

use super::signature::{self, Signed};

/// The download, in the AppImage's own folder: only within one file system
/// can it take the old one's place in one step.
const PART: &str = ".kuragari-update.part";

/// A release's AppImage on GitHub.
#[derive(Debug, Clone, PartialEq)]
pub struct Build {
    /// What the file has to be called. The signature is only for this name.
    pub name: String,
    pub url: String,
    pub size: u64,
    pub sha256: String,
    /// Where its signature is.
    pub signature: String,
}

#[derive(Debug)]
pub enum Failed {
    /// GitHub didn't answer, or the download broke off.
    Unreachable(reqwest::Error),
    /// The release has no checksum, so there is no telling what would arrive.
    NoBuild,
    /// What arrived isn't what the release says.
    Damaged,
    /// Its signature is missing, or not one of ours for this version.
    Unsigned,
    /// The AppImage was moved or deleted since Kuragari was started.
    Moved,
    Disk(io::Error),
}

impl fmt::Display for Failed {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Failed::Unreachable(e) if e.is_status() => write!(f, "GitHub didn't give out the new version. Try again later."),
            Failed::Unreachable(_) => write!(f, "GitHub can't be reached. Check that this computer is online."),
            Failed::NoBuild => write!(f, "This version has to be downloaded from GitHub."),
            Failed::Damaged => write!(f, "The download arrived damaged."),
            Failed::Unsigned => write!(f, "Kuragari's maker hasn't signed this version, so somebody else may have changed it. It wasn't installed, and your Kuragari is as it was. Don't install it by hand either."),
            Failed::Moved => write!(f, "Kuragari's file was moved. Close Kuragari and open it again first."),
            Failed::Disk(e) if e.kind() == io::ErrorKind::StorageFull => write!(f, "There isn't enough space on the disk."),
            Failed::Disk(e) => write!(f, "The new version couldn't be saved: {e}"),
        }
    }
}

impl Failed {
    /// What arrived may be somebody else's, so the user mustn't be sent to get it.
    pub fn refused(&self) -> bool {
        matches!(self, Failed::Unsigned)
    }

    /// What the log has on top of the sentence.
    pub fn cause(&self) -> String {
        match self {
            Failed::Unreachable(e) => format!(" ({e})"),
            _ => String::new(),
        }
    }
}

impl From<io::Error> for Failed {
    fn from(e: io::Error) -> Self {
        Failed::Disk(e)
    }
}

/// A new version, complete and checked, that isn't in place yet. Deletes its
/// file when it is dropped before that, also when a download is cancelled.
#[derive(Debug)]
pub struct New {
    part: PathBuf,
}

impl Drop for New {
    fn drop(&mut self) {
        // Gone already once it is in place.
        let _ = fs::remove_file(&self.part);
    }
}

impl New {
    /// Replaces `image`, in one step: there is always a whole file there.
    pub fn put_in_place(self, image: &Path) -> Result<(), Failed> {
        let old = fs::metadata(image).map_err(|_| Failed::Moved)?;
        // Who may run it stays as it was.
        fs::set_permissions(&self.part, old.permissions())?;
        Ok(fs::rename(&self.part, image)?)
    }
}

/// Downloads `build` into the folder of `image` and checks it, also that it is
/// signed with one of `keys`. `progress` hears each new percent.
pub async fn fetch(http: &reqwest::Client, build: &Build, image: &Path, keys: &[String], progress: impl Fn(u8)) -> Result<New, Failed> {
    if !image.is_file() {
        return Err(Failed::Moved);
    }
    // First, as it is small and may already say no.
    let signed = Signed::read(&signature(http, &build.signature).await?, &build.name, keys).ok_or(Failed::Unsigned)?;
    let mut check = signed.check().ok_or(Failed::Unsigned)?;
    let new = New { part: image.with_file_name(PART) };
    // Left by a Kuragari that was closed halfway.
    let _ = fs::remove_file(&new.part);
    let mut file = tokio::fs::OpenOptions::new().write(true).create_new(true).open(&new.part).await?;

    let answer = http.get(&build.url).send().await.and_then(|a| a.error_for_status());
    let mut answer = answer.map_err(Failed::Unreachable)?;
    let mut hash = Sha256::new();
    let (mut got, mut said) = (0u64, 0);
    while let Some(bytes) = answer.chunk().await.map_err(Failed::Unreachable)? {
        got += bytes.len() as u64;
        if got > build.size {
            return Err(Failed::Damaged);
        }
        hash.update(&bytes);
        check.update(&bytes);
        file.write_all(&bytes).await?;
        let percent = (got * 100 / build.size) as u8;
        if percent != said {
            said = percent;
            progress(percent);
        }
    }
    let sha256: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if got != build.size || sha256 != build.sha256 {
        return Err(Failed::Damaged);
    }
    // The checksum comes from GitHub as well, so only this says who made it.
    check.finalize().map_err(|_| Failed::Unsigned)?;
    // tokio reports a write that failed (a full disk) with the next call, and
    // `sync_all` leaves it out.
    file.flush().await?;
    // On the disk before it takes the old one's place: a power cut must not
    // leave an empty file there.
    file.sync_all().await?;
    if file.metadata().await?.len() != build.size {
        return Err(Failed::Damaged);
    }
    Ok(new)
}

/// The text of the signature at `url`.
async fn signature(http: &reqwest::Client, url: &str) -> Result<String, Failed> {
    let answer = http.get(url).send().await.and_then(|a| a.error_for_status());
    let mut answer = answer.map_err(Failed::Unreachable)?;
    let mut text = Vec::new();
    while let Some(bytes) = answer.chunk().await.map_err(Failed::Unreachable)? {
        text.extend_from_slice(&bytes);
        if text.len() > signature::MAX_SIZE {
            return Err(Failed::Unsigned);
        }
    }
    String::from_utf8(text).map_err(|_| Failed::Unsigned)
}

/// Whether this user can put another file in the place of `image`.
#[cfg(target_os = "linux")]
pub fn replaceable(image: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Some(folder) = image.parent().and_then(|f| std::ffi::CString::new(f.as_os_str().as_bytes()).ok()) else { return false };
    // SAFETY: `folder` ends in a zero and lives until the call returns.
    image.is_file() && unsafe { libc::access(folder.as_ptr(), libc::W_OK | libc::X_OK) } == 0
}

/// Whether `file` belongs to a user. What a package installs is root's.
#[cfg(target_os = "linux")]
pub fn of_a_user(file: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    file.metadata().is_ok_and(|m| m.uid() != 0)
}

/// Becomes `image`, which only returns when that fails.
#[cfg(target_os = "linux")]
pub fn start(image: &Path) -> io::Error {
    use std::os::unix::process::CommandExt;
    let mut command = std::process::Command::new(image);
    // Run unpacked, because this system can't mount it: so has the new one.
    if std::env::var_os("APPDIR").is_some_and(|dir| dir.to_string_lossy().contains("appimage_extracted_")) {
        command.env("APPIMAGE_EXTRACT_AND_RUN", "1");
    }
    // The old one's, which would be wrong for programs that the new one starts.
    for name in ["APPIMAGE", "APPDIR", "ARGV0", "OWD"] {
        command.env_remove(name);
    }
    // The AppImage stays mounted while anyone has the files open that it hands
    // to the program inside, so they must not reach the new version.
    // SAFETY: only marks files to be closed when another program takes over.
    // An older kernel refuses, and the old version stays mounted until the new
    // one is closed.
    unsafe {
        libc::close_range(3, libc::c_uint::MAX, libc::CLOSE_RANGE_CLOEXEC as libc::c_int);
    }
    command.exec()
}

#[cfg(not(target_os = "linux"))]
pub fn replaceable(_: &Path) -> bool {
    false
}

#[cfg(not(target_os = "linux"))]
pub fn of_a_user(_: &Path) -> bool {
    false
}

#[cfg(not(target_os = "linux"))]
pub fn start(_: &Path) -> io::Error {
    io::ErrorKind::Unsupported.into()
}
