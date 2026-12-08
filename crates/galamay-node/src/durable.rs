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

/// The error a copy returns when its original changed while it was being
/// copied. Callers can tell it apart with [`is_changed`].
#[derive(Debug)]
pub(crate) struct Changed;

impl std::fmt::Display for Changed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the original changed while it was being copied")
    }
}

impl std::error::Error for Changed {}

pub(crate) fn changed_error() -> io::Error {
    io::Error::other(Changed)
}

/// Whether `e` says the original changed during a copy.
pub(crate) fn is_changed(e: &io::Error) -> bool {
    e.get_ref().is_some_and(|inner| inner.is::<Changed>())
}

/// Copies one file to the new file `dst`, flushes it, then checks the copy's
/// SHA-256 against the original. Returns the hash. If `src` changes during
/// the copy the copy fails with [`is_changed`]. On failure `dst` is removed.
///
/// With `whole` the file is copied the way the operating system copies it,
/// keeping its attributes, its modified time and, on Windows, its alternate
/// data streams (which carry the Mark of the Web); on macOS its extended
/// attributes. This is what moving across volumes and `fs.copy` use. Without
/// `whole` only the content is copied (the blob store). `on_chunk` runs after
/// every chunk of the content.
pub(crate) fn copy_file_verified(
    src: &Path,
    dst: &Path,
    whole: bool,
    on_chunk: &dyn Fn(),
) -> io::Result<String> {
    let result = if whole {
        copy_whole(src, dst, on_chunk)
    } else {
        copy_content(src, dst, on_chunk)
    };
    if result.is_err() {
        let _ = remove_file_forced(dst);
    }
    result
}

fn stamp(m: &fs::Metadata) -> (u64, Option<SystemTime>) {
    (m.len(), m.modified().ok())
}

fn copy_content(src: &Path, dst: &Path, on_chunk: &dyn Fn()) -> io::Result<String> {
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
    out.sync_all()?;
    drop(out);
    if stamp(&fs::metadata(src)?) != stamp(&before) {
        return Err(changed_error());
    }
    let expected = hex(&h.finalize());
    if hash_file(dst)? != expected {
        return Err(io::Error::other("the copy did not match the original"));
    }
    Ok(expected)
}

fn copy_whole(src: &Path, dst: &Path, on_chunk: &dyn Fn()) -> io::Result<String> {
    let before = fs::symlink_metadata(src)?;
    if !before.is_file() {
        return Err(io::Error::other("it is not a regular file"));
    }
    // `fs::copy` replaces an existing file; Galamay's targets are fresh
    // temporary names, and this keeps it that way.
    if fs::symlink_metadata(dst).is_ok() {
        return Err(io::Error::from(io::ErrorKind::AlreadyExists));
    }
    // Windows: CopyFileEx, with streams, attributes and times. macOS:
    // fcopyfile with extended attributes. Linux: content and permissions.
    fs::copy(src, dst)?;
    #[cfg(not(windows))]
    {
        if let Ok(t) = before.modified() {
            File::open(dst)?.set_modified(t)?;
        }
    }
    // Read the copy back (reporting progress), then the original again.
    let mut f = File::open(dst)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; CHUNK];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        on_chunk();
    }
    drop(f);
    let copy_hash = hex(&h.finalize());
    let src_hash = hash_file(src)?;
    if stamp(&fs::symlink_metadata(src)?) != stamp(&before) {
        return Err(changed_error());
    }
    if src_hash != copy_hash {
        return Err(io::Error::other("the copy did not match the original"));
    }
    flush_file(dst)?;
    Ok(copy_hash)
}

/// Flushes a file's content to disk. On Windows a read-only file is made
/// writable for the moment it takes, because flushing needs write access.
pub(crate) fn flush_file(p: &Path) -> io::Result<()> {
    #[cfg(windows)]
    {
        let ro = fs::symlink_metadata(p)?.permissions().readonly();
        if ro {
            set_read_only(p, false)?;
        }
        let r = OpenOptions::new()
            .write(true)
            .open(p)
            .and_then(|f| f.sync_all());
        if ro {
            set_read_only(p, true)?;
        }
        r
    }
    #[cfg(not(windows))]
    {
        File::open(p)?.sync_all()
    }
}

