//! The browser extension the packages carry, copied into Galamay's data folder,
//! so that a browser can load it unpacked from a place that stays and that
//! every update of the app brings up to date.
//!
//! The copy is made beside the folder and then swapped in, so a browser never
//! reads half of one. Links are never followed, and nothing outside the data
//! folder is written or removed. The data folder is closed to the AI's file
//! tools; a command still runs with the user's rights (SECURITY.md).

use std::collections::BTreeMap;
use std::fs::{self, File, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The folder the user loads in the browser, inside the data folder.
pub const FOLDER: &str = "browser-extension";
const STAGING: &str = ".browser-extension.new";
const OUTGOING: &str = ".browser-extension.old";
const LOCK: &str = ".browser-extension.lock";
const MANIFEST: &str = "manifest.json";

/// Said when the folder could not be written.
pub const PROBLEM: &str = "Galamay could not write the browser extension's folder. Check that the disk is not full or read-only, then start Galamay again.";

/// What there is to load in the browser.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExtensionCopy {
    /// The folder, when a whole copy lies in it.
    pub folder: Option<PathBuf>,
    /// The version of that copy, as its manifest says.
    pub version: Option<String>,
    /// The copy this app carries could not be written there.
    pub problem: bool,
}

type Files = BTreeMap<PathBuf, Vec<u8>>;
type Rename<'a> = &'a dyn Fn(&Path, &Path) -> io::Result<()>;

/// Brings the copy in `data_dir` up to what `source` holds. With no extension
/// in `source`, as in a developer's build, nothing happens.
pub fn sync(source: &Path, data_dir: &Path) -> ExtensionCopy {
    sync_with(source, data_dir, &|from, to| fs::rename(from, to))
}

fn sync_with(source: &Path, data_dir: &Path, rename: Rename<'_>) -> ExtensionCopy {
    if !source.join(MANIFEST).is_file() {
        return ExtensionCopy::default();
    }
    let data_dir = std::path::absolute(data_dir).unwrap_or_else(|_| data_dir.to_path_buf());
    let problem = update(source, &data_dir, rename).is_err();
    let folder = data_dir.join(FOLDER);
    let version = version_in(&folder);
    ExtensionCopy {
        folder: version.is_some().then_some(folder),
        version,
        problem,
    }
}

fn update(source: &Path, data_dir: &Path, rename: Rename<'_>) -> io::Result<()> {
    let files = packaged(source)?;
    fs::create_dir_all(data_dir)?;
    let Some(_lock) = lock(&data_dir.join(LOCK))? else {
        // Another Galamay on this data folder is writing it now.
        return Ok(());
    };
    let (target, staging, outgoing) = (
        data_dir.join(FOLDER),
        data_dir.join(STAGING),
        data_dir.join(OUTGOING),
    );
    // What a start that was cut off left behind.
    remove(&staging)?;
    remove(&outgoing)?;
    if holds(&target, &files) {
        return Ok(());
    }
    write(&staging, &files)?;
    let had = fs::symlink_metadata(&target).is_ok();
    if had {
        patiently(rename, &target, &outgoing)?;
    }
    if let Err(e) = patiently(rename, &staging, &target) {
        if had {
            patiently(rename, &outgoing, &target)?;
        }
        return Err(e);
    }
    // Left for the next start if something holds it.
    let _ = remove(&outgoing);
    Ok(())
}

/// A virus scanner or an indexer can hold a new file for a moment.
fn patiently(rename: Rename<'_>, from: &Path, to: &Path) -> io::Result<()> {
    for _ in 0..4 {
        if rename(from, to).is_ok() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    rename(from, to)
}

/// The lock that keeps two starts from writing at once, or `None` while
/// another holds it. A link in its place is taken away, not followed.
fn lock(path: &Path) -> io::Result<Option<File>> {
    if fs::symlink_metadata(path).is_ok_and(|m| !m.is_file()) {
        remove(path)?;
    }
    let file = File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(e)) => Err(e),
    }
}

/// The files of `root` by their place in it, and whether something else lies
/// there too: a link, which is not followed.
fn tree(root: &Path) -> io::Result<(Files, bool)> {
    let mut files = Files::new();
    let mut other = false;
    let mut folders = vec![PathBuf::new()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(root.join(&folder))? {
            let entry = entry?;
            let kind = entry.file_type()?;
            let place = folder.join(entry.file_name());
            if kind.is_dir() {
                folders.push(place);
            } else if kind.is_file() {
                files.insert(place, fs::read(entry.path())?);
            } else {
                other = true;
            }
        }
    }
    Ok((files, other))
}

/// What the copy is made of: the packaged files, with a manifest that says
/// where the copy came from. The extension reads that to know that loading
/// itself again brings the app's newer one.
fn packaged(source: &Path) -> io::Result<Files> {
    let (mut files, _) = tree(source)?;
    let manifest = files.entry(PathBuf::from(MANIFEST)).or_default();
    let mut json: serde_json::Value = serde_json::from_slice(manifest)?;
    let version = json
        .get("version")
        .and_then(|v| v.as_str())
        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidData))?;
    let name = format!("{version} (from the Galamay app)");
    json["version_name"] = name.into();
    *manifest = serde_json::to_vec_pretty(&json)?;
    Ok(files)
}

/// Whether `target` is a real folder with exactly these files.
fn holds(target: &Path, files: &Files) -> bool {
    fs::symlink_metadata(target).is_ok_and(|m| m.is_dir())
        && tree(target).is_ok_and(|(there, other)| !other && there == *files)
}

fn write(folder: &Path, files: &Files) -> io::Result<()> {
    for (place, bytes) in files {
        let path = folder.join(place);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, bytes)?;
    }
    Ok(())
}

/// Removes what is at `path`. A link is removed itself, never what it names.
fn remove(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(m) if m.is_dir() => fs::remove_dir_all(path),
        // A file, or a link: to a folder, Windows removes it as one.
        Ok(_) => fs::remove_file(path).or_else(|_| fs::remove_dir(path)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

/// The version of the copy in `folder`, when it is a real folder with a
/// manifest of its own.
fn version_in(folder: &Path) -> Option<String> {
    let manifest = folder.join(MANIFEST);
    let real = fs::symlink_metadata(folder).is_ok_and(|m| m.is_dir())
        && fs::symlink_metadata(&manifest).is_ok_and(|m| m.is_file());
    let json: serde_json::Value =
        serde_json::from_slice(&real.then(|| fs::read(&manifest).ok())??).ok()?;
    let version = json.get("version")?.as_str()?;
    (!version.is_empty() && version.len() <= 64).then(|| version.to_owned())
}

#[cfg(test)]
#[path = "extension_copy_tests.rs"]
mod tests;
