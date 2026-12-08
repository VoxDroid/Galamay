//! Durable file primitives: temporary names, flushing, placing a file without
//! replacing anything, copying with verification and careful removal.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};

use crate::hash::{CHUNK, hash_file, hex};

/// Prefix of every temporary name Galamay creates next to user files.
pub(crate) const TEMP_PREFIX: &str = ".galamay-tmp-";

/// A unique token for temporary names and trash folders.
pub(crate) fn token() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let t = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let local = 0u8;
    let addr = std::ptr::addr_of!(local) as usize;
    let mut h = Sha256::new();
    h.update(t.to_le_bytes());
    h.update(std::process::id().to_le_bytes());
    h.update(n.to_le_bytes());
    h.update(addr.to_le_bytes());
    let mut s = hex(&h.finalize());
    s.truncate(24);
    s
}

/// A fresh temporary name inside `dir`.
pub(crate) fn temp_in(dir: &Path) -> PathBuf {
    dir.join(format!("{TEMP_PREFIX}{}", token()))
}

/// Flushes a folder's entries to disk, best effort. On Unix this is `fsync`
/// on the folder. On Windows the folder is opened for writing with backup
/// semantics and flushed; NTFS journals its metadata either way.
pub(crate) fn sync_dir(dir: &Path) {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
        if let Ok(f) = OpenOptions::new()
            .write(true)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .open(dir)
        {
            let _ = f.sync_all();
        }
    }
    #[cfg(not(windows))]
    {
        if let Ok(f) = File::open(dir) {
            let _ = f.sync_all();
        }
    }
}

/// Flushes the folder that holds `path`.
pub(crate) fn sync_parent(path: &Path) {
    if let Some(p) = path.parent() {
        sync_dir(p);
    }
}

/// Creates a new file with this content and flushes it. Fails if it exists.
pub(crate) fn write_new(path: &Path, data: &[u8]) -> io::Result<()> {
    let mut f = OpenOptions::new().write(true).create_new(true).open(path)?;
    f.write_all(data)?;
    f.sync_all()
}

fn transient(e: &io::Error) -> bool {
    // Windows: sharing and lock violations, often a virus scanner or indexer
    // looking at a file for a moment.
    cfg!(windows) && matches!(e.raw_os_error(), Some(32 | 33))
}

/// `fs::rename`, retried briefly while another program holds the file.
pub(crate) fn rename_retry(from: &Path, to: &Path) -> io::Result<()> {
    let mut attempt: u64 = 0;
    loop {
        match fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(e) if attempt < 8 && transient(&e) => {
                attempt += 1;
                thread::sleep(Duration::from_millis(25 * attempt));
            }
            Err(e) => return Err(e),
        }
    }
}

/// Whether a rename failed because source and target are on different volumes.
pub(crate) fn is_cross_device(e: &io::Error) -> bool {
    if cfg!(windows) {
        e.raw_os_error() == Some(17) // ERROR_NOT_SAME_DEVICE
    } else {
        e.raw_os_error() == Some(18) // EXDEV
    }
}

/// Whether `p` is an empty regular file (Galamay's name reservation).
pub(crate) fn is_placeholder(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok_and(|m| m.is_file() && m.len() == 0)
}

/// Removes `p` if it is an empty regular file.
pub(crate) fn remove_placeholder(p: &Path) {
    if is_placeholder(p) {
        let _ = fs::remove_file(p);
    }
}

/// Moves the file `src` to `dst` without ever replacing something at `dst`.
///
/// The name `dst` is first reserved by creating it empty (which fails if
/// anything is there), then `src` is renamed over that reservation. Works on
/// every file system, unlike hard links. If the rename fails the reservation is
/// removed and the error returned; `src` is untouched.
pub(crate) fn place_file_no_clobber(src: &Path, dst: &Path) -> io::Result<()> {
    OpenOptions::new().write(true).create_new(true).open(dst)?;
    match rename_retry(src, dst) {
        Ok(()) => Ok(()),
        Err(e) => {
            remove_placeholder(dst);
            Err(e)
        }
    }
}

/// Moves the folder `src` to `dst` without replacing anything at `dst`.
pub(crate) fn place_dir_no_clobber(src: &Path, dst: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        // Reserve the name with an empty folder; rename replaces only an
        // empty folder, which is exactly our reservation.
        fs::create_dir(dst)?;
        match fs::rename(src, dst) {
            Ok(()) => Ok(()),
            Err(e) => {
                let _ = fs::remove_dir(dst);
                Err(e)
            }
        }
    }
    #[cfg(not(unix))]
    {
        // Windows never lets a rename replace a folder, and a folder rename
        // onto an existing name fails.
        if fs::symlink_metadata(dst).is_ok() {
            return Err(io::Error::from(io::ErrorKind::AlreadyExists));
        }
        rename_retry(src, dst)
    }
}

