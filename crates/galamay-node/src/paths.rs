//! Path arguments: parsing what the AI wrote, resolving it to the real location
//! on disk, and the name and sensitivity rules (protocol section 7, items 1, 2,
//! 4 and 5).
//!
//! The node acts on the *resolved* path only, never on the string it was given,
//! so whatever is checked here is exactly what is touched later.

use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use crate::text::io_text;

/// Longest path argument accepted, in bytes. Windows' own limit is 32,767
/// UTF-16 units; nothing longer can name a real file anywhere.
pub(crate) const MAX_PATH_BYTES: usize = 32_767;

/// A path argument after the syntax checks, before looking at the disk.
#[derive(Debug, Clone)]
pub(crate) struct Parsed {
    /// The drive, share or `/`.
    pub root: PathBuf,
    /// The names below the root. On Windows `.` and `..` are already gone
    /// (Windows removes them by text, so the node does too); on other systems
    /// `..` stays and is resolved against the real folder, like the kernel does.
    pub comps: Vec<String>,
}

impl Parsed {
    /// The last name as the user wrote it, if any.
    pub fn last_name(&self) -> Option<&str> {
        self.comps.last().map(String::as_str)
    }
}

/// A path resolved to its real location.
#[derive(Debug, Clone)]
pub(crate) struct Resolved {
    /// Real location: the deepest existing folder with links followed, plus
    /// the names below it that do not exist yet.
    pub path: PathBuf,
    /// How many trailing names do not exist yet. Zero means the path exists.
    pub missing: usize,
    /// Where the link is, when the entry the path names is itself a symlink
    /// or junction (section 7 item 9). Links met earlier on the way are not
    /// recorded: a path that only passes through a link is judged by where
    /// it leads.
    pub link: Option<PathBuf>,
}

impl Resolved {
    pub fn exists(&self) -> bool {
        self.missing == 0
    }
}

/// An untrusted path or name as written, for messages: escaped like
/// [`display`] and bounded the same way, so it never puts more than
/// [`crate::PREVIEW_PATH_CHARS`] characters into a message.
pub(crate) fn q(input: &str) -> String {
    crate::text::shorten_shown(
        &crate::text::shown_str(input),
        crate::tools::PREVIEW_PATH_CHARS,
    )
}

/// Parses a path argument (section 6: absolute, `~` for home, `/` or `\`).
pub(crate) fn parse(input: &str, home: Option<&Path>) -> Result<Parsed, String> {
    if input.is_empty() {
        return Err("The path is empty.".into());
    }
    if input.len() > MAX_PATH_BYTES {
        return Err(format!(
            "The path is too long ({} bytes; at most {} are accepted).",
            crate::text::thousands(input.len() as u64),
            crate::text::thousands(MAX_PATH_BYTES as u64)
        ));
    }
    if input.contains('\0') {
        return Err("The path contains a NUL character, which no file name can hold.".into());
    }
    let expanded = expand_tilde(input, home)?;
    let s = expanded.replace('\\', "/");
    platform_parse(&s, input)
}

fn expand_tilde(input: &str, home: Option<&Path>) -> Result<String, String> {
    let rest = if input == "~" {
        ""
    } else if let Some(r) = input
        .strip_prefix("~/")
        .or_else(|| input.strip_prefix("~\\"))
    {
        r
    } else if input.starts_with('~') {
        return Err(format!(
            "`{}` is not supported. Use `~/` for your home folder, or a full path.",
            q(input)
        ));
    } else {
        return Ok(input.to_string());
    };
    let home = home.ok_or_else(|| {
        "Galamay does not know where your home folder is, so `~` cannot be used here. Use a full path."
            .to_string()
    })?;
    let h = home.to_str().ok_or_else(|| {
        "Your home folder's path is not valid Unicode, so `~` cannot be used. Use a full path."
            .to_string()
    })?;
    Ok(format!("{h}/{rest}"))
}

#[cfg(windows)]
fn platform_parse(s: &str, input: &str) -> Result<Parsed, String> {
    let (root, rest): (PathBuf, &str);
    if let Some(r) = strip_prefix_ci(s, "//?/") {
        if let Some(unc) = strip_prefix_ci(r, "UNC/") {
            (root, rest) = unc_root(unc, input)?;
        } else if let Some((letter, after)) = drive(r) {
            if !(after.is_empty() || after.starts_with('/')) {
                return Err(format!("`{}` is not a valid path.", q(input)));
            }
            root = drive_root(letter);
            rest = after;
        } else {
            return Err(format!(
                "`{}` uses a special Windows form (\\\\?\\…) that Galamay accepts only for drive letters and network shares.",
                q(input)
            ));
        }
    } else if s.starts_with("//./") || s == "//." || s.starts_with("/??/") || s.starts_with("//??/")
    {
        return Err(format!(
            "`{}` is a Windows device path. Galamay works with files and folders only.",
            q(input)
        ));
    } else if let Some(r) = s.strip_prefix("//") {
        (root, rest) = unc_root(r, input)?;
    } else if let Some((letter, after)) = drive(s) {
        if after.starts_with('/') {
            root = drive_root(letter);
            rest = after;
        } else {
            return Err(format!(
                "`{}` is relative to the current folder of drive {letter}:, which Galamay does not use. Write a full path such as {letter}:/folder/file.txt.",
                q(input)
            ));
        }
    } else if s.starts_with('/') {
        return Err(format!(
            "`{}` starts at the top of an unnamed drive. Include the drive letter, such as C:/folder/file.txt.",
            q(input)
        ));
    } else {
        return Err(format!(
            "`{}` is not a full path. Write a full path such as C:/Users/you/Documents/file.txt, or start with ~/ for your home folder.",
            q(input)
        ));
    }

    let mut comps: Vec<String> = Vec::new();
    for c in rest.split('/') {
        match c {
            "" | "." => {}
            ".." => {
                if comps.pop().is_none() {
                    return Err(format!(
                        "`{}` goes above the top of the drive with `..`.",
                        q(input)
                    ));
                }
            }
            name => comps.push(name.to_string()),
        }
    }
    for c in &comps {
        check_windows_name(c)?;
    }
    Ok(Parsed { root, comps })
}

#[cfg(windows)]
fn strip_prefix_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    if s.len() >= prefix.len()
        && s.is_char_boundary(prefix.len())
        && s[..prefix.len()].eq_ignore_ascii_case(prefix)
    {
        Some(&s[prefix.len()..])
    } else {
        None
    }
}

#[cfg(windows)]
fn drive(s: &str) -> Option<(char, &str)> {
    let mut chars = s.chars();
    let letter = chars.next()?;
    if letter.is_ascii_alphabetic() && chars.next() == Some(':') {
        Some((letter.to_ascii_uppercase(), &s[2..]))
    } else {
        None
    }
}

