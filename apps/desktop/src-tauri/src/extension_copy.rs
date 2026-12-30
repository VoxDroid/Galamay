//! The browser extension the packages carry, copied into Galamay's data folder,
//! so that a browser can load it unpacked from a place that stays and that
//! every update of the app brings up to date.
//!
//! The copy is made beside the folder and then swapped in, so a browser never
//! reads half of one. Links are never followed, and nothing outside the data
//! folder is written or removed. The data folder is closed to the AI's file
//! tools; a command still runs with the user's rights (SECURITY.md).

use std::collections::BTreeMap;
use std::fs::{self, File};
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
    let data_dir = std::path::absolute(data_dir).unwrap_or(data_dir.to_path_buf());
    let problem = update(source, &data_dir, rename).is_err();
    let folder = data_dir.join(FOLDER);
    let version = version_in(&folder);
    ExtensionCopy {
        folder: version.is_some().then_some(folder),
        version,
        problem,
    }
}

// Chains, not `?`: every step's failure ends the same way.
fn update(source: &Path, data_dir: &Path, rename: Rename<'_>) -> io::Result<()> {
    packaged(source).and_then(|files| {
        fs::create_dir_all(data_dir)
            .and_then(|()| lock(&data_dir.join(LOCK)))
            // Held by another Galamay on this data folder, it writes it now.
            .and_then(|held| held.map_or(Ok(()), |_lock| refresh(data_dir, &files, rename)))
    })
}

fn refresh(data_dir: &Path, files: &Files, rename: Rename<'_>) -> io::Result<()> {
    let (target, staging, outgoing) = (
        data_dir.join(FOLDER),
        data_dir.join(STAGING),
        data_dir.join(OUTGOING),
    );
    // What a start that was cut off left behind.
    remove(&staging)
        .and_then(|()| remove(&outgoing))
        .and_then(|()| {
            if holds(&target, files) {
                return Ok(());
            }
            write(&staging, files).and_then(|()| swap(&target, &staging, &outgoing, rename))
        })
}

/// Puts `staging` where `target` is; on failure the earlier one stays.
fn swap(target: &Path, staging: &Path, outgoing: &Path, rename: Rename<'_>) -> io::Result<()> {
    let had = fs::symlink_metadata(target).is_ok();
    let aside = if had {
        patiently(rename, target, outgoing)
    } else {
        Ok(())
    };
    aside.and_then(|()| {
        patiently(rename, staging, target)
            .or_else(|e| {
                let back = if had {
                    patiently(rename, outgoing, target)
                } else {
                    Ok(())
                };
                back.and(Err(e))
            })
            // Left for the next start if something holds it.
            .map(|()| drop(remove(outgoing)))
    })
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
    let cleared = if fs::symlink_metadata(path).is_ok_and(|m| !m.is_file()) {
        remove(path)
    } else {
        Ok(())
    };
    cleared
        .and_then(|()| {
            File::options()
                .write(true)
                .create(true)
                .truncate(false)
                .open(path)
        })
        .and_then(|file| {
            file.try_lock().map_err(io::Error::from).map_or_else(
                |e| {
                    (e.kind() == io::ErrorKind::WouldBlock)
                        .then_some(None)
                        .ok_or(e)
                },
                |()| Ok(Some(file)),
            )
        })
}

/// The files of `root` by their place in it, and whether something else lies
/// there too: a link, which is not followed.
fn tree(root: &Path) -> io::Result<(Files, bool)> {
    let mut files = Files::new();
    let mut other = false;
    let mut folders = vec![PathBuf::new()];
    while let Some(folder) = folders.pop() {
        fs::read_dir(root.join(&folder)).and_then(|mut entries| {
            entries.try_for_each(|entry| {
                entry.and_then(|entry| {
                    let place = folder.join(entry.file_name());
                    entry.file_type().and_then(|kind| {
                        if kind.is_file() {
                            return fs::read(entry.path()).map(|bytes| {
                                files.insert(place, bytes);
                            });
                        }
                        if kind.is_dir() {
                            folders.push(place);
                        } else {
                            other = true;
                        }
                        Ok(())
                    })
                })
            })
        })?;
    }
    Ok((files, other))
}

/// What the copy is made of: the packaged files, with a manifest that says
/// where the copy came from. The extension reads that to know that loading
/// itself again brings the app's newer one.
fn packaged(source: &Path) -> io::Result<Files> {
    tree(source).and_then(|(mut files, _)| {
        let manifest = files.entry(PathBuf::from(MANIFEST)).or_default();
        let mut json: serde_json::Value = serde_json::from_slice(manifest)?;
        let version = json
            .get("version")
            .and_then(serde_json::Value::as_str)
            .ok_or(io::ErrorKind::InvalidData)?;
        let name = format!("{version} (from the Galamay app)");
        json["version_name"] = name.into();
        *manifest = format!("{json:#}").into_bytes();
        Ok(files)
    })
}

/// Whether `target` is a real folder with exactly these files.
fn holds(target: &Path, files: &Files) -> bool {
    fs::symlink_metadata(target).is_ok_and(|m| m.is_dir())
        && tree(target).is_ok_and(|(there, other)| !other && there == *files)
}

fn write(folder: &Path, files: &Files) -> io::Result<()> {
    files.iter().try_for_each(|(place, bytes)| {
        let path = folder.join(place);
        fs::create_dir_all(path.parent().unwrap_or(folder)).and_then(|()| fs::write(&path, bytes))
    })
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
    real.then(|| fs::read(&manifest).ok())
        .flatten()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .and_then(|json| {
            json.get("version")
                .and_then(serde_json::Value::as_str)
                .filter(|v| !v.is_empty() && v.len() <= 64)
                .map(str::to_owned)
        })
}

#[cfg(test)]
#[path = "extension_copy_tests.rs"]
mod tests;
