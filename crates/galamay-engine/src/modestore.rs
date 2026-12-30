//! The approval mode's record (section 7, "Approval modes").
//!
//! `engine-mode.json` in the data folder holds the mode the engine starts
//! in, `bypass` as any other. A record that is missing starts the engine in
//! `manual`; one that cannot be read or is damaged does the same and gives a
//! warning (fail closed). Only the first start a data folder ever has may
//! write another mode there first ([`first_start`]). A change the extension
//! makes never writes a record higher than the one kept: only the app
//! chooses what a restart may start in.

use std::fs;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use galamay_protocol::wire::ApprovalMode;
use serde::{Deserialize, Serialize};

/// The file, in the engine's data folder, that holds the approval mode.
pub const MODE_FILE: &str = "engine-mode.json";

/// The version of the record's format.
const RECORD_VERSION: u32 = 1;

/// Longest record read, in bytes; a longer file is damaged.
const MAX_RECORD_BYTES: u64 = 4096;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RecordFile {
    version: u32,
    mode: ApprovalMode,
}

/// Whether there is surely nothing at `path`, not even a link. What cannot
/// be looked at counts as there.
pub(crate) fn never_there(path: &Path) -> bool {
    fs::symlink_metadata(path).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
}

/// Writes `mode` as the record of a data folder that is used for the first
/// time, unless it holds one already. Called before anything is made there,
/// with `mode` above `manual`; a warning when it could not be written, and
/// the engine then starts in `manual`.
pub(crate) fn first_start(data_dir: &Path, mode: ApprovalMode) -> Option<String> {
    let path = data_dir.join(MODE_FILE);
    // Anything of that name is left for `open` to judge.
    if !never_there(&path) {
        return None;
    }
    let store = ModeStore { path, stored: None };
    store.write(mode).err().map(|why| {
        format!(
            "The approval mode could not be saved ({why}). Galamay starts in Manual: every change asks for your approval."
        )
    })
}

#[derive(Debug)]
pub(crate) struct ModeStore {
    path: PathBuf,
    /// The mode a restart would start in. `None` when the record was not
    /// usable or was emptied, so the next change writes it.
    stored: Option<ApprovalMode>,
}

impl ModeStore {
    /// Reads the record. Returns the store, the mode to start in, and a
    /// warning when the record was there but could not be used.
    pub(crate) fn open(data_dir: &Path) -> (ModeStore, ApprovalMode, Option<String>) {
        let path = data_dir.join(MODE_FILE);
        let (stored, warning) = match read(&path) {
            Ok(mode) => (Some(mode.unwrap_or(ApprovalMode::Manual)), None),
            Err(why) => (
                None,
                Some(format!(
                    "The approval mode record {} could not be used ({why}). Galamay starts in Manual: every change asks for your approval.",
                    path.display()
                )),
            ),
        };
        let mode = stored.unwrap_or(ApprovalMode::Manual);
        (ModeStore { path, stored }, mode, warning)
    }

    /// What the record would hold after `mode` is chosen by the app
    /// (`by_app`) or by the extension. The app's choice is kept as it is;
    /// the extension's never above the record already kept, and a record
    /// this run cannot vouch for counts as `manual`.
    pub(crate) fn target(&self, mode: ApprovalMode, by_app: bool) -> ApprovalMode {
        if by_app {
            mode
        } else {
            mode.min(self.stored.unwrap_or(ApprovalMode::Manual))
        }
    }

    /// Stores what [`ModeStore::target`] says. Nothing is written when the
    /// record already says so.
    pub(crate) fn store(&mut self, mode: ApprovalMode, by_app: bool) -> Result<(), String> {
        let keep = self.target(mode, by_app);
        if self.stored == Some(keep) {
            return Ok(());
        }
        self.write(keep)?;
        self.stored = Some(keep);
        Ok(())
    }

    /// Empties the record, so the engine starts in `manual` with a warning.
    /// Used when a lower mode could not be written: a restart must never
    /// come back in a higher mode than the one chosen last. An empty file
    /// needs no room on a full disk, and a link is replaced, never followed.
    pub(crate) fn forget(&mut self) -> Result<(), String> {
        let emptied = match fs::symlink_metadata(&self.path) {
            // A folder is no record: a restart starts in Manual as it is.
            Ok(m) if m.is_dir() => Ok(()),
            Ok(m) if m.is_file() => fs::OpenOptions::new()
                .write(true)
                .truncate(true)
                .open(&self.path)
                .map(drop),
            // Nothing there, or a link, which is removed.
            _ => galamay_node::fault::at("modestore.clear", &self.path)
                .and_then(|()| fs::remove_file(&self.path))
                .or_else(missing_is_fine)
                .and_then(|()| fs::File::create_new(&self.path).map(drop))
                // With no folder to make it in, there is no record to read.
                .or_else(missing_is_fine),
        };
        emptied.map_err(|e| e.to_string())?;
        self.stored = None;
        Ok(())
    }