#[cfg(windows)]
fn drive_root(letter: char) -> PathBuf {
    PathBuf::from(format!(r"\\?\{letter}:\"))
}

#[cfg(windows)]
fn unc_root<'a>(r: &'a str, input: &str) -> Result<(PathBuf, &'a str), String> {
    let mut parts = r.splitn(3, '/');
    let server = parts.next().unwrap_or("");
    let share = parts.next().unwrap_or("");
    let rest = parts.next().unwrap_or("");
    let bad = |n: &str| n.is_empty() || n == "." || n == ".." || n == "?";
    if bad(server) || bad(share) {
        return Err(format!(
            "`{}` is not a valid network path. Write it as //server/share/folder.",
            q(input)
        ));
    }
    check_windows_name(server)?;
    check_windows_name(share)?;
    Ok((PathBuf::from(format!(r"\\?\UNC\{server}\{share}\")), rest))
}

#[cfg(not(windows))]
fn platform_parse(s: &str, input: &str) -> Result<Parsed, String> {
    if !s.starts_with('/') {
        return Err(format!(
            "`{}` is not a full path. Write a full path starting with /, or start with ~/ for your home folder.",
            q(input)
        ));
    }
    let comps = s
        .split('/')
        .filter(|c| !c.is_empty() && *c != ".")
        .map(str::to_string)
        .collect();
    Ok(Parsed {
        root: PathBuf::from("/"),
        comps,
    })
}

/// Section 7 item 5: names Windows cannot use. Applied to every name of every
/// path argument on Windows. (On other systems these names are legal and
/// harmless, so they are accepted there.)
pub(crate) fn check_windows_name(name: &str) -> Result<(), String> {
    if let Some(c) = name
        .chars()
        .find(|c| matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*') || c.is_control())
    {
        let shown = q(name);
        return Err(if c == ':' {
            format!(
                "The name `{shown}` contains `:`, which Windows does not allow in names (it would reach a hidden data stream of the file)."
            )
        } else if c.is_control() {
            format!(
                "The name `{shown}` contains a control character, which Windows does not allow."
            )
        } else {
            format!("The name `{shown}` contains `{c}`, which Windows does not allow in names.")
        });
    }
    if name.ends_with('.') || name.ends_with(' ') {
        return Err(format!(
            "The name `{}` ends with a dot or a space, which Windows silently removes. Use the name without it.",
            q(name)
        ));
    }
    let base = name.split('.').next().unwrap_or(name).trim_end_matches(' ');
    let upper = base.to_uppercase();
    let reserved = matches!(
        upper.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || ((upper.starts_with("COM") || upper.starts_with("LPT"))
        && upper.chars().count() == 4
        && upper
            .chars()
            .nth(3)
            .is_some_and(|d| matches!(d, '1'..='9' | '¹' | '²' | '³')));
    if reserved {
        return Err(format!(
            "The name `{}` is reserved by Windows for a device and cannot be used for a file or folder.",
            q(name)
        ));
    }
    Ok(())
}

pub(crate) fn is_missing(e: &io::Error) -> bool {
    if matches!(
        e.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
    ) {
        return true;
    }
    // ERROR_DIRECTORY (267): a file was used as a folder on the way.
    cfg!(windows) && e.raw_os_error() == Some(267)
}

/// Section 7 item 1: the real location of a parsed path. Links and junctions
/// are followed for every name that exists; the names below the deepest
/// existing folder are appended as written.
pub(crate) fn resolve(p: &Parsed) -> Result<Resolved, String> {
    let mut cur = fs::canonicalize(&p.root).map_err(|e| {
        format!(
            "The drive or network share {} cannot be reached: {}.",
            display(&p.root),
            io_text(&e)
        )
    })?;
    let mut missing: Vec<&str> = Vec::new();
    // The entry named last, if it exists and is a link.
    let mut link: Option<PathBuf> = None;
    for c in &p.comps {
        link = None;
        if !missing.is_empty() {
            if c == ".." {
                return Err(
                    "The path goes into a folder that does not exist and then back out with `..`."
                        .into(),
                );
            }
            missing.push(c);
            continue;
        }
        if c == ".." {
            if let Some(parent) = cur.parent() {
                cur = parent.to_path_buf();
            }
            continue;
        }
        let cand = cur.join(c);
        match fs::symlink_metadata(&cand) {
            // On Windows `is_symlink` is true for symlinks and junctions
            // (every name-surrogate reparse point).
            Ok(meta) => match fs::canonicalize(&cand) {
                Ok(real) => {
                    if meta.file_type().is_symlink() {
                        link = Some(cand);
                    }
                    cur = real;
                }
                Err(e) if is_missing(&e) => {
                    return Err(format!(
                        "{} is a link to something that does not exist, so Galamay cannot tell where it leads.",
                        display(&cand)
                    ));
                }
                Err(e) => {
                    return Err(format!(
                        "Galamay could not check where {} leads: {}.",
                        display(&cand),
                        io_text(&e)
                    ));
                }
            },
            Err(e) if is_missing(&e) => missing.push(c),
            Err(e) => {
                return Err(format!(
                    "Galamay could not check {}: {}.",
                    display(&cand),
                    io_text(&e)
                ));
            }
        }
    }
    if cur.to_str().is_none() {
        return Err(format!(
            "{} contains characters that are not valid Unicode, which Galamay cannot handle safely.",
            display(&cur)
        ));
    }
    let n = missing.len();
    for m in missing {
        cur.push(m);
    }
    Ok(Resolved {
        path: cur,
        missing: n,
        link,
    })
}

/// The identity of the folder or file at `p` on disk (section 7 item 2): the
/// volume and the file id the filesystem gives it, as text to store. Links
/// are followed. On Unix the birth time is added where the filesystem keeps
/// one, because some filesystems hand a freed inode number to the next new
/// file; NTFS file ids carry a sequence number for the same purpose.
pub(crate) fn identity(p: &Path) -> io::Result<String> {
    read_identity(p).map(|(text, _)| text)
}

/// One reading of an identity: the text, and whether the file id is zero
/// (which some filesystems report when they have no ids).
fn read_identity(p: &Path) -> io::Result<(String, bool)> {
    #[cfg(test)]
    if test_hook::fails(p) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "identity read refused by a test",
        ));
    }
    Ok(id_of(file_id::get_file_id(p)?, p))
}

/// The identity the system gave for `p` as text, and whether it is zero.
fn id_of(id: file_id::FileId, p: &Path) -> (String, bool) {
    match id {
        file_id::FileId::Inode {
            device_id,
            inode_number,
        } => {
            let born = fs::metadata(p)
                .and_then(|m| m.created())
                .ok()
                .and_then(crate::text::nanos)
                .map(|n| n.to_string())
                .unwrap_or_default();
            (
                format!("unix:{device_id}:{inode_number}:{born}"),
                inode_number == 0,
            )
        }
        file_id::FileId::LowRes {
            volume_serial_number,
            file_index,
        } => (
            format!("win:{volume_serial_number}:{file_index}"),
            file_index == 0,
        ),
        file_id::FileId::HighRes {
            volume_serial_number,
            file_id,
        } => (
            format!("winx:{volume_serial_number}:{file_id}"),
            file_id == 0,
        ),
    }
}

/// The identity of a folder about to be granted (section 7 item 2): read
/// twice, and refused unless it is not zero and both readings agree.
pub(crate) fn stable_identity(p: &Path) -> Result<String, String> {
    let first = read_identity(p);
    let second = read_identity(p);
    judge_identity(first, second).map_err(|why| {
        format!(
            "Galamay cannot grant {}: {why}. Galamay recognizes a granted folder by this identity, so it only grants folders on volumes that give one.",
            display(p)
        )
    })
}

fn judge_identity(
    first: io::Result<(String, bool)>,
    second: io::Result<(String, bool)>,
) -> Result<String, String> {
    match (first, second) {
        (Err(e), _) | (_, Err(e)) => Err(format!(
            "its identity on disk could not be read ({})",
            io_text(&e)
        )),
        (Ok((_, true)), _) | (_, Ok((_, true))) => {
            Err("the filesystem gives it no identity (its file id is zero)".into())
        }
        (Ok((a, false)), Ok((b, false))) if a != b => {
            Err("the filesystem gives it a different identity each time it is asked".into())
        }
        (Ok((a, false)), Ok(_)) => Ok(a),
    }
}

/// Section 7 item 2: a folder can be granted only on a volume whose
/// filesystem gives folders a lasting identity. FAT and exFAT give a folder a
/// new identity when it is renamed or moved, so they are refused; so is a
/// volume whose filesystem type cannot be determined.
pub(crate) fn check_grantable_volume(p: &Path) -> Result<(), String> {
    let shown = display(p);
    let fs_type = volume_fs_type(p).map_err(|e| {
        format!(
            "Galamay cannot grant {shown}: it could not tell what kind of drive it is on ({}). Galamay only grants folders on drives whose folders keep their identity when renamed or moved.",
            io_text(&e)
        )
    })?;
    match fs_kind(&fs_type) {
        FsKind::Fine => Ok(()),
        FsKind::Fat => Err(format!(
            "Galamay cannot grant {shown}: it is on a FAT or exFAT drive (most USB sticks and memory cards), where a folder gets a new identity when it is renamed or moved, so Galamay could not keep track of the grant. Copy the files to a folder on an internal drive and grant that instead."
        )),
        FsKind::Unknown => Err(format!(
            "Galamay cannot grant {shown}: it could not tell what kind of drive it is on. Galamay only grants folders on drives whose folders keep their identity when renamed or moved."
        )),
    }
}

#[derive(Debug, PartialEq, Eq)]
enum FsKind {
    Fine,
    Fat,
    Unknown,
}

/// What a filesystem type name, as the system spells it, says about
/// identities. FUSE block mounts name only the transport (an exFAT or NTFS
/// driver could be behind them), so they count as unknown.
fn fs_kind(fs_type: &str) -> FsKind {
    let t = fs_type.trim().to_ascii_lowercase();
    if t.is_empty() || t == "fuseblk" || t == "fuse" {
        FsKind::Unknown
    } else if t.contains("fat") || t == "msdos" || t == "umsdos" || t == "pcfs" {
        FsKind::Fat
    } else {
        FsKind::Fine
    }
}

/// The filesystem type of the volume that holds `p` (`NTFS`, `apfs`,
/// `ext4`, `exFAT`, ...).
fn volume_fs_type(p: &Path) -> io::Result<String> {
    #[cfg(test)]
    if let Some(t) = test_hook::fs_type() {
        return Ok(t);
    }
    Ok(whichdisk::resolve(p)?.fs_type().to_string())
}

/// Lets unit tests make identity reads fail for every path inside a folder,
/// and pretend a volume has a given filesystem type.
#[cfg(test)]
pub(crate) mod test_hook {
    use std::cell::RefCell;
    use std::path::{Path, PathBuf};

    thread_local! {
        static FAIL_UNDER: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
        static FS_TYPE: RefCell<Option<String>> = const { RefCell::new(None) };
    }

    pub(crate) fn pretend_fs_type(t: Option<&str>) {
        FS_TYPE.with(|f| *f.borrow_mut() = t.map(str::to_string));
    }

    pub(crate) fn fs_type() -> Option<String> {
        FS_TYPE.with(|f| f.borrow().clone())
    }

    pub(crate) fn fail_under(p: Option<PathBuf>) {
        FAIL_UNDER.with(|f| *f.borrow_mut() = p);
    }

    pub(crate) fn fails(p: &Path) -> bool {
        FAIL_UNDER.with(|f| {
            f.borrow()
                .as_deref()
                .is_some_and(|root| p.starts_with(root))
        })
    }
}

/// A path for people and the AI, as it is put into every summary, reason,
/// note and error message: [`display_full`], and when that is longer than
/// [`crate::PREVIEW_PATH_CHARS`] characters, its start and end around `…`
/// with a note giving its full length (section 7 item 14). Every message
/// that names a path goes through this function (or [`q`] for a path as
/// written), so the bound holds by construction. For showing only, never
/// for deciding.
pub(crate) fn display(p: &Path) -> String {
    crate::text::shorten_shown(&display_full(p), crate::tools::PREVIEW_PATH_CHARS)
}

/// A whole path for people and the AI: forward slashes, no `\\?\` prefix,
/// and hidden characters and parts that are not valid Unicode shown as
/// escapes (section 7 item 11), so two different paths are never shown the
/// same. Not bounded: only for what needs the whole path and is not message
/// text, or bounds it itself (a listing's first line, the list of granted
/// folders, the data folder's location).
pub(crate) fn display_full(p: &Path) -> String {
    crate::text::shown(&display_units(p))
}

/// The units of [`display_full`], before escaping: the same steps as
/// [`display_raw`], on the path as the system stores it.
fn display_units(p: &Path) -> Vec<crate::text::Unit> {
    let units = crate::text::os_units(p.as_os_str());
    #[cfg(windows)]
    {
        use crate::text::Unit;
        let starts = |pre: &str| {
            units.len() >= pre.chars().count()
                && pre.chars().zip(&units).all(|(c, u)| *u == Unit::Char(c))
        };
        let mut out: Vec<Unit> = if starts(r"\\?\UNC\") {
            let mut v = vec![Unit::Char('\\'), Unit::Char('\\')];
            v.extend_from_slice(&units[8..]);
            v
        } else if starts(r"\\?\") {
            units[4..].to_vec()
        } else {
            units
        };
        for u in &mut out {
            if *u == Unit::Char('\\') {
                *u = Unit::Char('/');
            }
        }
        // "C:/" stays; "C:/x/" loses the trailing slash.
        if out.len() > 3 && out.last() == Some(&Unit::Char('/')) {
            out.pop();
        }
        out
    }
    #[cfg(not(windows))]
    {
        units
    }
}

/// A whole path as people and the AI read it, for the engine: the same as
/// the node shows paths (forward slashes, no `\\?\` prefix).
pub fn shown_path(p: &Path) -> String {
    display_full(p)
}

/// [`display_full`] without the escapes, for talking to the system.
pub(crate) fn display_raw(p: &Path) -> String {
    let s = p.to_string_lossy();
    #[cfg(windows)]
    {
        let s = if let Some(r) = s.strip_prefix(r"\\?\UNC\") {
            format!(r"\\{r}")
        } else if let Some(r) = s.strip_prefix(r"\\?\") {
            r.to_string()
        } else {
            s.into_owned()
        };
        let mut out = s.replace('\\', "/");
        // "C:/" stays; "C:/x/" loses the trailing slash.
        if out.len() > 3 && out.ends_with('/') {
            out.pop();
        }
        out
    }
    #[cfg(not(windows))]
    {
        s.into_owned()
    }
}

/// Lowercase mapping, one character to one. Never used to decide whether two
/// paths are the same entry or whether a path is inside a scope (section 7
/// item 2: only the filesystem decides that). It is used where a wider match
/// is the safe side or no decision is made: the sensitive-name list (blocks
/// more), sorting a listing, telling a case-only rename from an 8.3 short-name
/// alias after the filesystem has said both names are the same entry, and
/// removing a scope whose folder no longer exists.
pub(crate) fn fold(s: &str) -> String {
    s.chars().map(fold_char).collect()
}

/// One character of [`fold`]: its lowercase form when that is a single
/// character, otherwise the character itself.
fn fold_char(c: char) -> char {
    let mut l = c.to_lowercase();
    match (l.next(), l.next()) {
        (Some(x), None) => x,
        _ => c,
    }
}

/// The order of names in a listing (section 6): character by character after
/// [`fold`], and names that fold alike by their characters' code points. Two
/// different names never compare equal, so the order is total and the same
/// on every system.
pub(crate) fn name_order(a: &str, b: &str) -> std::cmp::Ordering {
    a.chars()
        .map(fold_char)
        .cmp(b.chars().map(fold_char))
        .then_with(|| a.cmp(b))
}

/// The order of entry names wherever Galamay shows several (section 6): a
/// fs.list page and the sample of a folder's contents. Names are compared
/// by [`name_order`], each read with U+FFFD in place of a part that is not
/// valid Unicode; names still equal that way (they differ only in such
/// parts) are ordered by the name as the system stores it.
pub(crate) fn entry_order(a: &std::ffi::OsStr, b: &std::ffi::OsStr) -> std::cmp::Ordering {
    name_order(&a.to_string_lossy(), &b.to_string_lossy()).then_with(|| a.cmp(b))
}

/// Whether `path` is `root` or inside it, comparing whole names exactly (so
/// `C:/a` does not contain `C:/ab`). Section 7 item 2: both sides must be
/// spelled as the operating system reports them on disk (resolved paths and
/// scope roots are); a name that differs in any way is a different entry, and
/// whether the disk treats two spellings as one entry was already settled by
/// the filesystem when the path was resolved.
///
/// The one exception is a path that was not resolved: a part written as a
/// short 8.3 name (`PROGRA~1`) is a second spelling of a folder that exists.
/// Both sides go through [`full_form`] first, so the short and the full
/// name of a folder compare as the same folder, wherever the paths came
/// from. A drive written in another letter case, or with the `\\?\`
/// prefix, is the same drive ([`volume_of`]).
pub(crate) fn is_within(path: &Path, root: &Path) -> bool {
    let (path, root) = (full_form(path), full_form(root));
    let mut pc = path.components();
    for (i, rc) in root.components().enumerate() {
        match pc.next() {
            Some(c) if i == 0 && matches!(rc, Component::Prefix(_)) => {
                if !same_prefix(c, rc) {
                    return false;
                }
            }
            Some(c) if c.as_os_str() == rc.as_os_str() => {}
            _ => return false,
        }
    }
    true
}

/// Whether two first components name the same drive or share: on Windows
/// letter case is ignored and `C:` is `\\?\C:`; elsewhere (no prefixes) they
/// must be equal.
fn same_prefix(a: Component<'_>, b: Component<'_>) -> bool {
    if a.as_os_str() == b.as_os_str() {
        return true;
    }
    match (
        volume_of(Path::new(a.as_os_str())),
        volume_of(Path::new(b.as_os_str())),
    ) {
        (Some(x), Some(y)) => x == y,
        _ => false,
    }
}

/// Same location, by the rules of [`is_within`].
pub(crate) fn same_path(a: &Path, b: &Path) -> bool {
    a.components().count() == b.components().count() && is_within(a, b)
}

/// `p` with every short (8.3) name spelled in full, so the short and the
/// full name of one folder or file compare as equal. On Windows a part of
/// the path that looks like a short name (`PROGRA~1`, `DOCUME~1`) and that
/// exists is replaced by the name the folder has on disk; a part that does
/// not exist, and everything after it, is kept as written, as is a part
/// that is itself a link (a link is judged where it is, never by where it
/// leads). It follows no link and changes nothing on disk. A path without
/// a `~` is returned as it is, without touching the disk; elsewhere every
/// path is. This is the one place that settles short names: every
/// comparison of paths for permission ([`is_within`], [`same_path`],
/// [`same_name`], the home folder of [`home_as_tilde`]) goes through it.
pub(crate) fn full_form(p: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        windows_full_form(p)
    }
    #[cfg(not(windows))]
    {
        p.to_path_buf()
    }
}

#[cfg(windows)]
fn has_tilde(n: &std::ffi::OsStr) -> bool {
    n.to_string_lossy().contains('~')
}

#[cfg(windows)]
fn windows_full_form(p: &Path) -> PathBuf {
    if !p
        .components()
        .any(|c| matches!(c, Component::Normal(n) if has_tilde(n)))
    {
        return p.to_path_buf();
    }
    let mut out = PathBuf::new();
    let mut exists = true;
    for c in p.components() {
        match c {
            Component::Normal(n) if exists && has_tilde(n) => {
                let cand = out.join(n);
                match fs::symlink_metadata(&cand) {
                    Ok(meta) if !meta.file_type().is_symlink() => {
                        let long = fs::canonicalize(&cand)
                            .ok()
                            .and_then(|real| real.file_name().map(std::ffi::OsStr::to_os_string));
                        out.push(long.as_deref().unwrap_or(n));
                    }
                    Ok(_) => out.push(n),
                    Err(_) => {
                        exists = false;
                        out.push(n);
                    }
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// The volume a resolved path is reached through: on Windows its drive or
/// `\\server\share` (letter case ignored, as Windows does); elsewhere
/// nothing, because device numbers already tell mounts apart. A granted folder
/// is matched only through the volume it was granted on, so a second way to
/// the same disk (`\\localhost\C$`) is not the granted folder, and a file id
/// on another machine's share can never stand in for a local one.
pub(crate) fn volume_of(p: &Path) -> Option<String> {
    #[cfg(windows)]
    {
        use std::path::Prefix;
        match p.components().next() {
            Some(Component::Prefix(pre)) => Some(match pre.kind() {
                Prefix::Disk(d) | Prefix::VerbatimDisk(d) => {
                    format!("disk:{}", char::from(d).to_ascii_uppercase())
                }
                Prefix::UNC(server, share) | Prefix::VerbatimUNC(server, share) => format!(
                    "unc:{}\\{}",
                    fold(&server.to_string_lossy()),
                    fold(&share.to_string_lossy())
                ),
                Prefix::DeviceNS(n) => format!("device:{}", fold(&n.to_string_lossy())),
                Prefix::Verbatim(n) => format!("verbatim:{}", fold(&n.to_string_lossy())),
            }),
            _ => None,
        }
    }
    #[cfg(not(windows))]
    {
        let _ = p;
        None
    }
}

/// Whether `a` and `b` are one entry on disk, by identity (links followed).
/// False when either cannot be identified.
pub(crate) fn same_entry(a: &Path, b: &Path) -> bool {
    match (identity(a), identity(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => false,
    }
}

/// Whether `path`, or one of its existing parent folders, is the folder
/// `dir`, by identity on disk. Catches a second way to the same folder (a
/// bind mount, a mounted volume folder) that names alone would miss.
/// An error when something cannot be checked: never read as "no".
pub(crate) fn inside_by_identity(path: &Path, dir: &Path) -> io::Result<bool> {
    let want = identity(dir)?;
    let mut found = false;
    walk_folders(path, |_, id| {
        found = id == want;
        found
    })?;
    Ok(found)
}

/// Walks `path` and its parents, deepest first, and calls `visit` with each
/// one that is an existing real folder and its identity, until `visit`
/// returns true. Names that do not exist are skipped, and so is a link (it is
/// judged by where it is, not by where it leads). Anything that cannot be
/// checked or identified is an error, never skipped: skipping a parent could
/// let an outer grant decide for a folder whose own grant was not seen.
pub(crate) fn walk_folders(
    path: &Path,
    mut visit: impl FnMut(&Path, &str) -> bool,
) -> io::Result<()> {
    for a in path.ancestors() {
        if a.as_os_str().is_empty() {
            continue;
        }
        let meta = match fs::symlink_metadata(a) {
            Ok(m) => m,
            Err(e) if is_missing(&e) => continue,
            Err(e) => return Err(e),
        };
        // A link is not a folder by its own metadata.
        if !meta.is_dir() {
            continue;
        }
        let id = identity(a)?;
        if visit(a, &id) {
            return Ok(());
        }
    }
    Ok(())
}

/// [`same_path`] with the Windows `\\?\` prefix and separators set aside, for
/// matching a stored name (as it was last seen) against one typed now. Used
/// only to find a grant by the name it is listed under, never to decide
/// whether a path is inside a granted folder.
pub(crate) fn same_name(a: &Path, b: &Path) -> bool {
    same_path(
        &PathBuf::from(display_raw(a)),
        &PathBuf::from(display_raw(b)),
    )
}

/// The plain names of a path, folded to lowercase.
fn folded_names(path: &Path) -> Vec<String> {
    path.components()
        .filter_map(|c| match c {
            Component::Normal(n) => Some(fold(&n.to_string_lossy())),
            _ => None,
        })
        .collect()
}

const PROTECTED_FOLDERS: &[&str] = &[".ssh", ".gnupg", ".aws", ".kube", ".docker"];
const PROTECTED_FILES: &[&str] = &[
    "id_rsa",
    "id_rsa.pub",
    "id_ed25519",
    "id_ed25519.pub",
    ".npmrc",
    ".pypirc",
    ".netrc",
    "_netrc",
    ".git-credentials",
];

/// Section 7 item 4, without the data folder (checked by the caller): why a
/// path is sensitive, or `None`. Every name is checked, case ignored.
pub(crate) fn sensitive_reason(path: &Path) -> Option<String> {
    sensitive_in(&folded_names(path))
}

/// Same as [`sensitive_reason`] for names that are not a full path yet.
pub(crate) fn sensitive_in_names(names: &[String]) -> Option<String> {
    let folded: Vec<String> = names.iter().map(|n| fold(n)).collect();
    sensitive_in(&folded)
}

/// A name as Windows reads it, for the sensitive-name list: without a data
/// stream (`.env:x` and `.ssh::$INDEX_ALLOCATION` are the file and the
/// folder), and without the trailing dots and spaces Windows drops. Done on
/// every system, because a wider match is the safe side here.
fn plain_name(n: &str) -> &str {
    n.split(':')
        .next()
        .unwrap_or(n)
        .trim_end_matches(['.', ' '])
}

fn sensitive_in(names: &[String]) -> Option<String> {
    let names: Vec<String> = names.iter().map(|n| plain_name(n).to_owned()).collect();
    let names = names.as_slice();
    for (i, n) in names.iter().enumerate() {
        let n = n.as_str();
        if PROTECTED_FOLDERS.contains(&n) {
            return Some(format!("`{n}` holds keys or credentials"));
        }
        if PROTECTED_FILES.contains(&n) {
            return Some(format!("`{n}` is a key or credentials file"));
        }
        if n == ".env" || n.starts_with(".env.") {
            return Some(format!(
                "`{n}` is an environment file that usually holds secrets"
            ));
        }
        let prev = if i > 0 { names[i - 1].as_str() } else { "" };
        let prev2 = if i > 1 { names[i - 2].as_str() } else { "" };
        let browser = (n == "user data"
            && ["chrome", "chromium", "edge", "brave"]
                .iter()
                .any(|b| prev.contains(b)))
            || (prev == "application support"
                && (n.starts_with("microsoft edge")
                    || n == "bravesoftware"
                    || n == "firefox"
                    || n == "chromium"))
            || (prev2 == "application support" && prev == "google" && n.starts_with("chrome"))
            || ((prev == ".config"
                || (prev == "config" && names[..i].iter().any(|n| n == ".var")))
                && (n.starts_with("google-chrome")
                    || n == "chromium"
                    || n.starts_with("microsoft-edge")
                    || n == "bravesoftware"))
            || (prev2 == "chromium" && prev == "common" && n == "chromium")
            || n == ".mozilla"
            || (prev == "mozilla" && n == "firefox");
        if browser {
            return Some(
                "it is a web browser's profile folder, which holds passwords and cookies".into(),
            );
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home() -> PathBuf {
        if cfg!(windows) {
            PathBuf::from(r"C:\Users\someone")
        } else {
            PathBuf::from("/home/someone")
        }
    }

    #[test]
    fn rule6_tilde_expands_to_home() {
        let p = parse("~/Documents/a.txt", Some(&home())).unwrap();
        assert_eq!(p.comps.last().unwrap(), "a.txt");
        assert!(p.comps.iter().any(|c| c == "someone"));
        let p = parse("~", Some(&home())).unwrap();
        assert_eq!(p.comps.last().unwrap(), "someone");
        let p = parse(r"~\x", Some(&home())).unwrap();
        assert_eq!(p.comps.last().unwrap(), "x");
    }

    #[test]
    fn rule6_tilde_user_form_is_rejected() {
        assert!(parse("~bob/x", Some(&home())).is_err());
    }

    #[test]
    fn rule6_tilde_without_known_home_is_rejected() {
        let e = parse("~/x", None).unwrap_err();
        assert!(e.contains("home folder"), "{e}");
    }

    #[test]
    fn rule6_relative_paths_are_rejected() {
        for p in ["Documents/x", "./x", "../x", "x"] {
            let e = parse(p, None).unwrap_err();
            assert!(e.contains("not a full path"), "{p}: {e}");
        }
    }

    #[test]
    fn rule1_empty_and_nul_paths_are_rejected() {
        assert!(parse("", None).is_err());
        assert!(parse("/a\0b", None).is_err());
        assert!(parse("C:/a\0b", None).is_err());
    }

    #[test]
    fn rule1_overlong_path_is_rejected_without_echoing_it() {
        let long = format!("C:/{}", "a".repeat(40_000));
        let e = parse(&long, None).unwrap_err();
        assert!(e.contains("too long"));
        assert!(e.len() < 300);
    }

    #[cfg(windows)]
    #[test]
    fn rule1_mixed_separators_and_dots_normalize_on_windows() {
        let p = parse(r"C:\a/b\.\c/..\d", None).unwrap();
        assert_eq!(p.root, PathBuf::from(r"\\?\C:\"));
        assert_eq!(p.comps, vec!["a", "b", "d"]);
        let p = parse("c:/a//b/", None).unwrap();
        assert_eq!(p.root, PathBuf::from(r"\\?\C:\"));
        assert_eq!(p.comps, vec!["a", "b"]);
    }

    #[cfg(windows)]
    #[test]
    fn rule1_dotdot_above_drive_root_is_rejected() {
        assert!(parse("C:/../x", None).is_err());
        assert!(parse("C:/a/../../x", None).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn rule1_verbatim_and_unc_prefixes_are_understood() {
        let p = parse(r"\\?\C:\a\b", None).unwrap();
        assert_eq!(p.root, PathBuf::from(r"\\?\C:\"));
        assert_eq!(p.comps, vec!["a", "b"]);
        let p = parse(r"\\?\UNC\srv\share\x", None).unwrap();
        assert_eq!(p.root, PathBuf::from(r"\\?\UNC\srv\share\"));
        assert_eq!(p.comps, vec!["x"]);
        let p = parse("//srv/share/x/y", None).unwrap();
        assert_eq!(p.root, PathBuf::from(r"\\?\UNC\srv\share\"));
        assert_eq!(p.comps, vec!["x", "y"]);
        assert!(parse(r"\\srv", None).is_err());
        assert!(parse(r"\\srv\", None).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn rule1_device_and_odd_verbatim_paths_are_rejected() {
        for p in [
            r"\\.\C:\x",
            r"\\.\PhysicalDrive0",
            r"\\?\GLOBALROOT\Device\HarddiskVolume1\x",
            r"\\?\Volume{00000000-0000-0000-0000-000000000000}\x",
            r"\??\C:\x",
        ] {
            assert!(parse(p, None).is_err(), "{p}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn rule1_drive_relative_and_root_relative_paths_are_rejected() {
        let e = parse("C:foo", None).unwrap_err();
        assert!(e.contains("current folder of drive C"), "{e}");
        assert!(parse("C:", None).is_err());
        let e = parse(r"\Windows\x", None).unwrap_err();
        assert!(e.contains("drive letter"), "{e}");
    }

    #[cfg(windows)]
    #[test]
    fn rule5_reserved_device_names_are_rejected() {
        for n in [
            "CON",
            "con",
            "PRN",
            "AUX",
            "NUL",
            "nul.txt",
            "COM1",
            "com9.log",
            "LPT1",
            "lpt9",
            "COM¹",
            "LPT³.txt",
            "CONIN$",
            "conout$",
            "CONIN$.txt",
            "ConOut$.log",
            "NUL .txt",
        ] {
            assert!(check_windows_name(n).is_err(), "{n}");
        }
        for n in [
            "CONSOLE",
            "COM10",
            "LPT0",
            "com",
            "nullable.txt",
            "aux_files",
        ] {
            assert!(check_windows_name(n).is_ok(), "{n}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn rule5_trailing_dot_or_space_is_rejected() {
        for n in ["a.", "a ", "...", "a. "] {
            assert!(check_windows_name(n).is_err(), "{n}");
        }
        assert!(parse("C:/x/secret./y", None).is_err());
        assert!(check_windows_name(" leading-space-is-legal").is_ok());
    }

    #[cfg(windows)]
    #[test]
    fn rule5_forbidden_characters_and_streams_are_rejected() {
        for n in [
            "a<b",
            "a>b",
            "a:b",
            "a\"b",
            "a|b",
            "a?b",
            "a*b",
            "a\tb",
            "a\u{1}b",
            "a\u{7F}b",
            "a\u{9B}b",
            "file.txt::$DATA",
        ] {
            assert!(check_windows_name(n).is_err(), "{n}");
        }
        let e = parse("C:/x/file.txt:hidden", None).unwrap_err();
        assert!(e.contains("hidden data stream"), "{e}");
    }

    #[cfg(not(windows))]
    #[test]
    fn rule1_backslash_is_a_separator_on_unix_too() {
        let p = parse(r"/a\b/./c", None).unwrap();
        assert_eq!(p.comps, vec!["a", "b", "c"]);
        let p = parse("/a/../b", None).unwrap();
        assert_eq!(p.comps, vec!["a", "..", "b"]);
    }

    #[test]
    fn rule2_within_compares_whole_names() {
        let base = if cfg!(windows) {
            r"\\?\C:\data\a"
        } else {
            "/data/a"
        };
        let root = PathBuf::from(base);
        assert!(is_within(&root.join("x"), &root));
        assert!(is_within(&root, &root));
        let sibling = PathBuf::from(format!("{base}b"));
        assert!(!is_within(&sibling, &root));
        assert!(!is_within(root.parent().unwrap(), &root));
    }

    #[test]
    fn rule2_within_compares_names_exactly_and_folds_nothing() {
        // Paths reaching this check are spelled as the disk spells them, so a
        // different spelling is a different entry, decided by the filesystem.
        let (a, b, kelvin, k) = if cfg!(windows) {
            (
                r"\\?\C:\Data\Scope\x",
                r"\\?\C:\data\SCOPE",
                "\\\\?\\C:\\p\\wor\u{212A}",
                r"\\?\C:\p\work",
            )
        } else {
            ("/Data/Scope/x", "/data/SCOPE", "/p/wor\u{212A}", "/p/work")
        };
        assert!(!is_within(Path::new(a), Path::new(b)));
        assert!(!is_within(Path::new(kelvin), Path::new(k)));
        assert!(!same_path(Path::new(kelvin), Path::new(k)));
    }

    #[test]
    fn rule2_fold_keeps_length_for_odd_characters() {
        assert_eq!(fold("ÄBC"), "äbc");
        // U+0130 lowercases to two characters; it is kept as is.
        assert_eq!(fold("\u{130}"), "\u{130}");
    }

    #[test]
    fn rule4_protected_folders_are_sensitive_anywhere_any_case() {
        for p in [
            "/home/u/.ssh/config",
            "/home/u/.SSH",
            "/x/.gnupg/k",
            "/x/.aws/credentials",
            "/x/.kube/config",
            "/x/.Docker/config.json",
        ] {
            assert!(sensitive_reason(Path::new(p)).is_some(), "{p}");
        }
    }

    #[test]
    fn rule4_secret_files_are_sensitive() {
        for p in [
            "/p/.env",
            "/p/.env.local",
            "/p/.ENV.production",
            "/k/id_rsa",
            "/k/id_rsa.pub",
            "/k/id_ed25519",
            "/k/ID_ED25519.PUB",
            "/h/.npmrc",
            "/h/.pypirc",
            "/h/.netrc",
            "/h/_netrc",
            "/h/.git-credentials",
        ] {
            assert!(sensitive_reason(Path::new(p)).is_some(), "{p}");
        }
        for p in [
            "/p/env",
            "/p/.environment",
            "/p/my.env",
            "/k/id_rsa_backup.txt",
        ] {
            assert!(sensitive_reason(Path::new(p)).is_none(), "{p}");
        }
    }

    #[test]
    fn rule4_browser_profiles_are_sensitive() {
        for p in [
            "/u/AppData/Local/Google/Chrome/User Data/Default/Cookies",
            "/u/AppData/Local/Microsoft/Edge/User Data",
            "/u/AppData/Local/BraveSoftware/Brave-Browser/User Data/x",
            "/u/AppData/Roaming/Mozilla/Firefox/Profiles/a.default",
            "/Users/u/Library/Application Support/Google/Chrome/Default",
            "/Users/u/Library/Application Support/Firefox/Profiles",
            "/Users/u/Library/Application Support/Microsoft Edge/Default",
            "/home/u/.config/google-chrome/Default",
            "/home/u/.config/chromium/Default",
            "/home/u/.mozilla/firefox/x.default",
        ] {
            assert!(sensitive_reason(Path::new(p)).is_some(), "{p}");
        }
        for p in ["/u/Projects/Chrome/notes.txt", "/u/Google/Drive/x"] {
            assert!(sensitive_reason(Path::new(p)).is_none(), "{p}");
        }
    }

    #[test]
    fn rule4_names_are_checked_before_resolution_too() {
        let names = vec!["Users".to_string(), ".SSH".to_string(), "x".to_string()];
        assert!(sensitive_in_names(&names).is_some());
    }

    #[cfg(windows)]
    #[test]
    fn display_strips_verbatim_prefix_and_uses_forward_slashes() {
        assert_eq!(display(Path::new(r"\\?\C:\a\b")), "C:/a/b");
        assert_eq!(display(Path::new(r"\\?\C:\")), "C:/");
        assert_eq!(display(Path::new(r"\\?\UNC\srv\share\x")), "//srv/share/x");
    }

    #[test]
    fn rule2_identities_that_are_zero_or_unstable_are_refused() {
        let ok = |s: &str| -> io::Result<(String, bool)> { Ok((s.to_string(), false)) };
        let zero = || -> io::Result<(String, bool)> { Ok(("win:1:0".to_string(), true)) };
        assert_eq!(
            judge_identity(ok("win:1:5"), ok("win:1:5")),
            Ok("win:1:5".into())
        );
        assert!(judge_identity(zero(), zero()).unwrap_err().contains("zero"));
        assert!(
            judge_identity(ok("win:1:5"), zero())
                .unwrap_err()
                .contains("zero")
        );
        assert!(
            judge_identity(ok("win:1:5"), ok("win:1:6"))
                .unwrap_err()
                .contains("different identity")
        );
        let failed = || -> io::Result<(String, bool)> { Err(io::Error::other("no")) };
        assert!(
            judge_identity(failed(), ok("a"))
                .unwrap_err()
                .contains("could not be read")
        );
        // A real folder has a stable identity that is not zero.
        let d = tempfile::tempdir().unwrap();
        assert!(stable_identity(d.path()).is_ok());
    }

    #[test]
    fn rule2_fat_exfat_and_unknown_filesystems_cannot_hold_a_grant() {
        for t in [
            "FAT", "FAT32", "exFAT", "vfat", "msdos", "exfat", "fat16", "pcfs",
        ] {
            assert_eq!(fs_kind(t), FsKind::Fat, "{t}");
        }
        for t in ["", "  ", "fuseblk", "fuse"] {
            assert_eq!(fs_kind(t), FsKind::Unknown, "{t:?}");
        }
        for t in [
            "NTFS", "ReFS", "apfs", "ext4", "btrfs", "xfs", "zfs", "nfs", "smbfs",
        ] {
            assert_eq!(fs_kind(t), FsKind::Fine, "{t}");
        }
        let d = tempfile::tempdir().unwrap();
        // The real volume of the temporary folder is accepted.
        assert_eq!(check_grantable_volume(d.path()), Ok(()));
        test_hook::pretend_fs_type(Some("exFAT"));
        let fat = check_grantable_volume(d.path());
        test_hook::pretend_fs_type(Some(""));
        let unknown = check_grantable_volume(d.path());
        test_hook::pretend_fs_type(None);
        assert!(fat.unwrap_err().contains("FAT or exFAT"));
        assert!(
            unknown
                .unwrap_err()
                .contains("could not tell what kind of drive")
        );
    }

    #[test]
    fn a_home_too_short_to_stand_for_is_left_as_it_is_and_case_counts_where_it_does() {
        let text = "see /Home/me/a and /home/me/b";
        assert_eq!(tilde_on(false, "see /x/a", Path::new("/x")), "see /x/a");
        assert_eq!(
            tilde_on(false, text, Path::new("/home/me")),
            "see /Home/me/a and ~/b"
        );
        assert_eq!(
            tilde_on(true, text, Path::new("/home/me")),
            "see ~/a and ~/b"
        );
    }

    #[cfg(windows)]
    #[test]
    fn a_drive_letter_with_no_slash_after_it_is_no_path() {
        assert!(parse("//?/C:", None).is_ok());
        let why = parse("//?/C:folder", None).unwrap_err();
        assert!(why.ends_with("is not a valid path."), "{why}");
    }
}

/// Section 5 and PRIVACY.md: `text` for the AI with the user's home folder
/// written as `~`. A path is rewritten only where it starts at the start of
/// the text, after a space or an opening quote or bracket, and where the
/// home folder ends there or goes on with `/`, so `C:/Users/ann2` is left
/// alone when the home folder is `C:/Users/ann`. Letter case is ignored on
/// Windows and macOS, whose file names ignore it by default. A home folder
/// that is the root of a drive is never rewritten.
pub fn home_as_tilde(text: &str, home: &Path) -> String {
    // A home folder given by its short (8.3) name is also written in full
    // in the text Galamay makes, so both spellings are rewritten.
    let full = full_form(home);
    let text = tilde_for(text, &full);
    if full == home {
        text
    } else {
        tilde_for(&text, home)
    }
}

fn tilde_for(text: &str, home: &Path) -> String {
    tilde_on(cfg!(any(windows, target_os = "macos")), text, home)
}

/// [`tilde_for`] on a system that takes no notice of letter case (`folds`),
/// or does.
fn tilde_on(folds: bool, text: &str, home: &Path) -> String {
    let shown = display_full(home);
    let shown = shown.trim_end_matches('/');
    let home: Vec<char> = shown.chars().collect();
    if !shown.contains('/') || home.len() < 3 {
        return text.to_owned();
    }
    // Where the system takes no notice of letter case, so does this.
    let same = |a: char, b: char| a == b || (folds && a.to_lowercase().eq(b.to_lowercase()));
    let opens = |c: char| c.is_whitespace() || "\"'`([{<".contains(c);
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < chars.len() {
        let starts_here = i == 0 || opens(chars[i - 1]);
        let matches = starts_here
            && chars.len() - i >= home.len()
            && chars[i..i + home.len()]
                .iter()
                .zip(&home)
                .all(|(a, b)| same(*a, *b));
        if matches {
            let rest = &chars[i + home.len()..];
            let ends = match rest {
                [] => true,
                [c, ..] if *c == '/' || c.is_whitespace() || "\"'`)]}>".contains(*c) => true,
                [c] if ".,;:!?".contains(*c) => true,
                [c, d, ..]
                    if ".,;:!?".contains(*c) && (d.is_whitespace() || "\"'`)]}>".contains(*d)) =>
                {
                    true
                }
                _ => false,
            };
            if ends {
                out.push('~');
                i += home.len();
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// A result body for the AI with the home folder written as `~`
/// ([`home_as_tilde`]). The content an `fs.read` returns is the user's
/// data and is never changed: only its first line, written by Galamay, is.
pub fn result_body_for_ai(tool: &str, ok: bool, body: &str, home: &Path) -> String {
    if tool == "fs.read" && ok {
        if let Some((head, content)) = body.split_once('\n') {
            return format!("{}\n{content}", home_as_tilde(head, home));
        }
    }
    home_as_tilde(body, home)
}

#[cfg(test)]
mod tilde_tests {
    use super::{home_as_tilde, result_body_for_ai};
    use std::path::Path;

    #[cfg(windows)]
    const HOME: &str = r"C:\Users\Ann";
    #[cfg(windows)]
    const H: &str = "C:/Users/Ann";
    #[cfg(not(windows))]
    const HOME: &str = "/home/ann";
    #[cfg(not(windows))]
    const H: &str = "/home/ann";

    fn t(text: &str) -> String {
        home_as_tilde(text, Path::new(HOME))
    }

    #[test]
    fn the_home_folder_and_paths_inside_it_become_tilde() {
        assert_eq!(t(H), "~");
        assert_eq!(t(&format!("{H}/a.txt")), "~/a.txt");
        assert_eq!(
            t(&format!("Moved {H}/a.txt to {H}/b/c.txt.")),
            "Moved ~/a.txt to ~/b/c.txt."
        );
        assert_eq!(t(&format!("\"{H}/x\" (read only)")), "\"~/x\" (read only)");
        assert_eq!(t(&format!("{H}.")), "~.");
        assert_eq!(t(&format!("({H}/x)")), "(~/x)");
    }

    #[test]
    fn other_paths_stay_as_they_are() {
        for text in [
            format!("{H}2/a.txt"),
            format!("{H}.old/a.txt"),
            format!("{H}x"),
            format!("D:/backup{H}/a.txt"),
            format!("x{H}/a"),
            "C:/Windows/notepad.exe".to_owned(),
            "/etc/hosts".to_owned(),
            String::new(),
        ] {
            assert_eq!(t(&text), text);
        }
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn letter_case_is_ignored_where_file_names_ignore_it() {
        assert_eq!(t(&format!("{}/a.txt", H.to_uppercase())), "~/a.txt");
    }

    #[cfg(not(any(windows, target_os = "macos")))]
    #[test]
    fn letter_case_counts_where_file_names_differ_by_it() {
        assert_eq!(t("/HOME/ANN/a.txt"), "/HOME/ANN/a.txt");
    }

    #[test]
    fn a_home_at_the_root_of_a_drive_is_never_rewritten() {
        #[cfg(windows)]
        let root = r"C:\";
        #[cfg(not(windows))]
        let root = "/";
        let text = if cfg!(windows) { "C:/a.txt" } else { "/a.txt" };
        assert_eq!(home_as_tilde(text, Path::new(root)), text);
    }

    #[test]
    fn the_content_of_a_read_is_never_changed() {
        let body = format!("{H}/a.txt has 20 bytes in total.\nsee {H}/b.txt\n{H}");
        let out = result_body_for_ai("fs.read", true, &body, Path::new(HOME));
        assert_eq!(
            out,
            format!("~/a.txt has 20 bytes in total.\nsee {H}/b.txt\n{H}")
        );
        // A failed read is Galamay's own text.
        let out = result_body_for_ai(
            "fs.read",
            false,
            &format!("{H}/a is a folder."),
            Path::new(HOME),
        );
        assert_eq!(out, "~/a is a folder.");
    }
}

#[cfg(test)]
mod full_name_tests {
    use super::*;

    /// A temporary folder with `Long Folder Name/Another Long Folder/` and a
    /// file in it, the long path of the file, and the same file with a short
    /// (8.3) name for each part below the temporary folder (Windows makes
    /// `LONGFO~1`, `ANOTHE~1`, `FILEWI~1.TXT` for these names in a folder of
    /// its own). `None`, with a message, where the volume keeps no short
    /// names: then the short path names nothing.
    #[cfg(windows)]
    fn fixture() -> Option<(tempfile::TempDir, PathBuf, PathBuf, PathBuf)> {
        // The temporary folder itself may be given by a short name.
        let temp = fs::canonicalize(std::env::temp_dir()).unwrap();
        let temp = temp.to_str().unwrap().trim_start_matches(r"\\?\");
        let tmp = tempfile::Builder::new()
            .prefix("galamay-full-")
            .tempdir_in(temp)
            .unwrap();
        let base = tmp.path().to_path_buf();
        let dir = base.join("Long Folder Name").join("Another Long Folder");
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("file with a long name.txt");
        fs::write(&file, "x").unwrap();
        let short_file = base.join("LONGFO~1").join("ANOTHE~1").join("FILEWI~1.TXT");
        let same = fs::canonicalize(&short_file)
            .ok()
            .zip(fs::canonicalize(&file).ok())
            .is_some_and(|(a, b)| a == b);
        if !same {
            println!("SKIPPED: 8.3 short names are turned off on this volume");
            return None;
        }
        Some((tmp, dir, file, short_file))
    }

    #[cfg(windows)]
    #[test]
    fn the_short_and_the_full_name_of_a_folder_are_one_folder() {
        let Some((_tmp, dir, file, short_file)) = fixture() else {
            return;
        };
        let short_dir = short_file.parent().unwrap().to_path_buf();
        assert_ne!(short_dir, dir, "the fixture has a short spelling");
        assert!(is_within(&short_file, &dir));
        assert!(is_within(&file, &short_dir));
        assert!(is_within(&short_file, &short_dir));
        assert!(same_path(&short_file, &file));
        assert!(same_name(&short_file, &file));
        assert_eq!(full_form(&short_file), file);
        // A part below the short name that does not exist is kept as written.
        assert!(is_within(&short_dir.join("new").join("x.txt"), &dir));
        assert_eq!(
            full_form(&short_dir.join("new")),
            dir.join("new"),
            "the existing part is spelled in full, the new one stays"
        );
    }

    #[cfg(windows)]
    #[test]
    fn a_short_name_never_matches_another_folder() {
        let Some((tmp, dir, _file, short_file)) = fixture() else {
            return;
        };
        let short_dir = short_file.parent().unwrap().to_path_buf();
        // A sibling that shares the start of the name.
        let sibling = tmp
            .path()
            .join("Long Folder Name")
            .join("Another Long Folder 2");
        fs::create_dir_all(&sibling).unwrap();
        assert!(!is_within(&sibling, &short_dir));
        assert!(!is_within(&short_dir, &sibling));
        assert!(!is_within(&short_dir, &dir.join("deeper")));
        // A name that looks short but names nothing stays as written.
        let fake = tmp.path().join("FAKEFO~1").join("x");
        assert_eq!(full_form(&fake), fake);
        assert!(!is_within(&fake, &dir));
        // The parent is not inside the child.
        assert!(!is_within(dir.parent().unwrap(), &short_dir));
    }

    #[cfg(windows)]
    #[test]
    fn a_link_is_not_followed_to_find_a_full_name() {
        let Some((tmp, dir, _file, _short)) = fixture() else {
            return;
        };
        let real = tmp.path().join("Another Target Folder");
        fs::create_dir_all(&real).unwrap();
        fs::write(real.join("secret.txt"), "s").unwrap();
        let link = tmp.path().join("Link To Elsewhere");
        if std::os::windows::fs::symlink_dir(&real, &link).is_err() {
            println!("SKIPPED: a link could not be made here (no permission)");
            return;
        }
        // A link is kept as written, whatever it is called, and is never
        // taken for the folder it leads to.
        let short_link = tmp.path().join("LINKTO~1");
        assert_eq!(full_form(&short_link), short_link);
        assert_eq!(full_form(&link), link);
        assert!(!is_within(&link.join("secret.txt"), &real));
        assert!(!is_within(&real.join("secret.txt"), &link));
        assert!(!is_within(&link.join("secret.txt"), &dir));
    }

    #[cfg(windows)]
    #[test]
    fn a_drive_is_the_same_in_any_letter_case_and_in_its_verbatim_form() {
        let a = Path::new(r"c:\Users\x\a.txt");
        let root = Path::new(r"C:\Users\x");
        assert!(is_within(a, root));
        assert!(is_within(Path::new(r"\\?\C:\Users\x\a.txt"), root));
        assert!(is_within(a, Path::new(r"\\?\c:\Users\x")));
        assert!(same_path(Path::new(r"c:\Users\x"), root));
        assert!(!is_within(Path::new(r"D:\Users\x\a.txt"), root));
        // Names still compare exactly: the filesystem settled the case when
        // the path was resolved.
        assert!(!is_within(Path::new(r"C:\Users\X\a.txt"), root));
        assert!(!is_within(Path::new(r"C:\Users\xy\a.txt"), root));
    }

    #[test]
    fn a_stream_or_trailing_dots_and_spaces_do_not_hide_a_protected_name() {
        let hit = |names: &[&str]| {
            let v: Vec<String> = names.iter().map(|s| (*s).to_owned()).collect();
            sensitive_in_names(&v).is_some()
        };
        for names in [
            vec![".env:stream"],
            vec![".env::$DATA"],
            vec![".ENV "],
            vec![".env."],
            vec![".ssh::$INDEX_ALLOCATION"],
            vec![".ssh. ."],
            vec!["x", ".SSH ", "id_rsa"],
            vec!["x", "id_rsa:hidden"],
            vec!["id_rsa. "],
            vec![".npmrc::$DATA"],
            vec![".env.local:x"],
            vec!["Google", "Chrome", "User Data. "],
        ] {
            // The browser profile case needs its parent names; the rest hit
            // on their own.
            if names.last() == Some(&"User Data. ") {
                assert!(hit(&["google chrome", "User Data. "]), "{names:?}");
            } else {
                assert!(hit(&names), "{names:?}");
            }
        }
        for names in [
            vec!["notes.txt"],
            vec!["env"],
            vec!["envx:stream"],
            vec!["ssh"],
            vec!["a.txt. "],
        ] {
            assert!(!hit(&names), "{names:?}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_home_folder_given_by_a_short_name_still_becomes_a_tilde() {
        let Some((_tmp, dir, file, short_file)) = fixture() else {
            return;
        };
        let short_dir = short_file.parent().unwrap().to_path_buf();
        let long_text = format!("Read {}.", display_full(&file));
        // The home folder in its short form, the text in its full form.
        assert_eq!(
            home_as_tilde(&long_text, &short_dir),
            "Read ~/file with a long name.txt."
        );
        // The text written with the home folder's short name is rewritten too.
        assert_eq!(
            home_as_tilde(&format!("Read {}.", display_full(&short_file)), &short_dir),
            "Read ~/FILEWI~1.TXT."
        );
        // A home folder that only starts alike is left alone.
        let other = format!("Read {}2/x.", display_full(&dir));
        assert_eq!(home_as_tilde(&other, &short_dir), other);
    }
}

#[cfg(test)]
mod edge_tests {
    use super::*;

    fn sensitive(path: &str) -> bool {
        sensitive_reason(Path::new(path)).is_some()
    }

    #[test]
    fn a_user_data_folder_is_a_profile_only_under_a_browser() {
        for p in [
            "/u/Local/Google/Chrome SxS/User Data/x",
            "/u/Local/Chromium/User Data",
            "/u/Local/Microsoft/Edge Beta/User Data",
            "/Users/u/Library/Application Support/Chromium/Default",
            "/Users/u/Library/Application Support/BraveSoftware/x",
            "/Users/u/Library/Application Support/Google/Chrome Canary",
            "/home/u/.config/microsoft-edge-dev/Default",
            "/home/u/.config/BraveSoftware/Brave-Browser",
            "/home/u/.config/mozilla/firefox/x.default",
        ] {
            assert!(sensitive(p), "{p}");
        }
        for p in [
            "/u/Projects/game/User Data/save.bin",
            "User Data",
            "/u/Library/Application Support/Google/Drive",
            "/u/Library/Application Support/Editor/Chrome",
            "/u/Library/Google/Chrome/x",
            "/home/u/.config/editor/settings.json",
            "/home/u/.config/google/x",
            "/u/firefox/notes.txt",
            "/u/BraveSoftware/x",
        ] {
            assert!(!sensitive(p), "{p}");
        }
    }

    #[test]
    fn a_browser_profile_of_a_packaged_browser_is_protected_too() {
        for p in [
            "/home/u/snap/chromium/common/chromium/Default/Login Data",
            "/home/u/.var/app/org.chromium.Chromium/config/chromium/Default",
            "/home/u/.var/app/com.google.Chrome/config/google-chrome/Default",
        ] {
            assert!(sensitive(p), "{p}");
        }
    }

    #[test]
    fn a_path_is_never_inside_a_folder_of_another_drive_or_of_no_drive() {
        #[cfg(windows)]
        {
            let root = Path::new(r"C:\data");
            assert!(!is_within(Path::new(r"data\a.txt"), root));
            assert!(!is_within(Path::new(r"\data\a.txt"), root));
            // Two devices are two places, whatever follows.
            let dev = Path::new(r"\\.\DeviceOne\data");
            assert!(!is_within(Path::new(r"\\.\DeviceTwo\data\a"), dev));
            assert!(is_within(Path::new(r"\\.\DEVICEONE\data\a"), dev));
            let vol = Path::new(r"\\?\VolumeOne\data");
            assert!(!is_within(Path::new(r"\\?\VolumeTwo\data\a"), vol));
            assert!(is_within(Path::new(r"\\?\volumeone\data\a"), vol));
            assert_eq!(volume_of(Path::new(r"data\a.txt")), None);
            // An administrative share is not the drive it shows.
            assert!(!is_within(Path::new(r"\\?\UNC\localhost\C$\data\a"), root));
        }
        #[cfg(not(windows))]
        assert!(!is_within(Path::new("data/a"), Path::new("/data")));
    }

    #[cfg(windows)]
    #[test]
    fn a_path_for_talking_to_the_system_has_no_trailing_slash() {
        assert_eq!(display_raw(Path::new(r"\\?\UNC\srv\share\")), "//srv/share");
        assert_eq!(display_raw(Path::new(r"\\?\C:\data\")), "C:/data");
        assert_eq!(display_raw(Path::new(r"\\?\C:\")), "C:/");
        assert_eq!(
            display_full(Path::new(r"\\?\UNC\srv\share\")),
            "//srv/share"
        );
    }

    #[cfg(windows)]
    #[test]
    fn a_home_folder_that_is_not_valid_unicode_cannot_be_written_as_tilde() {
        use std::os::windows::ffi::OsStringExt;
        let mut wide: Vec<u16> = r"C:\Users\x".encode_utf16().collect();
        wide.push(0xD800);
        let home = PathBuf::from(std::ffi::OsString::from_wide(&wide));
        let e = parse("~/a.txt", Some(&home)).unwrap_err();
        assert!(e.contains("not valid Unicode"), "{e}");
        assert!(e.contains("full path"), "{e}");
        // A full path does not need the home folder at all.
        assert!(parse("C:/x/a.txt", Some(&home)).is_ok());
    }

    #[cfg(windows)]
    #[test]
    fn odd_prefixes_are_refused_and_never_read_as_a_drive() {
        for (p, why) in [
            (r"\\?\C:data", "not a valid path"),
            (r"\\?\", "special Windows form"),
            (r"\\?\UNC", "special Windows form"),
            (r"\\?\UNC\srv", "not a valid network path"),
            ("///\u{e9}", "not a valid network path"),
            ("//./", "device path"),
            ("//.", "device path"),
            ("//?/", "special Windows form"),
            ("//??/C:/x", "device path"),
            ("//../share/x", "not a valid network path"),
            ("//srv/../x", "not a valid network path"),
            ("//srv/./x", "not a valid network path"),
            ("//./share/x", "device path"),
            ("//srv/?/x", "not a valid network path"),
            ("//se|rver/share/x", "does not allow"),
            ("//srv/sh*re/x", "does not allow"),
            ("//srv/CON/x", "reserved"),
            ("//srv./share/x", "ends with a dot"),
            (r"\\?\UNC\srv\share \x", "ends with a dot or a space"),
            ("1:/x", "not a full path"),
            ("\u{e9}:/x", "not a full path"),
        ] {
            let e = parse(p, None).unwrap_err();
            assert!(e.contains(why), "{p:?}: {e}");
        }
    }

    #[test]
    fn a_folder_whose_identity_cannot_be_read_is_not_granted() {
        let d = tempfile::tempdir().unwrap();
        test_hook::fail_under(Some(d.path().to_path_buf()));
        let refused = stable_identity(d.path());
        let same = same_entry(d.path(), d.path());
        let inside = inside_by_identity(d.path(), d.path());
        test_hook::fail_under(None);
        let e = refused.unwrap_err();
        assert!(e.contains("cannot grant"), "{e}");
        assert!(e.contains("could not be read"), "{e}");
        // Unknown is never read as "the same" or as "not inside".
        assert!(!same);
        assert!(inside.is_err());
    }

    #[test]
    fn a_folder_that_vanished_is_not_granted_for_want_of_its_drive_type() {
        let d = tempfile::tempdir().unwrap();
        let gone = d.path().join("gone").join("deeper");
        // Either the volume of the nearest folder is found, or the grant is
        // refused with the reason; a vanished folder is never a FAT verdict.
        if let Err(e) = check_grantable_volume(&gone) {
            assert!(e.contains("could not tell what kind of drive"), "{e}");
            assert!(!e.contains("FAT or exFAT drive (most"), "{e}");
        }
    }

    #[test]
    fn a_filesystem_named_umsdos_keeps_no_identity() {
        assert_eq!(fs_kind(" umsdos "), FsKind::Fat);
        assert_eq!(fs_kind("iso9660"), FsKind::Fine);
    }

    #[test]
    fn walking_the_folders_of_a_path_skips_files_and_names_that_do_not_exist() {
        let d = tempfile::tempdir().unwrap();
        let top = fs::canonicalize(d.path()).unwrap();
        fs::create_dir(top.join("a")).unwrap();
        fs::write(top.join("a").join("f.txt"), "x").unwrap();
        let path = top.join("a").join("f.txt").join("under").join("more");
        let mut seen = Vec::new();
        walk_folders(&path, |p, _| {
            seen.push(p.to_path_buf());
            false
        })
        .unwrap();
        assert_eq!(seen.first(), Some(&top.join("a")));
        assert!(seen.contains(&top));
        assert!(inside_by_identity(&path, &top).unwrap());
        assert!(!inside_by_identity(&top, &top.join("a")).unwrap());
        // A folder that is not there cannot be compared against.
        assert!(inside_by_identity(&path, &top.join("nothing")).is_err());
        // A relative path ends without looking at an empty name.
        let mut relative = 0;
        walk_folders(Path::new("no-such-name-here/x"), |_, _| {
            relative += 1;
            false
        })
        .unwrap();
        assert_eq!(relative, 0);
    }

    #[cfg(windows)]
    #[test]
    fn a_parent_that_cannot_be_checked_is_an_error_and_not_skipped() {
        let d = tempfile::tempdir().unwrap();
        // A name the system refuses to look up, which is not "does not exist".
        let bad = d.path().join("a<b").join("x");
        let got = walk_folders(&bad, |_, _| false);
        match got {
            Err(e) => assert!(!is_missing(&e), "{e}"),
            Ok(()) => panic!("an unreadable part was skipped"),
        }
        assert!(inside_by_identity(&bad, d.path()).is_err());
    }
}

/// A drive that is not there.
#[cfg(test)]
#[cfg(windows)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod drive_tests {
    use super::*;

    #[test]
    fn a_long_form_without_a_folder_after_the_drive_is_no_path() {
        let e = parse("//?/C:x", None).unwrap_err();
        assert!(e.contains("is not a valid path"), "{e}");
    }

    #[test]
    fn a_drive_that_is_not_there_is_named() {
        let Some(letter) = ('D'..='Z').find(|l| fs::metadata(format!("{l}:/")).is_err()) else {
            return;
        };
        let e = resolve(&parse(&format!("{letter}:/x"), None).unwrap()).unwrap_err();
        assert!(e.contains("cannot be reached"), "{e}");
    }
}

#[cfg(test)]
mod coverage_tests {
    use super::*;

    #[test]
    fn what_the_system_calls_a_file_is_written_as_one_text_each() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("f");
        fs::write(&p, "x").unwrap();
        let (text, zero) = id_of(file_id::FileId::new_inode(3, 7), &p);
        assert!(text.starts_with("unix:3:7:"), "{text}");
        assert!(!zero);
        // A file that is gone has no time of birth to tell it by.
        let (text, zero) = id_of(file_id::FileId::new_inode(3, 0), &d.path().join("gone"));
        assert_eq!((text.as_str(), zero), ("unix:3:0:", true));
        assert_eq!(
            id_of(file_id::FileId::new_low_res(1, 2), &p),
            ("win:1:2".to_string(), false)
        );
        assert!(id_of(file_id::FileId::new_low_res(1, 0), &p).1);
        assert_eq!(
            id_of(file_id::FileId::new_high_res(1, 2), &p),
            ("winx:1:2".to_string(), false)
        );
        assert!(id_of(file_id::FileId::new_high_res(1, 0), &p).1);
    }

    /// A resolved path never goes back up out of a folder that is not there,
    /// and the top has nothing above it.
    #[test]
    fn two_dots_are_followed_in_folders_that_exist_only() {
        let d = tempfile::tempdir().unwrap();
        let base = fs::canonicalize(d.path()).unwrap();
        fs::create_dir(base.join("sub")).unwrap();
        let below = |root: &Path, comps: &[&str]| {
            resolve(&Parsed {
                root: root.to_path_buf(),
                comps: comps.iter().map(|c| (*c).to_string()).collect(),
            })
        };
        let out = below(&base, &["sub", "..", "new"]).unwrap();
        assert_eq!(out.path, base.join("new"));
        assert_eq!(out.missing, 1);
        let not = below(&base, &["none", "..", "sub"])
            .map(|r| r.path)
            .unwrap_err();
        assert!(not.contains("back out with `..`"), "{not}");
        let top = base.ancestors().last().unwrap();
        let out = below(top, &[".."]).unwrap();
        assert!(same_entry(&out.path, top), "{:?}", out.path);
    }

    #[test]
    fn only_a_browser_profile_is_protected_by_these_names() {
        let protected = |p: &str| {
            let names: Vec<String> = p.split('/').map(str::to_string).collect();
            sensitive_in_names(&names).is_some()
        };
        for p in [
            "h/.config/chromium",
            "h/.var/app/x/config/chromium",
            "h/snap/chromium/common/chromium",
        ] {
            assert!(protected(p), "{p}");
        }
        for p in [
            "h/config/chromium",
            "h/chromium/other/chromium",
            "h/chromium/common/other",
        ] {
            assert!(!protected(p), "{p}");
        }
    }

    #[test]
    fn the_home_folder_is_written_as_a_tilde_where_the_path_ends_there() {
        let d = tempfile::tempdir().unwrap();
        let home = d.path().join("home");
        let shown = display_full(&home);
        let h = shown.trim_end_matches('/');
        for after in ["", "/a", " b", ")", ".", ". c", ".) ", "!\t", "?]"] {
            assert_eq!(
                tilde_for(&format!("in {h}{after}"), &home),
                format!("in ~{after}"),
                "{after:?}"
            );
        }
        for after in ["x", ".x", "..", "-old"] {
            let text = format!("in {h}{after}");
            assert_eq!(tilde_for(&text, &home), text, "{after:?}");
        }
        // Too short, or no folder at all: nothing is replaced.
        let top = d.path().ancestors().last().unwrap();
        for home in [top, Path::new("relative")] {
            let text = format!("in {}", home.display());
            assert_eq!(tilde_for(&text, home), text);
        }
    }

    #[test]
    fn a_read_result_of_one_line_is_written_with_the_tilde_too() {
        let d = tempfile::tempdir().unwrap();
        let home = d.path().join("home");
        let h = display_full(&home);
        let h = h.trim_end_matches('/');
        let line = format!("{h}/a is empty.");
        assert_eq!(
            result_body_for_ai("fs.read", true, &line, &home),
            "~/a is empty."
        );
        let body = format!("{line}\n{h}/b");
        assert_eq!(
            result_body_for_ai("fs.read", true, &body, &home),
            format!("~/a is empty.\n{h}/b")
        );
    }

    #[cfg(windows)]
    #[test]
    fn a_drive_form_with_more_after_the_colon_is_no_path() {
        let not = parse("//?/C:more/x", None).map(|p| p.root).unwrap_err();
        assert!(not.contains("is not a valid path"), "{not}");
    }

    /// A short name is made long where the entry is there, and left as it is
    /// for a link, so that the link is still seen as one.
    #[cfg(windows)]
    #[test]
    fn a_name_with_a_tilde_keeps_the_name_it_has_when_it_is_the_long_one() {
        let d = tempfile::tempdir().unwrap();
        let base = fs::canonicalize(d.path()).unwrap();
        fs::write(base.join("a~1.txt"), "x").unwrap();
        fs::create_dir(base.join("target")).unwrap();
        crate::test_link::dir_link(&base.join("l~1"), &base.join("target"));
        for name in ["a~1.txt", "l~1", "none~1"] {
            assert_eq!(full_form(&base.join(name)), base.join(name), "{name}");
        }
    }
}
