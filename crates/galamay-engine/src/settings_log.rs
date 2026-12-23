//! The record of changes the user made to the settings that decide what the
//! AI may reach: the rule of a tool server, and the web settings.
//!
//! One JSON line per change in `settings-log.jsonl` in the data folder:
//! when, and what in a sentence (no secret is ever in one: a server's name
//! and its rule, a host name, a switch). The newest lines are kept.

use std::io::Write as _;
use std::path::Path;

/// The file in the data folder.
pub const SETTINGS_LOG_FILE: &str = "settings-log.jsonl";
/// Lines kept after the file is trimmed.
const KEEP: usize = 500;
/// The file is trimmed when it holds more lines than this.
const TRIM_AT: usize = 1_000;

/// Adds one line for each of `what`.
pub(crate) fn append(dir: &Path, at_ms: i64, what: &[String]) -> Result<(), String> {
    if what.is_empty() {
        return Ok(());
    }
    let path = dir.join(SETTINGS_LOG_FILE);
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(|e| format!("the settings record could not be written ({e})"))?;
    let mut text = String::new();
    for w in what {
        text.push_str(&serde_json::json!({"at": at_ms, "what": w}).to_string());
        text.push('\n');
    }
    file.write_all(text.as_bytes())
        .and_then(|()| file.flush())
        .map_err(|e| format!("the settings record could not be written ({e})"))?;
    drop(file);
    trim(&path);
    Ok(())
}

fn trim(path: &Path) {
    let Ok(text) = std::fs::read_to_string(path) else {
        return;
    };
    let lines: Vec<&str> = text.lines().collect();
    if lines.len() <= TRIM_AT {
        return;
    }
    let kept = lines[lines.len() - KEEP..].join("\n") + "\n";
    let tmp = path.with_extension("jsonl.tmp");
    if std::fs::write(&tmp, kept).is_ok() {
        let _ = std::fs::rename(&tmp, path);
    }
}

/// The lines recorded, oldest first, as `(at, what)`.
#[cfg(test)]
pub(crate) fn read(dir: &Path) -> Vec<(i64, String)> {
    let Ok(text) = std::fs::read_to_string(dir.join(SETTINGS_LOG_FILE)) else {
        return Vec::new();
    };
    text.lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter_map(|v| Some((v.get("at")?.as_i64()?, v.get("what")?.as_str()?.to_owned())))
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_kept_in_order_and_the_file_is_trimmed() {
        let dir = tempfile::tempdir().unwrap();
        assert!(read(dir.path()).is_empty());
        append(dir.path(), 5, &["a".into(), "b".into()]).unwrap();
        assert_eq!(read(dir.path()), [(5, "a".to_owned()), (5, "b".to_owned())]);
        let many: Vec<String> = (0..1_100).map(|i| format!("n{i}")).collect();
        append(dir.path(), 6, &many).unwrap();
        let got = read(dir.path());
        assert_eq!(got.len(), KEEP);
        assert_eq!(got.last().unwrap().1, "n1099");
    }
}

#[cfg(test)]
mod rest_tests;