/// Copies one file to a new file `dst`, flushes it, then reads the copy back
/// and checks its SHA-256 against what was read from `src`. Returns the hash.
/// `on_chunk` runs after every chunk written. If `src` changes during the copy
/// the copy fails. On failure `dst` is removed.
pub(crate) fn copy_file_verified(
    src: &Path,
    dst: &Path,
    preserve_mtime: bool,
    on_chunk: &dyn Fn(),
) -> io::Result<String> {
    let result = copy_file_inner(src, dst, preserve_mtime, on_chunk);
    if result.is_err() {
        let _ = fs::remove_file(dst);
    }
    result
}

fn copy_file_inner(
    src: &Path,
    dst: &Path,
    preserve_mtime: bool,
    on_chunk: &dyn Fn(),
) -> io::Result<String> {
    let mut input = File::open(src)?;
    let before = input.metadata()?;
    let mut out = OpenOptions::new().write(true).create_new(true).open(dst)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; CHUNK];
    loop {
        let n = input.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        out.write_all(&buf[..n])?;
        on_chunk();
    }
    if preserve_mtime {
        if let Ok(t) = before.modified() {
            let _ = out.set_modified(t);
        }
    }
    out.sync_all()?;
    drop(out);
    let after = fs::metadata(src)?;
    if after.len() != before.len() || after.modified().ok() != before.modified().ok() {
        return Err(io::Error::other(
            "the original changed while it was being copied",
        ));
    }
    let expected = hex(&h.finalize());
    if hash_file(dst)? != expected {
        return Err(io::Error::other("the copy did not match the original"));
    }
    Ok(expected)
}

/// Copies a folder tree to the new folder `dst`, verifying every file by
/// SHA-256 and keeping file times and read-only flags. Links and special files
/// are refused (they cannot be recreated faithfully everywhere). On failure the
/// partial copy is removed.
pub(crate) fn copy_tree_verified(src: &Path, dst: &Path, on_chunk: &dyn Fn()) -> io::Result<()> {
    let result = copy_tree_inner(src, dst, on_chunk);
    if result.is_err() {
        let _ = remove_tree(dst);
    }
    result
}

fn copy_tree_inner(src: &Path, dst: &Path, on_chunk: &dyn Fn()) -> io::Result<()> {
    fs::create_dir(dst)?;
    let mut read_only: Vec<PathBuf> = Vec::new();
    let mut stack: Vec<(PathBuf, PathBuf)> = vec![(src.to_path_buf(), dst.to_path_buf())];
    while let Some((from_dir, to_dir)) = stack.pop() {
        for entry in fs::read_dir(&from_dir)? {
            let entry = entry?;
            let from = entry.path();
            let to = to_dir.join(entry.file_name());
            let meta = fs::symlink_metadata(&from)?;
            let ft = meta.file_type();
            if ft.is_symlink() {
                return Err(io::Error::other(format!(
                    "the folder contains a link ({}), which Galamay cannot carry to another drive",
                    crate::paths::display(&from)
                )));
            } else if ft.is_dir() {
                fs::create_dir(&to)?;
                stack.push((from, to));
            } else if ft.is_file() {
                copy_file_verified(&from, &to, true, on_chunk)?;
                if meta.permissions().readonly() {
                    read_only.push(to);
                }
            } else {
                return Err(io::Error::other(format!(
                    "the folder contains a special file ({}), which Galamay cannot copy",
                    crate::paths::display(&from)
                )));
            }
        }
        sync_dir(&to_dir);
    }
    for p in read_only {
        set_read_only(&p, true)?;
    }
    Ok(())
}

/// Sets or clears the read-only flag of a file.
pub(crate) fn set_read_only(p: &Path, ro: bool) -> io::Result<()> {
    let mut perms = fs::metadata(p)?.permissions();
    if perms.readonly() == ro {
        return Ok(());
    }
    #[allow(clippy::permissions_set_readonly_false)]
    perms.set_readonly(ro);
    fs::set_permissions(p, perms)
}

/// Removes a file Galamay is allowed to remove, clearing the read-only flag
/// first on Windows (where it blocks removal).
pub(crate) fn remove_file_forced(p: &Path) -> io::Result<()> {
    #[cfg(windows)]
    {
        if fs::symlink_metadata(p).is_ok_and(|m| m.is_file() && m.permissions().readonly()) {
            set_read_only(p, false)?;
        }
    }
    fs::remove_file(p)
}

/// Removes a folder tree that Galamay created or verified (its own temporary
/// copy, or a source already copied and verified). Links are removed as
/// links, never followed.
pub(crate) fn remove_tree(root: &Path) -> io::Result<()> {
    remove_tree_checked(root, None).map(|_| ())
}