/// Checks, without changing anything, that every entry of `root` (itself
/// included; links are not followed) could be removed now. On Windows each one
/// is opened for deletion, which fails while another program holds it open
/// without allowing that. Elsewhere open files can be removed, so this only
/// returns `Ok`. Returns the first entry that cannot be removed.
pub(crate) fn check_removable(root: &Path) -> Result<(), (PathBuf, io::Error)> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const DELETE: u32 = 0x0001_0000;
        const SHARE_ALL: u32 = 0x1 | 0x2 | 0x4;
        const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        let open = |p: &Path| {
            OpenOptions::new()
                .access_mode(DELETE)
                .share_mode(SHARE_ALL)
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
                .open(p)
                .map(drop)
                .map_err(|e| (p.to_path_buf(), e))
        };
        let mut stack = vec![root.to_path_buf()];
        while let Some(p) = stack.pop() {
            open(&p)?;
            let meta = fs::symlink_metadata(&p).map_err(|e| (p.clone(), e))?;
            if meta.is_dir() && !meta.file_type().is_symlink() {
                for entry in fs::read_dir(&p).map_err(|e| (p.clone(), e))? {
                    stack.push(entry.map_err(|e| (p.clone(), e))?.path());
                }
            }
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = root;
        Ok(())
    }
}

/// Takes back a cross-volume move whose source could not be removed
/// completely: everything that was already removed from `src` is copied back
/// from the verified `copy` (nothing at `src` is replaced), and then the copy
/// is removed. If putting something back fails, the copy is kept, because it
/// may hold the only remaining version.
pub(crate) fn restore_from_copy(src: &Path, copy: &Path, is_dir: bool) -> io::Result<()> {
    let put_back = |from: &Path, to: &Path| -> io::Result<()> {
        let parent = to
            .parent()
            .ok_or_else(|| io::Error::other("it has no parent folder"))?;
        let temp = temp_in(parent);
        copy_file_verified(from, &temp, true, &|| {})?;
        if let Err(e) = place_file_no_clobber(&temp, to) {
            let _ = remove_file_forced(&temp);
            return Err(e);
        }
        sync_dir(parent);
        Ok(())
    };
    if !is_dir {
        if fs::symlink_metadata(src).is_err() {
            put_back(copy, src)?;
        }
        return remove_file_forced(copy);
    }
    // Folders recreated here get back what they carried (attributes,
    // streams) from the copy, once their entries are in place.
    let mut made: Vec<(PathBuf, PathBuf)> = Vec::new();
    if fs::symlink_metadata(src).is_err() {
        fs::create_dir(src)?;
        made.push((copy.to_path_buf(), src.to_path_buf()));
    }
    let mut stack: Vec<(PathBuf, PathBuf)> = vec![(copy.to_path_buf(), src.to_path_buf())];
    while let Some((from_dir, to_dir)) = stack.pop() {
        for entry in fs::read_dir(&from_dir)? {
            let entry = entry?;
            let from = entry.path();
            let to = to_dir.join(entry.file_name());
            let ft = fs::symlink_metadata(&from)?.file_type();
            if ft.is_symlink() {
                return Err(io::Error::other("the copy holds a link"));
            }
            if ft.is_dir() {
                if fs::symlink_metadata(&to).is_err() {
                    fs::create_dir(&to)?;
                    made.push((from.clone(), to.clone()));
                }
                stack.push((from, to));
            } else if fs::symlink_metadata(&to).is_err() {
                put_back(&from, &to)?;
            }
        }
        sync_dir(&to_dir);
    }
    if !made.is_empty() {
        let streams = folder_streams(copy);
        for (from, to) in made.iter().rev() {
            copy_folder_meta(from, to, &streams)?;
        }
    }
    remove_tree(copy)
}

/// Copies a folder tree to the new folder `dst`, verifying every file by
/// SHA-256 and copying each file whole (see [`copy_file_verified`]). Links and
/// special files are refused (they cannot be recreated faithfully
/// everywhere). After the copy the original is listed again and must still
/// match the copy entry for entry (names, sizes, modified times), or the copy
/// fails with [`is_changed`]. On failure the partial copy is removed.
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
    let mut dirs: Vec<(PathBuf, PathBuf)> = vec![(src.to_path_buf(), dst.to_path_buf())];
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
                dirs.push((from.clone(), to.clone()));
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
    // What the folders themselves carry, deepest first, once their entries
    // are in place (a read-only folder could refuse new entries elsewhere).
    let streams = folder_streams(src);
    for (from, to) in dirs.iter().rev() {
        copy_folder_meta(from, to, &streams)?;
    }
    // A file saved after its own copy was made would otherwise be lost when
    // the original is removed.
    if crate::hash::dir_manifest(src)? != crate::hash::dir_manifest(dst)? {
        return Err(changed_error());
    }
    Ok(())
}

