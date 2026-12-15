//! The user's web settings: whether the web tools work, whether the AI may
//! reach this computer or the local network, and the hosts the user allows
//! to run without asking in Auto mode.
//!
//! They are read from `web-settings.json` in the data folder and changed
//! only through [`crate::Engine::set_web_settings`]; no message from the
//! extension, no tool result and no control tool can change them.

use std::path::Path;

use galamay_node::web::{HOSTS_MAX, WebPolicy, clean_host_entry};
use serde::{Deserialize, Serialize};

/// The settings file in the data folder.
pub const WEB_SETTINGS_FILE: &str = "web-settings.json";

/// The user's web settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebSettings {
    /// "Let the AI fetch web pages and make HTTP requests". On by default;
    /// every call still asks unless a host is allowed below.
    #[serde(default = "yes")]
    pub enabled: bool,
    /// "Allow local addresses": lets a call reach this computer and the
    /// local network, for the user's own development servers. Off by
    /// default. Such a call asks every time, whatever the lists say, and the
    /// cloud metadata address and link-local addresses stay refused.
    #[serde(default)]
    pub allow_local: bool,
    /// Hosts whose pages and other reads run without asking in Auto mode.
    #[serde(default)]
    pub read_hosts: Vec<String>,
    /// Hosts whose reads and changes run without asking in Auto mode.
    #[serde(default)]
    pub write_hosts: Vec<String>,
}

fn yes() -> bool {
    true
}

impl Default for WebSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            allow_local: false,
            read_hosts: Vec::new(),
            write_hosts: Vec::new(),
        }
    }
}

impl WebSettings {
    /// Checks every host entry and writes it in its plain form (lower case,
    /// no duplicates). The first entry that is not a host name is an error.
    pub fn cleaned(&self) -> Result<WebSettings, String> {
        let clean = |list: &[String]| -> Result<Vec<String>, String> {
            if list.len() > HOSTS_MAX {
                return Err(format!("At most {HOSTS_MAX} hosts can be listed."));
            }
            let mut out: Vec<String> = Vec::new();
            for e in list {
                let c = clean_host_entry(e)?;
                if !out.contains(&c) {
                    out.push(c);
                }
            }
            Ok(out)
        };
        Ok(WebSettings {
            enabled: self.enabled,
            allow_local: self.allow_local,
            read_hosts: clean(&self.read_hosts)?,
            write_hosts: clean(&self.write_hosts)?,
        })
    }

    /// What the node is told.
    pub(crate) fn policy(&self) -> WebPolicy {
        WebPolicy {
            enabled: self.enabled,
            allow_local: self.allow_local,
            read_hosts: self.read_hosts.clone(),
            write_hosts: self.write_hosts.clone(),
        }
    }

    /// Reads the settings, or the defaults. An entry in a list that is not
    /// a host name is left out (fail closed: a list only ever allows).
    pub(crate) fn load(dir: &Path) -> WebSettings {
        let raw: WebSettings = std::fs::read(dir.join(WEB_SETTINGS_FILE))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let keep = |list: &[String]| -> Vec<String> {
            let mut out: Vec<String> = Vec::new();
            for e in list.iter().take(HOSTS_MAX) {
                if let Ok(c) = clean_host_entry(e) {
                    if !out.contains(&c) {
                        out.push(c);
                    }
                }
            }
            out
        };
        WebSettings {
            enabled: raw.enabled,
            allow_local: raw.allow_local,
            read_hosts: keep(&raw.read_hosts),
            write_hosts: keep(&raw.write_hosts),
        }
    }

    /// Writes the settings: a temporary file, then a rename.
    pub(crate) fn save(&self, dir: &Path) -> Result<(), String> {
        let tmp = dir.join(format!("{WEB_SETTINGS_FILE}.tmp"));
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(&tmp, bytes)
            .and_then(|()| std::fs::rename(&tmp, dir.join(WEB_SETTINGS_FILE)))
            .map_err(|e| format!("the web settings could not be saved ({e})"))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn the_defaults_allow_the_tools_but_no_local_address_and_no_host() {
        let dir = tempfile::tempdir().unwrap();
        let s = WebSettings::load(dir.path());
        assert!(s.enabled && !s.allow_local);
        assert!(s.read_hosts.is_empty() && s.write_hosts.is_empty());
        std::fs::write(dir.path().join(WEB_SETTINGS_FILE), "garbage").unwrap();
        assert_eq!(WebSettings::load(dir.path()), WebSettings::default());
        std::fs::write(dir.path().join(WEB_SETTINGS_FILE), "{}").unwrap();
        assert_eq!(WebSettings::load(dir.path()), WebSettings::default());
    }

    #[test]
    fn settings_are_kept_and_bad_hosts_are_left_out_when_read() {
        let dir = tempfile::tempdir().unwrap();
        let s = WebSettings {
            enabled: false,
            allow_local: true,
            read_hosts: vec!["Docs.RS".into(), "docs.rs".into()],
            write_hosts: vec!["*.example.org".into()],
        };
        let c = s.cleaned().unwrap();
        assert_eq!(c.read_hosts, ["docs.rs"]);
        c.save(dir.path()).unwrap();
        assert_eq!(WebSettings::load(dir.path()), c);
        std::fs::write(
            dir.path().join(WEB_SETTINGS_FILE),
            r#"{"read_hosts": ["127.0.0.1", "localhost", "docs.rs", 5], "write_hosts": ["10.0.0.1"]}"#,
        )
        .unwrap();
        // A list that does not parse as text is the defaults; a bad entry
        // in a good list is dropped.
        std::fs::write(
            dir.path().join(WEB_SETTINGS_FILE),
            r#"{"read_hosts": ["127.0.0.1", "localhost", "docs.rs"], "write_hosts": ["10.0.0.1"]}"#,
        )
        .unwrap();
        let l = WebSettings::load(dir.path());
        assert_eq!(l.read_hosts, ["docs.rs"]);
        assert!(l.write_hosts.is_empty());
        assert!(
            WebSettings {
                read_hosts: vec!["10.0.0.1".into()],
                ..WebSettings::default()
            }
            .cleaned()
            .is_err()
        );
    }
}
