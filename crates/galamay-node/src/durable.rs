//! Durable file primitives: temporary names, flushing, placing a file without
//! replacing anything, copying with verification and careful removal.

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};

use crate::fault;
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
    fault::at("durable.write", path).and_then(|()| f.write_all(data))?;
    f.sync_all()
}

/// Whether `e` says, on a system that is Windows or not, that another program
/// holds a file for a moment.
fn transient(windows: bool, e: &io::Error) -> bool {
    // Windows: sharing and lock violations, often a virus scanner or indexer
    // looking at a file for a moment.
    windows && matches!(e.raw_os_error(), Some(32 | 33))
}

/// `fs::rename`, retried briefly while another program holds the file.
pub(crate) fn rename_retry(from: &Path, to: &Path) -> io::Result<()> {
    rename_while(cfg!(windows), || Ok(()), || fs::rename(from, to))
}

/// Does `rename`, and again for a moment while another program holds a file it
/// needs. `free` is asked before every try, and its refusal ends them.
pub(crate) fn rename_while(
    windows: bool,
    free: impl Fn() -> io::Result<()>,
    rename: impl Fn() -> io::Result<()>,
) -> io::Result<()> {
    let mut attempt: u64 = 0;
    loop {
        free()?;
        match rename() {
            Ok(()) => return Ok(()),
            Err(e) if attempt < 8 && transient(windows, &e) => {
                attempt += 1;
                thread::sleep(Duration::from_millis(25 * attempt));
            }
            Err(e) => return Err(e),
        }
    }
}

/// Does `rename`, which takes the name `dst`, looking before every try that
/// nothing else has taken it meanwhile: there is nothing there, or only the
/// empty file that holds the name (`reserved`).
///
/// What another program puts there between the last look and the rename itself
/// is still replaced: the standard library has no rename that refuses to, and
/// this crate uses no unsafe code.
fn rename_into(
    windows: bool,
    dst: &Path,
    reserved: bool,
    rename: impl Fn() -> io::Result<()>,
) -> io::Result<()> {
    let free = || match fs::symlink_metadata(dst) {
        Ok(_) if !(reserved && is_placeholder(dst)) => {
            Err(io::Error::from(io::ErrorKind::AlreadyExists))
        }
        _ => Ok(()),
    };
    rename_while(windows, free, rename)
}

/// Whether a rename failed because source and target are on different volumes.
pub(crate) fn is_cross_device(e: &io::Error) -> bool {
    cross_device_on(cfg!(windows), e)
}

/// [`is_cross_device`] on a system that is Windows or not.
fn cross_device_on(windows: bool, e: &io::Error) -> bool {
    if windows {
        e.raw_os_error() == Some(17) // ERROR_NOT_SAME_DEVICE
    } else {
        e.raw_os_error() == Some(18) // EXDEV
    }
}

/// Clears away what [`restore_from_copy`] leaves in `src` when a crash ends it
/// between taking a name and filling it: the empty file at the name and, next to
/// it under a temporary name, what was to fill it. Only where `copy` holds that
/// very content at that name, so nothing is lost with the two.
pub(crate) fn clear_half_put_back(src: &Path, copy: &Path) {
    let mut stack = vec![src.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(list) = fs::read_dir(&dir) else {
            continue;
        };
        let (temps, others): (Vec<PathBuf>, Vec<PathBuf>) = list
            .filter_map(Result::ok)
            .map(|e| e.path())
            .partition(|p| {
                p.file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with(TEMP_PREFIX))
            });
        for p in others {
            if fs::symlink_metadata(&p).is_ok_and(|m| m.is_dir()) {
                stack.push(p);
                continue;
            }
            if !is_placeholder(&p) {
                continue;
            }
            let Ok(whole) = hash_file(&copy.join(below(src, &p))) else {
                continue;
            };
            let holds_it = |t: &&PathBuf| hash_file(t).is_ok_and(|h| h == whole);
            if let Some(temp) = temps.iter().find(holds_it) {
                let _ = remove_file_forced(temp);
                remove_placeholder(&p);
            }
        }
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
/// removed and the error returned; `src` is untouched. What is written into the
/// reservation before a try is not replaced (see [`rename_into`]).
pub(crate) fn place_file_no_clobber(src: &Path, dst: &Path) -> io::Result<()> {
    fault::at("durable.place", dst)
        .and_then(|()| OpenOptions::new().write(true).create_new(true).open(dst))?;
    match rename_into(cfg!(windows), dst, true, || fs::rename(src, dst)) {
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
        // Windows never lets a rename replace a folder, but it does let a
        // folder replace a file, so the name has to be free at every try.
        rename_into(cfg!(windows), dst, false, || fs::rename(src, dst))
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
    let before = fault::at("durable.stat", src).and_then(|()| input.metadata())?;
    let mut out = OpenOptions::new().write(true).create_new(true).open(dst)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; CHUNK];
    loop {
        let n = input.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        fault::at("durable.write", dst).and_then(|()| out.write_all(&buf[..n]))?;
        on_chunk();
    }
    fault::at("durable.sync", dst).and_then(|()| out.sync_all())?;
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
        fault::at("durable.time", dst)
            .and_then(|()| before.modified())
            .and_then(|t| File::open(dst).and_then(|f| f.set_modified(t)))?;
    }
    // Read the copy back (reporting progress), then the original again.
    let mut f = fault::at("durable.open", dst).and_then(|()| File::open(dst))?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; CHUNK];
    loop {
        let n = fault::at("durable.read", dst).and_then(|()| f.read(&mut buf))?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        on_chunk();
    }
    drop(f);
    let copy_hash = hex(&h.finalize());
    let src_hash = hash_file(src)?;
    let after = fault::at("durable.stat", src).and_then(|()| fs::symlink_metadata(src))?;
    if stamp(&after) != stamp(&before) {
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
        File::open(p).and_then(|f| f.sync_all())
    }
}

