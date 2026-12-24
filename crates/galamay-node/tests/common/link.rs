//! The links tests make, for the integration tests and, by path, for the unit
//! tests: the crate's own sources never start a program, and making a
//! junction starts `cmd`.

use std::path::Path;

/// Creates a directory junction (Windows, no admin rights needed).
#[cfg(windows)]
pub fn junction(link: &Path, target: &Path) {
    // `cmd` takes only its own separator, and no `\\?\` prefix.
    let plain = |p: &Path| {
        let p = p.to_string_lossy().replace('/', "\\");
        p.trim_start_matches("\\\\?\\").to_owned()
    };
    let out = std::process::Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .arg(plain(link))
        .arg(plain(target))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "mklink /J failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// Creates a link to a folder: a junction on Windows, a symlink elsewhere.
pub fn dir_link(link: &Path, target: &Path) {
    #[cfg(windows)]
    junction(link, target);
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).unwrap();
}