    /// The mode a restart would start in, as far as this run knows.
    /// `None` when the record may hold something this run did not write.
    pub(crate) fn on_restart(&self) -> Option<ApprovalMode> {
        self.stored
    }

    fn write(&self, mode: ApprovalMode) -> Result<(), String> {
        let body = serde_json::to_vec_pretty(&RecordFile {
            version: RECORD_VERSION,
            mode,
        })
        .map_err(std::io::Error::from);
        // A name no other write uses, created new, so two writers never
        // share a temporary file and none is followed through a link.
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let tmp = self.path.with_file_name(format!(
            "{MODE_FILE}.{}-{}.tmp",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let written = body
            .and_then(|body| {
                fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&tmp)
                    // The file is closed at the end of this step, before the
                    // rename.
                    .and_then(|mut f| f.write_all(&body).and_then(|()| f.sync_all()))
            })
            .and_then(|()| fs::rename(&tmp, &self.path));
        if written.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        written.map_err(|e| e.to_string())
    }
}

fn missing_is_fine(e: std::io::Error) -> std::io::Result<()> {
    if e.kind() == std::io::ErrorKind::NotFound {
        Ok(())
    } else {
        Err(e)
    }
}

/// The mode the record names, `None` when there is no record.
/// The record is opened once and read through that handle, at most one
/// byte past the limit.
fn read(path: &Path) -> Result<Option<ApprovalMode>, String> {
    let f = match fs::File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    // A device, or anything whose kind cannot be told, is no record.
    if !f.metadata().is_ok_and(|m| m.is_file()) {
        return Err("it is not a file".into());
    }
    let mut text = Vec::new();
    galamay_node::fault::at("modestore.read", path)
        .and_then(|()| f.take(MAX_RECORD_BYTES + 1).read_to_end(&mut text))
        .map_err(|e| e.to_string())?;
    if text.len() as u64 > MAX_RECORD_BYTES {
        return Err("it is too large to be a mode record".into());
    }
    let record: RecordFile =
        serde_json::from_slice(&text).map_err(|e| format!("it is damaged: {e}"))?;
    if record.version != RECORD_VERSION {
        return Err(format!(
            "it is of format version {}, which this Galamay does not know",
            record.version
        ));
    }
    Ok(Some(record.mode))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn reopen(d: &Path) -> (ApprovalMode, Option<String>) {
        let (_, mode, warning) = ModeStore::open(d);
        (mode, warning)
    }

    #[test]
    fn a_fresh_data_folder_starts_in_manual_without_a_warning() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(reopen(d.path()), (ApprovalMode::Manual, None));
    }

    #[test]
    fn manual_accept_edits_and_auto_survive_a_restart() {
        let d = tempfile::tempdir().unwrap();
        for mode in [
            ApprovalMode::AcceptEdits,
            ApprovalMode::Auto,
            ApprovalMode::Manual,
        ] {
            let (mut s, _, _) = ModeStore::open(d.path());
            s.store(mode, true).unwrap();
            assert_eq!(reopen(d.path()), (mode, None), "{mode:?}");
        }
    }

    #[test]
    fn a_record_that_cannot_be_used_starts_in_manual_with_a_warning() {
        let bodies: [&[u8]; 6] = [
            b"{not json",
            br#"{"version":1,"mode":"everything"}"#,
            br#"{"version":2,"mode":"auto"}"#,
            br#"{"version":1,"mode":"auto","extra":1}"#,
            b"",
            b"\xff\xfe",
        ];
        for body in bodies {
            let d = tempfile::tempdir().unwrap();
            fs::write(d.path().join(MODE_FILE), body).unwrap();
            let (mode, warning) = reopen(d.path());
            assert_eq!(mode, ApprovalMode::Manual);
            let warning = warning.unwrap();
            assert!(warning.contains("starts in Manual"), "{warning}");
        }
        let d = tempfile::tempdir().unwrap();
        fs::create_dir(d.path().join(MODE_FILE)).unwrap();
        assert_eq!(reopen(d.path()).0, ApprovalMode::Manual);
        let d = tempfile::tempdir().unwrap();
        fs::write(
            d.path().join(MODE_FILE),
            vec![b' '; MAX_RECORD_BYTES as usize + 1],
        )
        .unwrap();
        assert_eq!(reopen(d.path()).0, ApprovalMode::Manual);
    }