/// The entries of the folder `dir`, each of which the system may fail to give.
pub(crate) fn entries(dir: &Path) -> io::Result<impl Iterator<Item = io::Result<fs::DirEntry>>> {
    let at = dir.to_path_buf();
    fs::read_dir(dir).map(|all| all.map(move |e| fault::at("durable.entry", &at).and(e)))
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
            let meta = fault::at("durable.stat", &p)
                .and_then(|()| fs::symlink_metadata(&p))
                .map_err(|e| (p.clone(), e))?;
            // A link is not a folder by its own metadata.
            if meta.is_dir() {
                for entry in entries(&p).map_err(|e| (p.clone(), e))? {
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

/// What a verified copy holds, by path below it: a folder, or a file with its
/// SHA-256.
pub(crate) type Made = HashMap<PathBuf, Option<String>>;

fn below(root: &Path, p: &Path) -> PathBuf {
    p.strip_prefix(root).unwrap_or(p).to_path_buf()
}

/// Whether `copy` holds just what was `made`: nothing changed, added, removed
/// or replaced by a link.
pub(crate) fn untouched(copy: &Path, made: &Made) -> bool {
    let mut seen = 0;
    let mut stack = vec![copy.to_path_buf()];
    while let Some(p) = stack.pop() {
        if !as_made(made, &below(copy, &p), &p) {
            return false;
        }
        seen += 1;
        if let Ok(entries) = fs::read_dir(&p) {
            stack.extend(entries.filter_map(Result::ok).map(|e| e.path()));
        }
    }
    seen == made.len()
}

/// Whether `p` is what was `made` at `rel`.
fn as_made(made: &Made, rel: &Path, p: &Path) -> bool {
    let Ok(m) = fs::symlink_metadata(p) else {
        return false;
    };
    match made.get(rel) {
        Some(Some(hash)) => m.is_file() && hash_file(p).is_ok_and(|h| h == *hash),
        Some(None) => m.is_dir(),
        None => false,
    }
}

/// Puts back what was already removed from `src` when a cross-volume move
/// could not remove all of it: it is copied from the verified `copy`, only
/// what was `made` there, and nothing at `src` is replaced. Fails when a link
/// took a place; the copy is not changed.
pub(crate) fn restore_from_copy(
    src: &Path,
    copy: &Path,
    is_dir: bool,
    made: &Made,
) -> io::Result<()> {
    let put_back = |from: &Path, to: &Path| -> io::Result<()> {
        // Only what is missing is put back, so never the top of a drive.
        let parent = to.parent().unwrap_or(to);
        let temp = temp_in(parent);
        copy_file_verified(from, &temp, true, &|| {})?;
        if let Err(e) = place_file_no_clobber(&temp, to) {
            let _ = remove_file_forced(&temp);
            return Err(e);
        }
        sync_dir(parent);
        Ok(())
    };
    // Whether something is at `p`. A link there leads elsewhere, maybe into
    // the copy itself.
    let there = |p: &Path| match fs::symlink_metadata(p) {
        Ok(m) if m.file_type().is_symlink() => Err(io::Error::other("a link took its place")),
        Ok(_) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    };
    if !is_dir {
        if !there(src)? {
            put_back(copy, src)?;
        }
        return Ok(());
    }
    // Folders recreated here get back their attributes from the copy, once
    // their entries are in place.
    let mut dirs: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut stack: Vec<(PathBuf, PathBuf)> = vec![(copy.to_path_buf(), src.to_path_buf())];
    while let Some((from_dir, to_dir)) = stack.pop() {
        if !there(&to_dir)? {
            fs::create_dir(&to_dir)?;
            dirs.push((from_dir.clone(), to_dir.clone()));
        }
        for entry in entries(&from_dir)? {
            let entry = entry?;
            let from = entry.path();
            let to = to_dir.join(entry.file_name());
            // What came into the copy since stays there.
            match made.get(&below(copy, &from)) {
                Some(None) => stack.push((from, to)),
                Some(Some(_)) if !there(&to)? => put_back(&from, &to)?,
                _ => {}
            }
        }
        sync_dir(&to_dir);
    }
    for (from, to) in dirs.iter().rev() {
        copy_folder_meta(from, to)?;
    }
    Ok(())
}

/// Removes from `copy` what is still as it was `made`. Returns the first
/// thing that stays.
pub(crate) fn take_away(copy: &Path, made: &Made) -> io::Result<Option<PathBuf>> {
    let kept = remove_tree_if(copy, &|rel, p, _| as_made(made, rel, p))?;
    Ok(kept.into_iter().next())
}

/// Copies a folder tree to the new folder `dst`, verifying every file by
/// SHA-256 and copying each file whole (see [`copy_file_verified`]). Links and
/// special files are refused (they cannot be recreated faithfully
/// everywhere). After the copy the original is listed again and must still
/// match the copy entry for entry (names, sizes, modified times), or the copy
/// fails with [`is_changed`]. On failure the partial copy is removed. Returns
/// what the copy holds.
pub(crate) fn copy_tree_verified(src: &Path, dst: &Path, on_chunk: &dyn Fn()) -> io::Result<Made> {
    let result = copy_tree_inner(src, dst, on_chunk);
    if result.is_err() {
        let _ = remove_tree(dst);
    }
    result
}

fn copy_tree_inner(src: &Path, dst: &Path, on_chunk: &dyn Fn()) -> io::Result<Made> {
    fs::create_dir(dst)?;
    let mut made = Made::from([(PathBuf::new(), None)]);
    let mut read_only: Vec<PathBuf> = Vec::new();
    let mut dirs: Vec<(PathBuf, PathBuf)> = vec![(src.to_path_buf(), dst.to_path_buf())];
    let mut stack: Vec<(PathBuf, PathBuf)> = vec![(src.to_path_buf(), dst.to_path_buf())];
    while let Some((from_dir, to_dir)) = stack.pop() {
        for entry in entries(&from_dir)? {
            let entry = entry?;
            let from = entry.path();
            let to = to_dir.join(entry.file_name());
            let meta =
                fault::at("durable.stat", &from).and_then(|()| fs::symlink_metadata(&from))?;
            let ft = meta.file_type();
            if ft.is_symlink() {
                return Err(io::Error::other(format!(
                    "the folder contains a link ({}), which Galamay cannot carry to another drive",
                    crate::paths::display(&from)
                )));
            } else if ft.is_dir() {
                fs::create_dir(&to)?;
                made.insert(below(dst, &to), None);
                dirs.push((from.clone(), to.clone()));
                stack.push((from, to));
            } else if ft.is_file() {
                let hash = copy_file_verified(&from, &to, true, on_chunk)?;
                made.insert(below(dst, &to), Some(hash));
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
    for (from, to) in dirs.iter().rev() {
        copy_folder_meta(from, to)?;
    }
    // A file saved after its own copy was made would otherwise be lost when
    // the original is removed.
    if crate::hash::dir_manifest(src)? != crate::hash::dir_manifest(dst)? {
        return Err(changed_error());
    }
    Ok(made)
}

/// Copies what a folder carries besides its entries: its attributes (hidden,
/// system, read-only) on Windows, its permission bits elsewhere. Named
/// streams of the folder itself are not copied: no safe system call lists
/// them (a known limit, section 7).
pub(crate) fn copy_folder_meta(from: &Path, to: &Path) -> io::Result<()> {
    fault::at("durable.meta", to)
        .and_then(|()| fs::symlink_metadata(from))
        .and_then(|m| fs::set_permissions(to, m.permissions()))?;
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
    fault::at("durable.readonly", p).and_then(|()| fs::set_permissions(p, perms))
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
    remove_tree_if(root, &|_, _, _| true).map(|_| ())
}

/// Removes a file or folder that was copied to `copy`: only what is there
/// too, the same and not through a link. Returns what was kept.
pub(crate) fn remove_same(src: &Path, copy: &Path) -> io::Result<Vec<PathBuf>> {
    remove_tree_if(src, &|rel, p, m| same_at(copy, rel, p, m))
}

/// Whether `p` with the metadata `m` is at `rel` below `root`, too: a folder,
/// or a file with the same content. Never for a link on either side.
pub(crate) fn same_at(root: &Path, rel: &Path, p: &Path, m: &fs::Metadata) -> bool {
    let twin = if rel.as_os_str().is_empty() {
        root.to_path_buf()
    } else {
        root.join(rel)
    };
    let Ok(t) = fs::symlink_metadata(&twin) else {
        return false;
    };
    if m.is_dir() || t.is_dir() {
        return m.is_dir() && t.is_dir();
    }
    m.is_file()
        && t.is_file()
        && matches!((hash_file(p), hash_file(&twin)), (Ok(a), Ok(b)) if a == b)
}

/// Removes the tree at `root` bottom-up: each entry only if `may` says so,
/// given its path below `root`, its path and its metadata. What is in a
/// folder that may not go is not looked at. Links are removed as links,
/// never followed. Returns what was kept.
pub(crate) fn remove_tree_if(
    root: &Path,
    may: &dyn Fn(&Path, &Path, &fs::Metadata) -> bool,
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
        if !visited && !may(&below(root, &p), &p, &meta) {
            kept.push(p);
            continue;
        }
        let ft = meta.file_type();
        let gone = if ft.is_symlink() {
            // Directory links and junctions are removed with remove_dir on
            // Windows.
            fs::remove_file(&p).or_else(|_| fs::remove_dir(&p)).is_ok()
        } else if !ft.is_dir() {
            remove_file_forced(&p).is_ok()
        } else if visited {
            remove_dir_forced(&p).is_ok()
        } else {
            stack.push((p.clone(), true));
            for entry in entries(&p)? {
                stack.push((entry?.path(), false));
            }
            continue;
        };
        if !gone {
            kept.push(p);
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
        let kept = remove_same(&src, &dst).unwrap();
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
        let made = copy_tree_verified(&src, &copy, &|| {}).unwrap();
        assert!(untouched(&copy, &made));
        // Half removed, and one file edited by the user meanwhile.
        fs::remove_file(src.join("a.txt")).unwrap();
        fs::write(src.join("sub/b.txt"), "b, edited").unwrap();
        restore_from_copy(&src, &copy, true, &made).unwrap();
        assert_eq!(take_away(&copy, &made).unwrap(), None);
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
    fn remove_same_keeps_files_that_differ() {
        let d = tempfile::tempdir().unwrap();
        let a = d.path().join("a");
        let b = d.path().join("b");
        fs::create_dir_all(&a).unwrap();
        fs::create_dir_all(&b).unwrap();
        fs::write(a.join("same"), b"1").unwrap();
        fs::write(b.join("same"), b"1").unwrap();
        fs::write(a.join("diff"), b"mine").unwrap();
        fs::write(b.join("diff"), b"other").unwrap();
        let kept = remove_same(&a, &b).unwrap();
        assert!(kept.iter().any(|p| p.ends_with("diff")));
        assert!(!a.join("same").exists());
        assert_eq!(fs::read(a.join("diff")).unwrap(), b"mine");
    }
}

#[cfg(test)]
mod failure_tests {
    use super::*;

    fn tree(d: &Path) -> PathBuf {
        let src = d.join("src");
        fs::create_dir_all(src.join("sub")).unwrap();
        fs::write(src.join("sub/f.txt"), b"content").unwrap();
        fs::write(src.join("g.txt"), b"other").unwrap();
        src
    }

    #[test]
    fn a_file_saved_while_it_is_copied_fails_the_copy_and_leaves_no_copy() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("src");
        let dst = d.path().join("dst");
        for whole in [true, false] {
            fs::write(&src, b"first").unwrap();
            let again = src.clone();
            let e = copy_file_verified(&src, &dst, whole, &move || {
                fs::write(&again, b"saved meanwhile").unwrap();
            })
            .unwrap_err();
            assert!(is_changed(&e), "{e}");
            assert!(e.to_string().contains("changed while it was being copied"));
            assert!(!dst.exists());
        }
    }

    #[test]
    fn a_whole_copy_takes_only_a_file_and_never_replaces_one() {
        let d = tempfile::tempdir().unwrap();
        let folder = d.path().join("folder");
        fs::create_dir(&folder).unwrap();
        let e = copy_file_verified(&folder, &d.path().join("a"), true, &|| {}).unwrap_err();
        assert!(e.to_string().contains("not a regular file"), "{e}");
        let src = d.path().join("src");
        let dst = d.path().join("dst");
        fs::write(&src, b"new").unwrap();
        fs::write(&dst, b"user work").unwrap();
        let e = copy_whole(&src, &dst, &|| {}).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&dst).unwrap(), b"user work");
    }

    #[test]
    fn a_folder_that_changes_while_it_is_copied_is_not_copied() {
        let d = tempfile::tempdir().unwrap();
        let src = tree(d.path());
        let dst = d.path().join("dst");
        let late = src.join("late.txt");
        let e = copy_tree_verified(&src, &dst, &move || {
            fs::write(&late, b"new file").unwrap();
        })
        .unwrap_err();
        assert!(is_changed(&e), "{e}");
        assert!(!dst.exists());
        remove_temp(&src);
        assert!(!src.exists());
        remove_temp(&src);
    }

    #[test]
    fn a_single_file_that_is_still_at_the_source_only_loses_its_copy() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("src");
        let copy = d.path().join("copy");
        fs::write(&src, b"kept").unwrap();
        let hash = copy_file_verified(&src, &copy, true, &|| {}).unwrap();
        let made = Made::from([(PathBuf::new(), Some(hash))]);
        restore_from_copy(&src, &copy, false, &made).unwrap();
        assert_eq!(take_away(&copy, &made).unwrap(), None);
        assert_eq!(fs::read(&src).unwrap(), b"kept");
        assert!(!copy.exists());
        // Gone from the source, it comes back from the copy.
        fs::rename(&src, &copy).unwrap();
        restore_from_copy(&src, &copy, false, &made).unwrap();
        assert_eq!(take_away(&copy, &made).unwrap(), None);
        assert_eq!(fs::read(&src).unwrap(), b"kept");
        assert!(!copy.exists());
    }

    #[test]
    fn a_copy_that_was_worked_in_is_known_and_what_is_new_there_stays() {
        let d = tempfile::tempdir().unwrap();
        let src = tree(d.path());
        let copy = d.path().join("copy");
        let made = copy_tree_verified(&src, &copy, &|| {}).unwrap();
        // The size and the time of a file say nothing of its content.
        let file = copy.join("g.txt");
        let (old, time) = (
            fs::read(&file).unwrap(),
            fs::metadata(&file).unwrap().modified().unwrap(),
        );
        let edited: Vec<u8> = old.iter().map(|b| b ^ 1).collect();
        fs::write(&file, &edited).unwrap();
        let f = OpenOptions::new().write(true).open(&file).unwrap();
        f.set_modified(time).unwrap();
        drop(f);
        assert!(!untouched(&copy, &made));
        fs::write(&file, &old).unwrap();
        assert!(untouched(&copy, &made));
        fs::write(copy.join("mine.txt"), "new").unwrap();
        assert!(!untouched(&copy, &made));
        fs::remove_file(src.join("g.txt")).unwrap();
        restore_from_copy(&src, &copy, true, &made).unwrap();
        assert!(src.join("g.txt").exists() && !src.join("mine.txt").exists());
        let left = take_away(&copy, &made).unwrap();
        assert_eq!(left, Some(copy.join("mine.txt")));
        assert!(!copy.join("g.txt").exists());
        // Something that is gone from it is a change, too.
        assert!(!untouched(&copy, &made));
    }

    #[test]
    fn what_differs_from_its_twin_is_kept_with_its_folders() {
        let d = tempfile::tempdir().unwrap();
        let src = tree(d.path());
        let twin = d.path().join("twin");
        copy_tree_verified(&src, &twin, &|| {}).unwrap();
        fs::write(src.join("sub/f.txt"), b"edited since").unwrap();
        let mut kept = remove_same(&src, &twin).unwrap();
        kept.sort();
        assert_eq!(kept, [src.clone(), src.join("sub"), src.join("sub/f.txt")]);
        assert_eq!(fs::read(src.join("sub/f.txt")).unwrap(), b"edited since");
        assert!(!src.join("g.txt").exists());
        remove_tree(&d.path().join("never there")).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn a_read_only_folder_or_file_is_removed_or_stays_as_it_was() {
        let d = tempfile::tempdir().unwrap();
        let folder = d.path().join("ro");
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("f"), b"x").unwrap();
        set_read_only(&folder.join("f"), true).unwrap();
        set_read_only(&folder.join("f"), true).unwrap();
        flush_file(&folder.join("f")).unwrap();
        assert!(
            fs::metadata(folder.join("f"))
                .unwrap()
                .permissions()
                .readonly()
        );
        set_read_only(&folder, true).unwrap();
        // Not empty: refused, and it stays read-only.
        assert!(remove_dir_forced(&folder).is_err());
        assert!(fs::metadata(&folder).unwrap().permissions().readonly());
        remove_file_forced(&folder.join("f")).unwrap();
        remove_dir_forced(&folder).unwrap();
        assert!(!folder.exists());
        assert!(remove_dir_forced(&folder).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn a_file_another_program_holds_is_named_and_nothing_is_removed() {
        use std::os::windows::fs::OpenOptionsExt;
        let d = tempfile::tempdir().unwrap();
        let src = tree(d.path());
        let held = OpenOptions::new()
            .read(true)
            .share_mode(0x1)
            .open(src.join("sub/f.txt"))
            .unwrap();
        let (which, _) = check_removable(&src).unwrap_err();
        assert!(which.ends_with("f.txt"), "{which:?}");
        let kept = remove_tree_if(&src, &|_, _, _| true).unwrap();
        assert!(kept.iter().any(|p| p.ends_with("f.txt")), "{kept:?}");
        // The rename is tried a few times and then given up.
        assert!(rename_retry(&src.join("sub/f.txt"), &d.path().join("moved")).is_err());
        let e = place_file_no_clobber(&src.join("sub/f.txt"), &d.path().join("moved"));
        assert!(e.is_err());
        assert!(
            !d.path().join("moved").exists(),
            "no empty reservation stays"
        );
        drop(held);
        check_removable(&src).unwrap();
    }
}

/// What can go wrong between the steps of a copy or a removal: another
/// program locks, holds, changes or takes away what is being worked on.
#[cfg(test)]
#[cfg(windows)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod last_tests {
    use super::*;
    use std::cell::RefCell;
    use std::os::windows::fs::OpenOptionsExt;

    fn lock(p: &Path) -> File {
        let f = OpenOptions::new().read(true).write(true).open(p).unwrap();
        f.lock().unwrap();
        f
    }

    /// Holds a folder so that it can be opened to be deleted, but not listed.
    fn hold(dir: &Path) -> File {
        OpenOptions::new()
            .read(true)
            .share_mode(0x4)
            .custom_flags(0x0200_0000)
            .open(dir)
            .unwrap()
    }

    #[test]
    fn a_folder_that_cannot_be_flushed_is_passed_over() {
        let d = tempfile::tempdir().unwrap();
        sync_dir(&d.path().join("gone"));
        sync_parent(Path::new(""));
    }

    #[test]
    fn a_copy_of_a_file_that_cannot_be_read_or_is_disturbed_is_not_left() {
        let d = tempfile::tempdir().unwrap();
        let (src, dst) = (d.path().join("src"), d.path().join("dst"));
        fs::write(&src, "content").unwrap();
        let left = |r: io::Result<String>| {
            let e = r.unwrap_err();
            assert!(fs::symlink_metadata(&dst).is_err(), "{e}");
            e.to_string()
        };

        let held = lock(&src);
        left(copy_file_verified(&src, &dst, false, &|| {}));
        drop(held);

        // The copy is locked before it is read back.
        let held = RefCell::new(None);
        left(copy_file_verified(&src, &dst, false, &|| {
            *held.borrow_mut() = Some(lock(&dst));
        }));
        drop(held.take());
        let _ = fs::remove_file(&dst);

        let said = left(copy_file_verified(&src, &dst, false, &|| {
            fs::write(&dst, "CONTENT").unwrap();
        }));
        assert!(said.contains("did not match"), "{said}");

        left(copy_file_verified(&src, &dst, false, &|| {
            fs::remove_file(&src).unwrap();
        }));
    }

    #[test]
    fn a_whole_copy_that_is_disturbed_is_not_taken_as_good() {
        let d = tempfile::tempdir().unwrap();
        let (src, dst) = (d.path().join("src"), d.path().join("dst"));
        let start = || {
            fs::write(&src, "content").unwrap();
            let _ = fs::remove_file(&dst);
        };

        start();
        let held = RefCell::new(None);
        copy_file_verified(&src, &dst, true, &|| {
            *held.borrow_mut() = Some(lock(&src));
        })
        .unwrap_err();
        drop(held.take());

        // The original changes and keeps its size and time.
        start();
        let said = copy_file_verified(&src, &dst, true, &|| {
            let when = fs::metadata(&src).unwrap().modified().unwrap();
            fs::write(&src, "CONTENT").unwrap();
            let f = OpenOptions::new().write(true).open(&src).unwrap();
            f.set_modified(when).unwrap();
        })
        .unwrap_err()
        .to_string();
        assert!(said.contains("did not match"), "{said}");

        // Another program lets the copy be read only, so it cannot be flushed.
        start();
        let held = RefCell::new(None);
        copy_file_verified(&src, &dst, true, &|| {
            *held.borrow_mut() = Some(
                OpenOptions::new()
                    .read(true)
                    .share_mode(0x1)
                    .open(&dst)
                    .unwrap(),
            );
        })
        .unwrap_err();
        drop(held.take());

        flush_file(&d.path().join("gone")).unwrap_err();
        set_read_only(&d.path().join("gone"), true).unwrap_err();
    }

    #[test]
    fn a_folder_that_cannot_be_listed_is_neither_checked_nor_removed() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("root");
        fs::create_dir_all(root.join("sub")).unwrap();
        fs::write(root.join("sub/f"), "x").unwrap();
        let held = hold(&root.join("sub"));
        let (at, _) = check_removable(&root).unwrap_err();
        assert_eq!(at, root.join("sub"));
        remove_tree(&root).unwrap_err();
        take_away(
            &root,
            &Made::from([(PathBuf::new(), None), ("sub".into(), None)]),
        )
        .unwrap_err();
        drop(held);
        assert!(root.join("sub/f").exists());
        remove_tree(&d.path().join("a?b")).unwrap_err();
    }

    #[test]
    fn what_cannot_be_put_back_is_an_error_and_the_copy_stays() {
        let d = tempfile::tempdir().unwrap();
        let copy = d.path().join("copy");
        fs::create_dir(&copy).unwrap();
        fs::write(copy.join("f"), "x").unwrap();
        let made = Made::from([
            (PathBuf::new(), None),
            ("f".into(), Some(hash_file(&copy.join("f")).unwrap())),
        ]);
        let src = d.path().join("src");
        assert!(untouched(&copy, &made));

        // A name the system does not take.
        restore_from_copy(&d.path().join("a?b"), &copy, true, &made).unwrap_err();
        restore_from_copy(&d.path().join("a?b"), &copy.join("f"), false, &made).unwrap_err();
        // A folder whose parent is gone, and a copy that is gone.
        restore_from_copy(&d.path().join("no/src"), &copy, true, &made).unwrap_err();
        restore_from_copy(&src, &d.path().join("gone"), true, &made).unwrap_err();
        let held = lock(&copy.join("f"));
        restore_from_copy(&src, &copy, true, &made).unwrap_err();
        restore_from_copy(&d.path().join("one"), &copy.join("f"), false, &made).unwrap_err();
        drop(held);
        assert!(!src.join("f").exists());
        assert!(!d.path().join("one").exists());
        assert_eq!(fs::read_to_string(copy.join("f")).unwrap(), "x");

        fs::write(copy.join("f"), "other").unwrap();
        assert!(!untouched(&copy, &made));
        copy_folder_meta(&d.path().join("gone"), &copy).unwrap_err();
    }

    /// A tree with a folder that is done first, a folder with a file and, at
    /// the top, a read-only file and a folder whose copy comes later.
    fn tree(d: &Path) -> PathBuf {
        let src = d.join("src");
        fs::create_dir_all(src.join("b")).unwrap();
        fs::create_dir_all(src.join("c")).unwrap();
        fs::write(src.join("a"), "read only").unwrap();
        set_read_only(&src.join("a"), true).unwrap();
        fs::write(src.join("b/file"), "in b").unwrap();
        src
    }

    type Act = fn(&Path, &Path);

    fn gone(p: &Path) {
        let _ = set_read_only(p, false);
        fs::remove_file(p).unwrap();
    }

    /// Copies the tree and does `act` once, at the file `name` of its copy.
    fn disturbed(d: &Path, content: &str, act: &dyn Fn(&Path, &Path)) {
        let src = tree(d);
        let dst = d.join("dst");
        let done = RefCell::new(false);
        let result = copy_tree_verified(&src, &dst, &|| {
            let in_b = dst.join("b/file").exists();
            let wanted = if content == "a" { !in_b } else { in_b };
            if wanted && !done.replace(true) {
                act(&src, &dst);
            }
        });
        assert!(result.is_err(), "{result:?}");
    }

    #[test]
    fn a_folder_copy_that_is_disturbed_is_not_left() {
        let cases: [(&str, Act); 3] = [
            // A file takes the place of a folder still to be made.
            ("a", |_, dst| fs::write(dst.join("b"), "x").unwrap()),
            // The copy of the read-only file is taken away.
            ("b", |_, dst| gone(&dst.join("a"))),
            // A folder already copied leaves the original.
            ("b", |src, _| fs::remove_dir(src.join("c")).unwrap()),
        ];
        for (at, act) in cases {
            let d = tempfile::tempdir().unwrap();
            disturbed(d.path(), at, &act);
            assert!(!d.path().join("dst").exists(), "{at}");
        }
        for side in ["src", "dst"] {
            let d = tempfile::tempdir().unwrap();
            let held = RefCell::new(None);
            let src = tree(d.path());
            let dst = d.path().join("dst");
            let result = copy_tree_verified(&src, &dst, &|| {
                if dst.join("b/file").exists() {
                    let c = d.path().join(side).join("c");
                    held.borrow_mut().get_or_insert_with(|| hold(&c));
                }
            });
            assert!(result.is_err(), "{side}");
        }
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("file"), "x").unwrap();
        let out = d.path().join("out");
        copy_tree_verified(&d.path().join("file"), &out, &|| {}).unwrap_err();
        fs::create_dir(&out).unwrap();
        copy_tree_verified(&tree(d.path()), &out, &|| {}).unwrap_err();
    }
}

/// What the system can refuse in the middle of a copy, a removal or a restore.
/// The refusals are asked for here; what matters is what is left on the disk.
#[cfg(test)]
mod refusal_tests {
    use super::*;
    use std::io::ErrorKind::StorageFull;

    fn refused<T: std::fmt::Debug>(r: io::Result<T>, point: &str) {
        let e = r.unwrap_err();
        assert_eq!(e.kind(), StorageFull, "{e}");
        assert_eq!(e.to_string(), format!("{point} failed (test)"));
    }

    /// A folder with a file and a folder with a file.
    fn tree(d: &Path) -> PathBuf {
        let src = d.join("src");
        fs::create_dir_all(src.join("sub")).unwrap();
        fs::write(src.join("a"), "a").unwrap();
        fs::write(src.join("sub").join("b"), "b").unwrap();
        src
    }

    #[test]
    fn a_folder_that_is_gone_is_neither_flushed_nor_placed() {
        let d = tempfile::tempdir().unwrap();
        let (gone, to) = (d.path().join("gone"), d.path().join("to"));
        sync_dir(&gone);
        let e = place_dir_no_clobber(&gone, &to).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::NotFound, "{e}");
        // The name taken for it is free again.
        assert!(fs::symlink_metadata(&to).is_err());
    }

    /// Windows copies the time with the content.
    #[cfg(not(windows))]
    #[test]
    fn a_copy_that_cannot_get_the_time_of_the_file_is_not_kept() {
        let d = tempfile::tempdir().unwrap();
        let src = tree(d.path()).join("a");
        let dst = d.path().join("copy");
        let _no = fault::arm("durable.time", d.path(), 0, StorageFull);
        refused(copy_file_verified(&src, &dst, true, &|| ()), "durable.time");
        assert!(!dst.exists());
        assert_eq!(fs::read(&src).unwrap(), b"a");
    }

    #[test]
    fn a_new_file_that_cannot_be_written_is_an_error() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("f");
        let _full = fault::arm("durable.write", d.path(), 0, StorageFull);
        refused(write_new(&p, b"x"), "durable.write");
        assert_eq!(fs::read(&p).unwrap(), b"");
    }

    #[test]
    fn a_copy_the_system_refuses_at_any_step_leaves_no_copy() {
        for (whole, point) in [
            (false, "durable.stat"),
            (false, "durable.write"),
            (false, "durable.sync"),
            (true, "durable.open"),
            (true, "durable.read"),
            (true, "durable.stat"),
        ] {
            let d = tempfile::tempdir().unwrap();
            let (src, dst) = (d.path().join("src"), d.path().join("dst"));
            fs::write(&src, "content").unwrap();
            let _no = fault::arm(point, d.path(), 0, StorageFull);
            refused(copy_file_verified(&src, &dst, whole, &|| {}), point);
            assert!(!dst.exists(), "{whole} {point}");
            assert_eq!(fs::read_to_string(&src).unwrap(), "content");
        }
    }

    #[test]
    fn a_folder_copy_the_system_refuses_at_any_step_leaves_no_copy() {
        for point in ["durable.entry", "durable.stat", "durable.meta"] {
            let d = tempfile::tempdir().unwrap();
            let src = tree(d.path());
            let dst = d.path().join("dst");
            // The first folder or file asked about under each root.
            let at = if point == "durable.meta" { &dst } else { &src };
            let _no = fault::arm(point, at, 0, StorageFull);
            refused(copy_tree_verified(&src, &dst, &|| {}), point);
            assert!(!dst.exists(), "{point}");
            assert_eq!(fs::read_to_string(src.join("sub").join("b")).unwrap(), "b");
        }
    }

    #[test]
    fn a_removal_that_cannot_look_at_a_folder_stops() {
        let d = tempfile::tempdir().unwrap();
        let src = tree(d.path());
        {
            let _no = fault::arm("durable.entry", &src, 0, StorageFull);
            refused(remove_tree(&src), "durable.entry");
        }
        assert!(src.join("a").exists() && src.join("sub").join("b").exists());
        // The check before a removal reports which entry it could not see.
        #[cfg(windows)]
        for point in ["durable.stat", "durable.entry"] {
            let _no = fault::arm(point, &src, 0, StorageFull);
            let (which, e) = check_removable(&src).unwrap_err();
            assert_eq!(which, src);
            refused::<()>(Err(e), point);
        }
        check_removable(&src).unwrap();
    }

    #[test]
    fn what_cannot_be_put_back_is_an_error_and_leaves_no_temporary() {
        for is_dir in [false, true] {
            let d = tempfile::tempdir().unwrap();
            let src = tree(d.path());
            let copy = d.path().join("copy");
            let (from, made) = if is_dir {
                (
                    src.clone(),
                    copy_tree_verified(&src, &copy, &|| {}).unwrap(),
                )
            } else {
                let from = src.join("a");
                let hash = copy_file_verified(&from, &copy, true, &|| {}).unwrap();
                (from, Made::from([(PathBuf::new(), Some(hash))]))
            };
            fs::remove_file(src.join("a")).unwrap();
            for point in ["durable.place", "durable.entry", "durable.meta"] {
                if !is_dir && point != "durable.place" {
                    continue;
                }
                if point == "durable.meta" {
                    fs::remove_file(src.join("sub").join("b")).unwrap();
                    fs::remove_dir(src.join("sub")).unwrap();
                }
                let at = if point == "durable.entry" {
                    &copy
                } else {
                    d.path()
                };
                let _no = fault::arm(point, at, 0, StorageFull);
                // A file that is put back first names the step it fails at.
                let e = restore_from_copy(&from, &copy, is_dir, &made).unwrap_err();
                assert_eq!(e.to_string(), format!("{point} failed (test)"));
                let stray: Vec<_> = fs::read_dir(&src)
                    .unwrap()
                    .map(|e| e.unwrap().file_name())
                    .filter(|n| n.to_string_lossy().starts_with(TEMP_PREFIX))
                    .collect();
                assert!(stray.is_empty(), "{stray:?}");
            }
            // Without the refusal it is put back.
            restore_from_copy(&from, &copy, is_dir, &made).unwrap();
            assert_eq!(fs::read_to_string(src.join("a")).unwrap(), "a");
        }
    }

    #[test]
    fn a_read_only_file_or_folder_whose_flag_cannot_be_changed_stays() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("f");
        fs::write(&file, "x").unwrap();
        set_read_only(&file, true).unwrap();
        let folder = d.path().join("ro");
        fs::create_dir(&folder).unwrap();
        set_read_only(&folder, true).unwrap();
        {
            let _no = fault::arm("durable.readonly", d.path(), 0, StorageFull);
            refused(set_read_only(&file, false), "durable.readonly");
            #[cfg(windows)]
            {
                refused(flush_file(&file), "durable.readonly");
                refused(remove_file_forced(&file), "durable.readonly");
                refused(remove_dir_forced(&folder), "durable.readonly");
            }
        }
        // The flag that was taken off to flush cannot be put back.
        #[cfg(windows)]
        {
            let _no = fault::arm("durable.readonly", &file, 1, StorageFull);
            refused(flush_file(&file), "durable.readonly");
            set_read_only(&file, true).ok();
        }
        assert!(file.exists() && folder.exists());
        set_read_only(&file, false).unwrap();
        set_read_only(&folder, false).unwrap();
        remove_file_forced(&file).unwrap();
        remove_dir_forced(&folder).unwrap();
    }

    #[test]
    fn a_folder_that_is_not_empty_is_not_removed() {
        let d = tempfile::tempdir().unwrap();
        let src = tree(d.path());
        assert!(remove_dir_forced(&src).is_err());
        assert!(src.join("a").exists());
        assert!(!is_placeholder(&src), "a folder is no reservation");
        assert!(
            !is_placeholder(&src.join("a")),
            "neither is a file with text"
        );
        remove_placeholder(&src.join("a"));
        assert!(src.join("a").exists());
    }

    #[test]
    fn only_a_folder_or_the_same_bytes_count_as_the_same() {
        let d = tempfile::tempdir().unwrap();
        let src = tree(d.path());
        let made = Made::from([(PathBuf::from("a"), Some("0".repeat(64)))]);
        // Gone, of another kind, or with other bytes: not as it was made.
        for p in [d.path().join("none"), src.clone(), src.join("a")] {
            assert!(!as_made(&made, Path::new("a"), &p), "{}", p.display());
        }
        let link = d.path().join("link");
        crate::test_link::dir_link(&link, &src);
        let meta = |p: &Path| fs::symlink_metadata(p).unwrap();
        // A link is never the same as anything, on either side.
        assert!(!same_at(d.path(), Path::new("link"), &link, &meta(&link)));
        let file = src.join("a");
        assert!(!same_at(d.path(), Path::new("link"), &file, &meta(&file)));
        assert!(same_at(&src, Path::new("a"), &file, &meta(&file)));
    }

    #[test]
    fn a_move_to_another_volume_is_known_by_each_systems_number() {
        let e = io::Error::from_raw_os_error;
        assert!(cross_device_on(true, &e(17)));
        assert!(!cross_device_on(true, &e(18)));
        assert!(cross_device_on(false, &e(18)));
        assert!(!cross_device_on(false, &e(17)));
    }

    /// A socket is neither a file, a folder nor a link.
    #[cfg(unix)]
    #[test]
    fn a_folder_with_a_special_file_is_not_copied() {
        let d = tempfile::tempdir().unwrap();
        let src = tree(d.path());
        let _socket = std::os::unix::net::UnixListener::bind(src.join("s")).unwrap();
        let dst = d.path().join("dst");
        let e = copy_tree_verified(&src, &dst, &|| {}).unwrap_err();
        assert!(e.to_string().contains("a special file"), "{e}");
        assert!(!dst.exists());
    }

    #[test]
    fn what_cannot_be_put_back_stops_the_restore_and_what_is_not_removable_stays() {
        let d = tempfile::tempdir().unwrap();
        let (src, copy) = (d.path().join("src"), d.path().join("copy"));
        fs::create_dir(&copy).unwrap();
        fs::write(copy.join("a"), "a").unwrap();
        let made = copy_tree_verified(&copy, &src, &|| {}).unwrap();
        fs::remove_file(src.join("a")).unwrap();
        {
            let _no = fault::arm("durable.place", &src, 0, StorageFull);
            refused(restore_from_copy(&src, &copy, true, &made), "durable.place");
        }
        assert!(!src.join("a").exists() && copy.join("a").exists());
        // A file is no folder to remove, and a folder no file.
        assert!(remove_dir_forced(&copy.join("a")).is_err());
        assert!(remove_file_forced(&src).is_err());
        assert!(src.is_dir() && copy.join("a").exists());
    }

    #[test]
    fn a_link_where_a_removed_file_was_stops_the_restore() {
        let d = tempfile::tempdir().unwrap();
        let (src, copy) = (d.path().join("src"), d.path().join("copy"));
        fs::create_dir(&copy).unwrap();
        fs::write(copy.join("a"), "a").unwrap();
        let made = copy_tree_verified(&copy, &src, &|| {}).unwrap();
        fs::remove_file(src.join("a")).unwrap();
        let elsewhere = d.path().join("elsewhere");
        fs::create_dir(&elsewhere).unwrap();
        crate::test_link::dir_link(&src.join("a"), &elsewhere);
        let why = restore_from_copy(&src, &copy, true, &made).unwrap_err();
        assert!(why.to_string().contains("a link took its place"), "{why}");
        assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 0);
        assert!(copy.join("a").exists());
    }

    /// The numbers that say "held" on Windows mean something else elsewhere,
    /// where a rename is not tried again.
    #[test]
    fn only_windows_tries_a_held_file_again() {
        for (windows, asked) in [(true, 9), (false, 1)] {
            let tries = std::cell::Cell::new(0);
            let e = rename_while(
                windows,
                || Ok(()),
                || {
                    tries.set(tries.get() + 1);
                    Err(io::Error::from_raw_os_error(32))
                },
            )
            .unwrap_err();
            assert_eq!(e.raw_os_error(), Some(32));
            assert_eq!(tries.get(), asked, "windows: {windows}");
        }
    }

    #[test]
    fn what_appears_at_the_name_between_two_tries_is_not_replaced() {
        let d = tempfile::tempdir().unwrap();
        for reserved in [false, true] {
            let dst = d.path().join(format!("reserved-{reserved}"));
            if reserved {
                fs::write(&dst, "").unwrap();
            }
            let tries = std::cell::Cell::new(0);
            // Held by another program at the first try; by the next, somebody
            // has made a file there, or written into the one holding the name.
            let e = rename_into(true, &dst, reserved, || {
                tries.set(tries.get() + 1);
                fs::write(&dst, "theirs").unwrap();
                Err(io::Error::from_raw_os_error(32))
            })
            .unwrap_err();
            assert_eq!(e.kind(), io::ErrorKind::AlreadyExists, "{e}");
            assert_eq!(tries.get(), 1);
            assert_eq!(fs::read_to_string(&dst).unwrap(), "theirs");
        }
    }
}