/// Removes the tree at `root` bottom-up. When `verify_against` is given, a
/// file is removed only if the file at the same place under that folder has
/// the same SHA-256; others are kept. Returns what was kept.
pub(crate) fn remove_tree_checked(
    root: &Path,
    verify_against: Option<&Path>,
) -> io::Result<Vec<PathBuf>> {
    let mut kept: Vec<PathBuf> = Vec::new();
    // Post-order walk without recursion.
    let mut stack: Vec<(PathBuf, bool)> = vec![(root.to_path_buf(), false)];
    while let Some((p, visited)) = stack.pop() {
        let meta = match fs::symlink_metadata(&p) {
            Ok(m) => m,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
        };
        let ft = meta.file_type();
        if ft.is_dir() && !ft.is_symlink() {
            if visited {
                if fs::remove_dir(&p).is_err() {
                    kept.push(p);
                }
            } else {
                stack.push((p.clone(), true));
                for entry in fs::read_dir(&p)? {
                    stack.push((entry?.path(), false));
                }
            }
        } else if ft.is_symlink() {
            // A link: remove the link itself. Directory links and junctions
            // are removed with remove_dir on Windows.
            let r = fs::remove_file(&p).or_else(|_| fs::remove_dir(&p));
            if r.is_err() {
                kept.push(p);
            }
        } else {
            let ok = match verify_against {
                None => true,
                Some(other_root) => {
                    let rel = p.strip_prefix(root).unwrap_or(&p);
                    let twin = other_root.join(rel);
                    matches!((hash_file(&p), hash_file(&twin)), (Ok(a), Ok(b)) if a == b)
                }
            };
            if ok {
                if remove_file_forced(&p).is_err() {
                    kept.push(p);
                }
            } else {
                kept.push(p);
            }
        }
    }
    Ok(kept)
}

/// Removes a file or folder Galamay created as a temporary, if present.
pub(crate) fn remove_temp(p: &Path) {
    match fs::symlink_metadata(p) {
        Ok(m) if m.is_dir() => {
            let _ = remove_tree(p);
        }
        Ok(_) => {
            let _ = remove_file_forced(p);
        }
        Err(_) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_unique() {
        let a: std::collections::HashSet<String> = (0..1000).map(|_| token()).collect();
        assert_eq!(a.len(), 1000);
    }

    #[test]
    fn place_file_no_clobber_never_replaces_an_existing_file() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("src");
        let dst = d.path().join("dst");
        fs::write(&src, b"new").unwrap();
        fs::write(&dst, b"user work").unwrap();
        let e = place_file_no_clobber(&src, &dst).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&dst).unwrap(), b"user work");
        assert_eq!(fs::read(&src).unwrap(), b"new");
    }

    #[test]
    fn place_file_no_clobber_moves_when_free() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("src");
        let dst = d.path().join("dst");
        fs::write(&src, b"new").unwrap();
        place_file_no_clobber(&src, &dst).unwrap();
        assert_eq!(fs::read(&dst).unwrap(), b"new");
        assert!(!src.exists());
    }

    #[test]
    fn place_dir_no_clobber_never_replaces_an_existing_folder() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("src");
        let dst = d.path().join("dst");
        fs::create_dir(&src).unwrap();
        fs::create_dir(&dst).unwrap();
        assert!(place_dir_no_clobber(&src, &dst).is_err());
        assert!(src.is_dir());
    }

    #[test]
    fn copy_tree_verified_copies_content_times_and_read_only_flags() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("src");
        fs::create_dir_all(src.join("a/b")).unwrap();
        fs::write(src.join("a/b/f.txt"), b"hello").unwrap();
        fs::write(src.join("ro.txt"), b"ro").unwrap();
        set_read_only(&src.join("ro.txt"), true).unwrap();
        let dst = d.path().join("dst");
        copy_tree_verified(&src, &dst, &|| {}).unwrap();
        assert_eq!(fs::read(dst.join("a/b/f.txt")).unwrap(), b"hello");
        assert!(
            fs::metadata(dst.join("ro.txt"))
                .unwrap()
                .permissions()
                .readonly()
        );
        assert_eq!(
            crate::hash::dir_manifest(&src).unwrap(),
            crate::hash::dir_manifest(&dst).unwrap()
        );
        let kept = remove_tree_checked(&src, Some(&dst)).unwrap();
        assert!(kept.is_empty(), "{kept:?}");
        assert!(!src.exists());
    }

    #[test]
    fn remove_tree_checked_keeps_files_that_differ() {
        let d = tempfile::tempdir().unwrap();
        let a = d.path().join("a");
        let b = d.path().join("b");
        fs::create_dir_all(&a).unwrap();
        fs::create_dir_all(&b).unwrap();
        fs::write(a.join("same"), b"1").unwrap();
        fs::write(b.join("same"), b"1").unwrap();
        fs::write(a.join("diff"), b"mine").unwrap();
        fs::write(b.join("diff"), b"other").unwrap();
        let kept = remove_tree_checked(&a, Some(&b)).unwrap();
        assert!(kept.iter().any(|p| p.ends_with("diff")));
        assert!(!a.join("same").exists());
        assert_eq!(fs::read(a.join("diff")).unwrap(), b"mine");
    }
}
