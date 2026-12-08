//! SHA-256 of files and folder fingerprints.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

pub(crate) const CHUNK: usize = 256 * 1024;

pub(crate) fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push(char::from(DIGITS[usize::from(b >> 4)]));
        out.push(char::from(DIGITS[usize::from(b & 0x0f)]));
    }
    out
}

pub(crate) fn hash_bytes(data: &[u8]) -> String {
    hex(&Sha256::digest(data))
}

/// SHA-256 of a file's content, streamed.
pub(crate) fn hash_file(path: &Path) -> io::Result<String> {
    let mut f = File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; CHUNK];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex(&h.finalize()))
}

/// Fingerprint of a file (its SHA-256) or of a folder (see [`dir_manifest`]).
pub(crate) fn fingerprint(path: &Path, is_dir: bool) -> io::Result<String> {
    if is_dir {
        dir_manifest(path)
    } else {
        hash_file(path)
    }
}

/// Fingerprint of a folder as Galamay left it: SHA-256 over every entry below
/// it (relative name, type, size and modified time of files, link targets).
/// Folder times are left out because adding and removing entries changes them;
/// the entries themselves are covered. Links are not followed.
pub(crate) fn dir_manifest(root: &Path) -> io::Result<String> {
    dir_manifest_bounded(root, usize::MAX)?
        .ok_or_else(|| io::Error::other("the folder holds too many entries"))
}

/// [`dir_manifest`], but `None` once more than `limit` entries were seen.
pub(crate) fn dir_manifest_bounded(root: &Path, limit: usize) -> io::Result<Option<String>> {
    let mut lines: Vec<String> = Vec::new();
    let mut stack: Vec<(PathBuf, String)> = vec![(root.to_path_buf(), String::new())];
    while let Some((dir, rel)) = stack.pop() {
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            if lines.len() >= limit {
                return Ok(None);
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            let rel_name = if rel.is_empty() {
                name
            } else {
                format!("{rel}/{name}")
            };
            let meta = fs::symlink_metadata(entry.path())?;
            let ft = meta.file_type();
            if ft.is_symlink() {
                let target = fs::read_link(entry.path())
                    .map(|t| t.to_string_lossy().into_owned())
                    .unwrap_or_default();
                lines.push(format!("L\0{rel_name}\0{target}"));
            } else if ft.is_dir() {
                lines.push(format!("D\0{rel_name}"));
                stack.push((entry.path(), rel_name));
            } else {
                let mtime = meta
                    .modified()
                    .ok()
                    .and_then(crate::text::nanos)
                    .unwrap_or(0);
                lines.push(format!("F\0{rel_name}\0{}\0{mtime}", meta.len()));
            }
        }
    }
    lines.sort();
    let mut h = Sha256::new();
    for l in &lines {
        h.update(l.as_bytes());
        h.update(b"\n");
    }
    Ok(Some(hex(&h.finalize())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_of_empty_input_is_the_known_value() {
        assert_eq!(
            hash_bytes(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn hash_file_matches_hash_bytes() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.bin");
        let data: Vec<u8> = (0..(CHUNK * 2 + 17)).map(|i| (i % 251) as u8).collect();
        fs::write(&p, &data).unwrap();
        assert_eq!(hash_file(&p).unwrap(), hash_bytes(&data));
    }

    #[test]
    fn bounded_manifest_gives_up_past_the_limit_instead_of_guessing() {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir(d.path().join("sub")).unwrap();
        for i in 0..4 {
            fs::write(d.path().join(format!("sub/{i}.txt")), "x").unwrap();
        }
        // Five entries: the folder `sub` and four files.
        assert!(dir_manifest_bounded(d.path(), 5).unwrap().is_some());
        assert!(dir_manifest_bounded(d.path(), 4).unwrap().is_none());
        assert_eq!(
            dir_manifest_bounded(d.path(), 5).unwrap().unwrap(),
            dir_manifest(d.path()).unwrap()
        );
    }

    #[test]
    fn manifest_changes_when_content_size_changes_and_not_when_folder_moves() {
        let d = tempfile::tempdir().unwrap();
        let a = d.path().join("a");
        fs::create_dir_all(a.join("sub")).unwrap();
        fs::write(a.join("sub/f.txt"), b"one").unwrap();
        let m1 = dir_manifest(&a).unwrap();
        let b = d.path().join("b");
        fs::rename(&a, &b).unwrap();
        assert_eq!(dir_manifest(&b).unwrap(), m1);
        fs::write(b.join("sub/f.txt"), b"one more").unwrap();
        assert_ne!(dir_manifest(&b).unwrap(), m1);
    }
}
