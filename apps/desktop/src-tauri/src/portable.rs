//! The portable copy: a folder that is unpacked and run, without an
//! installer. A file named `portable.txt` beside the program makes it one,
//! unless the program came from an installer: then the file means nothing, so
//! nobody can send an installed copy to an empty data folder by writing it.
//!
//! Its own folder is the data folder, so everything Galamay keeps stays in
//! it and moves with it. It also means that the guard around the data folder
//! covers the program: no tool of the AI can write beside `galamay.exe`, even
//! when a folder above it was granted.

use std::path::{Path, PathBuf};

use tauri::utils::platform::bundle_type;

/// The file beside the program that makes a copy portable.
const MARKER: &str = "portable.txt";
/// Where the window's own browser data goes, inside the folder.
const WEBVIEW: &str = "webview";

/// The portable copy's folder, or `None` for an installed copy.
pub fn folder() -> Option<PathBuf> {
    // Both installers mark the program they carry.
    if bundle_type().is_some() {
        return None;
    }
    folder_of(&std::env::current_exe().ok()?)
}

/// Where the window keeps its browser data in a portable copy.
pub fn webview_folder() -> Option<PathBuf> {
    folder().map(|f| f.join(WEBVIEW))
}

fn folder_of(exe: &Path) -> Option<PathBuf> {
    let dir = exe.parent()?;
    dir.join(MARKER).is_file().then(|| dir.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_file_beside_the_program_makes_a_copy_portable() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("galamay.exe");
        assert_eq!(folder_of(&exe), None);
        std::fs::create_dir(dir.path().join(MARKER)).unwrap();
        assert_eq!(folder_of(&exe), None);
        std::fs::remove_dir(dir.path().join(MARKER)).unwrap();
        std::fs::write(dir.path().join(MARKER), "").unwrap();
        assert_eq!(folder_of(&exe).as_deref(), Some(dir.path()));
    }
}
