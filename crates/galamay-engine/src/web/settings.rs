//! The user's web settings: whether the web tools work, whether the AI may
//! reach this computer or the local network, where `web.search` looks, and
//! the hosts the user allows to run without asking in Auto mode.
//!
//! They are read from `web-settings.json` in the data folder and changed
//! only through [`crate::Engine::set_web_settings`]; no message from the
//! extension, no tool result and no control tool can change them.

use std::path::Path;

use galamay_node::web::{HOSTS_MAX, SearchSource, WebPolicy, clean_host_entry, parse_searxng_url};
use serde::{Deserialize, Serialize};

/// The settings file in the data folder.
pub const WEB_SETTINGS_FILE: &str = "web-settings.json";

/// Where `web.search` looks, as the user chose it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchChoice {
    /// A public results page (DuckDuckGo's page that needs no script). No
    /// key and no account; the page can change or refuse.
    #[default]
    Duckduckgo,
    /// The user's own SearXNG instance, at [`WebSettings::searxng_url`].
    Searxng,
}

/// The user's web settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebSettings {
    /// "Let the AI search the web, read web pages and send web requests". On by
    /// default; every call still asks unless a host is allowed below.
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
    /// Where `web.search` looks. Only the user sets it, here.
    #[serde(default)]
    pub search_source: SearchChoice,
    /// The address of the user's SearXNG instance, used when `search_source`
    /// is `searxng` (for example `https://search.example.org`). Empty when
    /// there is none.
    #[serde(default)]
    pub searxng_url: String,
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
            search_source: SearchChoice::Duckduckgo,
            searxng_url: String::new(),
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
        let searxng_url = match self.searxng_url.trim() {
            "" => String::new(),
            raw => parse_searxng_url(raw)
                .map_err(|e| format!("The SearXNG address is not usable: {e}."))?
                .to_string(),
        };
        if self.search_source == SearchChoice::Searxng && searxng_url.is_empty() {
            return Err(
                "To search with SearXNG, type the address of the instance (for example https://search.example.org).".into(),
            );
        }
        Ok(WebSettings {
            enabled: self.enabled,
            allow_local: self.allow_local,
            read_hosts: clean(&self.read_hosts)?,
            write_hosts: clean(&self.write_hosts)?,
            search_source: self.search_source,
            searxng_url,
        })
    }

    /// Where `web.search` looks. SearXNG without a usable address is
    /// [`SearchSource::SearxngMissing`], never the default source: a search
    /// then says what is missing and sends nothing.
    pub(crate) fn search(&self) -> SearchSource {
        match self.search_source {
            SearchChoice::Duckduckgo => SearchSource::Duckduckgo,
            SearchChoice::Searxng => parse_searxng_url(self.searxng_url.trim())
                .map_or(SearchSource::SearxngMissing, SearchSource::Searxng),
        }
    }

    /// What the node is told.
    pub(crate) fn policy(&self) -> WebPolicy {
        WebPolicy {
            enabled: self.enabled,
            allow_local: self.allow_local,
            read_hosts: self.read_hosts.clone(),
            write_hosts: self.write_hosts.clone(),
            search: self.search(),
        }
    }

    /// Reads the settings, or the defaults when there is no file. One that
    /// cannot be read leaves the web tools off and gives a warning, for the
    /// user may have switched them off. An entry in a list that is not a host
    /// name is left out (fail closed: a list only ever allows).
    pub(crate) fn load(dir: &Path) -> (WebSettings, Option<String>) {
        let raw = match std::fs::read(dir.join(WEB_SETTINGS_FILE)) {
            Ok(b) => serde_json::from_slice::<WebSettings>(&b).ok(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(WebSettings::default()),
            Err(_) => None,
        };
        let warning = raw.is_none().then(|| {
            "The web settings file could not be read, so the web tools are off. Set them again in Settings."
                .to_owned()
        });
        let raw = raw.unwrap_or(WebSettings {
            enabled: false,
            ..WebSettings::default()
        });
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
        // An address that cannot be used is kept only while SearXNG is chosen,
        // where a search says so; else it would block every later change.
        let unused_and_bad = raw.search_source == SearchChoice::Duckduckgo
            && parse_searxng_url(raw.searxng_url.trim()).is_err();
        let kept = WebSettings {
            enabled: raw.enabled,
            allow_local: raw.allow_local,
            read_hosts: keep(&raw.read_hosts),
            write_hosts: keep(&raw.write_hosts),
            search_source: raw.search_source,
            searxng_url: if unused_and_bad {
                String::new()
            } else {
                raw.searxng_url
            },
        };
        (kept, warning)
    }

    /// Writes the settings: a temporary file, then a rename.
    pub(crate) fn save(&self, dir: &Path) -> Result<(), String> {
        let tmp = dir.join(format!("{WEB_SETTINGS_FILE}.tmp"));
        serde_json::to_vec_pretty(self)
            .map_err(std::io::Error::from)
            .and_then(|bytes| std::fs::write(&tmp, bytes))
            .and_then(|()| std::fs::rename(&tmp, dir.join(WEB_SETTINGS_FILE)))
            .map_err(|e| format!("the web settings could not be saved ({e})"))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn the_defaults_allow_the_tools_and_a_damaged_file_leaves_them_off() {
        let dir = tempfile::tempdir().unwrap();
        let s = WebSettings::load(dir.path()).0;
        assert!(s.enabled && !s.allow_local);
        assert!(s.read_hosts.is_empty() && s.write_hosts.is_empty());
        std::fs::write(dir.path().join(WEB_SETTINGS_FILE), "garbage").unwrap();
        // The user may have switched them off: they stay off until set again.
        let (s, warning) = WebSettings::load(dir.path());
        assert!(!s.enabled && !s.allow_local && s.read_hosts.is_empty());
        assert!(warning.unwrap().contains("web tools are off"));
        std::fs::write(dir.path().join(WEB_SETTINGS_FILE), "{}").unwrap();
        assert_eq!(WebSettings::load(dir.path()).0, WebSettings::default());
    }

    #[test]
    fn settings_are_kept_and_bad_hosts_are_left_out_when_read() {
        let dir = tempfile::tempdir().unwrap();
        let s = WebSettings {
            enabled: false,
            allow_local: true,
            read_hosts: vec!["Docs.RS".into(), "docs.rs".into()],
            write_hosts: vec!["*.example.org".into()],
            ..WebSettings::default()
        };
        let c = s.cleaned().unwrap();
        assert_eq!(c.read_hosts, ["docs.rs"]);
        c.save(dir.path()).unwrap();
        assert_eq!(WebSettings::load(dir.path()).0, c);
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
        let l = WebSettings::load(dir.path()).0;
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

    #[test]
    fn the_search_source_is_checked_kept_and_never_falls_back_to_another() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(WebSettings::default().search(), SearchSource::Duckduckgo);
        let ok = WebSettings {
            search_source: SearchChoice::Searxng,
            searxng_url: " https://Search.Example.org/sx ".into(),
            ..WebSettings::default()
        };
        let c = ok.cleaned().unwrap();
        assert_eq!(c.searxng_url, "https://search.example.org/sx");
        assert!(matches!(c.search(), SearchSource::Searxng(_)));
        c.save(dir.path()).unwrap();
        assert_eq!(WebSettings::load(dir.path()).0, c);
        // SearXNG with no address, or one that cannot be used, is refused.
        for bad in [
            "",
            "search.example.org",
            "ftp://search.example.org",
            "https://u:p@search.example.org",
            "https://search.example.org/?q=x",
            "https://search.example.org/#x",
        ] {
            let s = WebSettings {
                search_source: SearchChoice::Searxng,
                searxng_url: bad.into(),
                ..WebSettings::default()
            };
            assert!(s.cleaned().is_err(), "{bad:?}");
        }
        // The default source ignores an address left in the box, but keeps it
        // checked.
        let keep = WebSettings {
            searxng_url: "https://search.example.org".into(),
            ..WebSettings::default()
        };
        assert_eq!(keep.cleaned().unwrap().search(), SearchSource::Duckduckgo);
        assert!(
            WebSettings {
                searxng_url: "javascript:x".into(),
                ..WebSettings::default()
            }
            .cleaned()
            .is_err()
        );
        // A file that names SearXNG with a bad address does not search the
        // default source instead.
        std::fs::write(
            dir.path().join(WEB_SETTINGS_FILE),
            r#"{"search_source": "searxng", "searxng_url": "nonsense"}"#,
        )
        .unwrap();
        assert_eq!(
            WebSettings::load(dir.path()).0.search(),
            SearchSource::SearxngMissing
        );
        // An unused address that cannot be used is dropped when read.
        std::fs::write(
            dir.path().join(WEB_SETTINGS_FILE),
            r#"{"searxng_url": "nonsense"}"#,
        )
        .unwrap();
        assert_eq!(WebSettings::load(dir.path()).0, WebSettings::default());
        // An older file has the default source, and the rest of it is kept.
        std::fs::write(
            dir.path().join(WEB_SETTINGS_FILE),
            r#"{"enabled": false, "allow_local": true, "read_hosts": ["docs.rs"]}"#,
        )
        .unwrap();
        let old = WebSettings::load(dir.path()).0;
        assert!(!old.enabled && old.allow_local);
        assert_eq!(old.read_hosts, ["docs.rs"]);
        assert_eq!(old.search(), SearchSource::Duckduckgo);
        std::fs::write(dir.path().join(WEB_SETTINGS_FILE), r#"{"enabled": true}"#).unwrap();
        assert_eq!(
            WebSettings::load(dir.path()).0.search(),
            SearchSource::Duckduckgo
        );
    }
}

#[cfg(test)]
mod rest_tests;