/// The named data streams of every folder in the tree at `root`, keyed by the
/// folder's path (as [`folder_key`] spells it). Windows only; empty elsewhere.
///
/// No safe system call lists the streams of a folder, so this asks the
/// system's own `dir /r` listing, run in the folder with Unicode output and
/// without AutoRun commands, and reads the lines that list streams of the
/// folder itself (`.:name:$DATA`). Paths too long to be a current folder
/// (about 250 characters) are not listed; their folder streams are not kept.
pub(crate) fn folder_streams(root: &Path) -> std::collections::HashMap<String, Vec<String>> {
    let mut out: std::collections::HashMap<String, Vec<String>> = std::collections::HashMap::new();
    #[cfg(windows)]
    {
        use std::process::{Command, Stdio};
        let shown = folder_key(root);
        if shown.len() >= 248 {
            return out;
        }
        let Ok(o) = Command::new("cmd")
            .args(["/u", "/d", "/c", "dir", "/r", "/a", "/-c", "/s"])
            .current_dir(&shown)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
        else {
            return out;
        };
        let units: Vec<u16> = o
            .stdout
            .chunks_exact(2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
            .collect();
        let text = String::from_utf16_lossy(&units);
        let mut current: Option<String> = None;
        for line in text.lines() {
            let line = line.trim_end_matches('\r');
            // A section header names its folder by full path; no entry line
            // can hold one, since names cannot contain `:` or `\`.
            if let Some(pos) = line.find(&shown) {
                current = Some(line[pos..].trim_end().to_string());
                continue;
            }
            let t = line.trim_start();
            let Some((num, rest)) = t.split_once(' ') else {
                continue;
            };
            if num.is_empty() || !num.bytes().all(|b| b.is_ascii_digit()) {
                continue;
            }
            if let Some(name) = rest
                .strip_prefix(".:")
                .and_then(|r| r.strip_suffix(":$DATA"))
            {
                if let (false, Some(c)) = (name.is_empty(), &current) {
                    out.entry(c.clone()).or_default().push(name.to_string());
                }
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = root;
    }
    out
}

/// How [`folder_streams`] names a folder: its path with `\` and without the
/// `\\?\` prefix.
pub(crate) fn folder_key(p: &Path) -> String {
    crate::paths::display_raw(p).replace('/', "\\")
}

/// Copies what a folder carries besides its entries: its named streams (see
/// [`folder_streams`]) and its attributes (hidden, system, read-only) on
/// Windows, its permission bits elsewhere.
pub(crate) fn copy_folder_meta(
    from: &Path,
    to: &Path,
    streams: &std::collections::HashMap<String, Vec<String>>,
) -> io::Result<()> {
    if let Some(names) = streams.get(&folder_key(from)) {
        let at = |dir: &Path, name: &str| {
            let mut s = dir.as_os_str().to_owned();
            s.push(":");
            s.push(name);
            PathBuf::from(s)
        };
        for name in names {
            let mut input = File::open(at(from, name))?;
            let mut out = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(at(to, name))?;
            io::copy(&mut input, &mut out)?;
            out.sync_all()?;
        }
    }
    fs::set_permissions(to, fs::symlink_metadata(from)?.permissions())?;
    sync_dir(to);
    Ok(())
}

/// Removes an empty folder, clearing its read-only attribute first on
/// Windows if that is what stops it.
pub(crate) fn remove_dir_forced(p: &Path) -> io::Result<()> {
    match fs::remove_dir(p) {
        Ok(()) => Ok(()),
        Err(e) => {
            #[cfg(windows)]
            {
                if fs::symlink_metadata(p).is_ok_and(|m| m.is_dir() && m.permissions().readonly()) {
                    set_read_only(p, false)?;
                    return fs::remove_dir(p).inspect_err(|_| {
                        let _ = set_read_only(p, true);
                    });
                }
            }
            Err(e)
        }
    }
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
                if remove_dir_forced(&p).is_err() {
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
    fn restore_from_copy_puts_back_what_was_removed_and_keeps_what_was_not() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("src");
        fs::create_dir_all(src.join("sub")).unwrap();
        fs::write(src.join("a.txt"), "a").unwrap();
        fs::write(src.join("sub/b.txt"), "b").unwrap();
        let copy = d.path().join("copy");
        copy_tree_verified(&src, &copy, &|| {}).unwrap();
        // Half removed, and one file edited by the user meanwhile.
        fs::remove_file(src.join("a.txt")).unwrap();
        fs::write(src.join("sub/b.txt"), "b, edited").unwrap();
        restore_from_copy(&src, &copy, true).unwrap();
        assert_eq!(fs::read_to_string(src.join("a.txt")).unwrap(), "a");
        assert_eq!(
            fs::read_to_string(src.join("sub/b.txt")).unwrap(),
            "b, edited"
        );
        assert!(!copy.exists());
    }

    #[test]
    fn copy_whole_reports_an_original_that_changes_during_the_copy() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("a.txt");
        fs::write(&src, "start").unwrap();
        let dst = d.path().join("b.txt");
        let e = copy_file_verified(&src, &dst, true, &|| {
            let mut f = OpenOptions::new().append(true).open(&src).unwrap();
            f.write_all(b" and more").unwrap();
        })
        .unwrap_err();
        assert!(is_changed(&e), "{e}");
        assert!(!dst.exists());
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