    #[test]
    fn after_an_unusable_record_the_next_choice_of_manual_is_written() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join(MODE_FILE), b"{not json").unwrap();
        let (mut s, mode, _) = ModeStore::open(d.path());
        assert_eq!(mode, ApprovalMode::Manual);
        assert_eq!(s.on_restart(), None);
        s.store(ApprovalMode::Manual, true).unwrap();
        assert_eq!(reopen(d.path()), (ApprovalMode::Manual, None));
        assert_eq!(s.on_restart(), Some(ApprovalMode::Manual));
    }

    /// What the extension chooses never raises the record above what the
    /// app last kept (M1).
    #[test]
    fn the_extension_never_writes_a_higher_record() {
        use ApprovalMode::*;
        for (app, ext, after) in [
            (Bypass, Auto, Auto),
            (Bypass, AcceptEdits, AcceptEdits),
            (Bypass, Manual, Manual),
            (Auto, AcceptEdits, AcceptEdits),
            (Auto, Manual, Manual),
            (AcceptEdits, Manual, Manual),
            (Auto, Bypass, Auto),
        ] {
            let d = tempfile::tempdir().unwrap();
            let (mut s, _, _) = ModeStore::open(d.path());
            s.store(app, true).unwrap();
            s.store(ext, false).unwrap();
            assert_eq!(reopen(d.path()), (after, None), "{app:?} then {ext:?}");
        }
        // A record this run cannot vouch for counts as manual.
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join(MODE_FILE), br#"{"version":1,"mode":"auto""#).unwrap();
        let (mut s, _, _) = ModeStore::open(d.path());
        s.store(Auto, false).unwrap();
        assert_eq!(reopen(d.path()), (Manual, None));
    }

    #[test]
    fn writes_leave_no_temporary_file_and_a_failed_one_is_cleaned_up() {
        let d = tempfile::tempdir().unwrap();
        let (mut s, _, _) = ModeStore::open(d.path());
        for m in [ApprovalMode::Auto, ApprovalMode::AcceptEdits] {
            s.store(m, true).unwrap();
        }
        let names = |d: &Path| -> Vec<String> {
            fs::read_dir(d)
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect()
        };
        assert_eq!(names(d.path()), [MODE_FILE]);
        // The record's place is taken by a folder: the write fails and its
        // temporary file is removed.
        fs::remove_file(d.path().join(MODE_FILE)).unwrap();
        fs::create_dir(d.path().join(MODE_FILE)).unwrap();
        fs::write(d.path().join(MODE_FILE).join("x"), "x").unwrap();
        assert!(s.store(ApprovalMode::Auto, true).is_err());
        assert_eq!(names(d.path()), [MODE_FILE]);
    }

    #[test]
    fn a_forgotten_record_starts_in_manual_and_the_next_choice_is_written() {
        let d = tempfile::tempdir().unwrap();
        let (mut s, _, _) = ModeStore::open(d.path());
        s.store(ApprovalMode::Bypass, true).unwrap();
        s.forget().unwrap();
        // Never nothing: an empty file, which reads as damaged.
        assert_eq!(fs::read(d.path().join(MODE_FILE)).unwrap(), b"");
        assert_eq!(reopen(d.path()).0, ApprovalMode::Manual);
        assert_eq!(s.on_restart(), None);
        s.store(ApprovalMode::Manual, true).unwrap();
        assert_eq!(reopen(d.path()), (ApprovalMode::Manual, None));
        // Where there was none, one is made.
        fs::remove_file(d.path().join(MODE_FILE)).unwrap();
        s.forget().unwrap();
        assert_eq!(fs::read(d.path().join(MODE_FILE)).unwrap(), b"");
        // A folder is no record and is left.
        fs::remove_file(d.path().join(MODE_FILE)).unwrap();
        fs::create_dir(d.path().join(MODE_FILE)).unwrap();
        s.forget().unwrap();
        assert!(d.path().join(MODE_FILE).is_dir());
        // With no data folder there is no record that could be read.
        let (mut s, _, _) = ModeStore::open(&d.path().join("gone"));
        s.forget().unwrap();
    }

    #[test]
    fn bypass_is_kept_across_a_restart() {
        let d = tempfile::tempdir().unwrap();
        let (mut s, _, _) = ModeStore::open(d.path());
        s.store(ApprovalMode::Bypass, true).unwrap();
        assert_eq!(reopen(d.path()), (ApprovalMode::Bypass, None));
        // After an unusable record, too.
        fs::write(d.path().join(MODE_FILE), b"{not json").unwrap();
        let (mut s, _, _) = ModeStore::open(d.path());
        s.store(ApprovalMode::Bypass, true).unwrap();
        assert_eq!(reopen(d.path()), (ApprovalMode::Bypass, None));
    }

    #[test]
    fn the_first_start_writes_its_mode_once() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(first_start(d.path(), ApprovalMode::Bypass), None);
        assert_eq!(reopen(d.path()), (ApprovalMode::Bypass, None));
        // A record that is there already stays, whatever it says.
        fs::write(d.path().join(MODE_FILE), b"{not json").unwrap();
        assert_eq!(first_start(d.path(), ApprovalMode::Bypass), None);
        assert_eq!(fs::read(d.path().join(MODE_FILE)).unwrap(), b"{not json");
        // Nowhere to write it: said, and nothing made up.
        let why = first_start(&d.path().join("gone"), ApprovalMode::Bypass).unwrap();
        assert!(why.contains("starts in Manual"), "{why}");
    }
}

#[cfg(test)]
mod rest_tests;
