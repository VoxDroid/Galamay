//! The size of a result for each site (section 5, "Result size per site").
//!
//! Each site has its own limit for one result body, between
//! [`MIN_RESULT_CHARS`] and [`MAX_RESULT_CHARS`] characters, kept in
//! `site-settings.json` in the data folder and changed only through
//! [`crate::Engine::set_site_result_chars`], that is by the user in the
//! desktop app. No message from the extension and no tool of the control
//! server can change it. A smaller size never makes a result unreachable:
//! listings, searches, diffs and reads are paged (the pages are only
//! shorter), and a body that is cut says how to read the rest.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

/// The settings file in the data folder.
pub const SITE_SETTINGS_FILE: &str = "site-settings.json";

/// The fewest characters a body may be limited to.
pub const MIN_RESULT_CHARS: usize = galamay_protocol::text::MIN_BODY_CHARS;
/// The most characters a body may hold: today's value, and the default of
/// every site.
pub const MAX_RESULT_CHARS: usize = galamay_protocol::text::MAX_BODY_CHARS;

/// Most sites kept in the file (the known ones and any others the user set).
const SITES_MAX: usize = 64;

/// The sites Galamay has an adapter for, with the default size of a result
/// body. Nothing in the notes on the sites (docs/providers.md) or in their
/// adapters names a cap on what a site takes below the 24,000 characters of
/// a results message, so every default is the full 8,000. When a site is
/// seen to refuse or cut a message, its default is lowered here and the
/// reason is written in docs/providers.md.
pub const SITES: &[(&str, &str, usize)] = &[
    ("aistudio", "Google AI Studio", 8_000),
    ("chatgpt", "ChatGPT", 8_000),
    ("claudeai", "claude.ai", 8_000),
    ("deepseek", "DeepSeek", 8_000),
    ("duckai", "Duck.ai", 8_000),
    ("gemini", "Gemini", 8_000),
    ("grok", "Grok", 8_000),
    ("kimi", "Kimi", 8_000),
    ("mistral", "Mistral Le Chat", 8_000),
    ("openrouter", "OpenRouter", 8_000),
    ("perplexity", "Perplexity", 8_000),
    ("qwen", "Qwen", 8_000),
    ("t3chat", "T3 Chat", 8_000),
    ("zai", "Z.ai", 8_000),
];

/// What the instruction block says on one site only, because the AI there was
/// seen to need it. Duck.ai (GPT-6 Luna, 2026-12-22): the AI wrote a sentence,
/// then called the site's own web search with nothing to search for instead of
/// writing the code block, three times of three; the reply ended there. Told only
/// not to use that search for the tools, it searched the web for how they work,
/// until the site's daily limit was used up.
pub(crate) fn instruction_line(site: &str) -> Option<&'static str> {
    match site {
        "duckai" => Some(
            "- These tools are not functions of this site: never use the site's own search or tool calls for them. \
             Never search the web for Galamay or how its tools work, nothing is there: call galamay.help. \
             When you use a tool, start your reply directly with the galamay code block.",
        ),
        _ => None,
    }
}

/// The default size for a site: the table, else the full size.
pub fn default_result_chars(site: &str) -> usize {
    SITES
        .iter()
        .find(|(id, _, _)| *id == site)
        .map_or(MAX_RESULT_CHARS, |(_, _, n)| *n)
}

/// One site as the desktop app lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SiteSize {
    /// The provider's id, such as `chatgpt`.
    pub site: String,
    /// The provider's name, such as `ChatGPT`.
    pub name: String,
    /// The limit now in force for one result body, in characters.
    pub result_chars: usize,
    /// What it is when the user has not changed it.
    pub default_chars: usize,
    /// Whether the user changed it.
    pub changed: bool,
    /// The fewest the user may set.
    pub min_chars: usize,
    /// The most the user may set.
    pub max_chars: usize,
}

/// The user's choices: the sites whose size differs from the default.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SiteSettings {
    /// Provider id to the size of a result body, in characters.
    #[serde(default)]
    sizes: BTreeMap<String, u32>,
}

impl SiteSettings {
    /// Reads the settings. A missing file gives the defaults; a file that
    /// cannot be read gives the defaults too, with a line for the user.
    pub(crate) fn load(dir: &Path) -> (SiteSettings, Option<String>) {
        let path = dir.join(SITE_SETTINGS_FILE);
        match std::fs::read(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (SiteSettings::default(), None),
            Err(e) => (
                SiteSettings::default(),
                Some(format!(
                    "The result sizes of the sites could not be read ({e}), so every site uses the full size."
                )),
            ),
            Ok(bytes) => match serde_json::from_slice::<SiteSettings>(&bytes) {
                Ok(mut s) => {
                    // A size outside the range is not used.
                    s.sizes
                        .retain(|_, n| (MIN_RESULT_CHARS..=MAX_RESULT_CHARS).contains(&(*n as usize)));
                    (s, None)
                }
                Err(_) => (
                    SiteSettings::default(),
                    Some(
                        "The file of result sizes is damaged, so every site uses the full size. Set the sizes again in Settings."
                            .to_owned(),
                    ),
                ),
            },
        }
    }

    /// Writes the settings: a temporary file, then a rename.
    pub(crate) fn save(&self, dir: &Path) -> Result<(), String> {
        let tmp = dir.join(format!("{SITE_SETTINGS_FILE}.tmp"));
        serde_json::to_vec_pretty(self)
            .map_err(std::io::Error::from)
            .and_then(|bytes| std::fs::write(&tmp, bytes))
            .and_then(|()| std::fs::rename(&tmp, dir.join(SITE_SETTINGS_FILE)))
            .map_err(|e| format!("the result sizes could not be saved ({e})"))
    }

    /// The size of a result body for a chat on `site`: the user's choice,
    /// else the site's default, else the full size.
    pub fn size_for(&self, site: Option<&str>) -> usize {
        let Some(site) = site else {
            return MAX_RESULT_CHARS;
        };
        self.sizes
            .get(site)
            .map_or_else(|| default_result_chars(site), |n| *n as usize)
            .clamp(MIN_RESULT_CHARS, MAX_RESULT_CHARS)
    }

    /// Sets the size for `site`, or puts it back to the default with `None`.
    pub fn set(&mut self, site: &str, chars: Option<usize>) -> Result<(), String> {
        let id_ok = !site.is_empty()
            && site.len() <= 32
            && site
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        if !id_ok {
            return Err("A site's id is 1 to 32 characters of a-z 0-9 -.".to_owned());
        }
        match chars {
            None => {
                self.sizes.remove(site);
            }
            Some(n) => {
                if !(MIN_RESULT_CHARS..=MAX_RESULT_CHARS).contains(&n) {
                    return Err(format!(
                        "A result can be limited to {MIN_RESULT_CHARS} to {MAX_RESULT_CHARS} characters, not {n}."
                    ));
                }
                if n == default_result_chars(site) {
                    self.sizes.remove(site);
                } else {
                    if !self.sizes.contains_key(site) && self.sizes.len() >= SITES_MAX {
                        return Err("Too many sites have their own size.".to_owned());
                    }
                    self.sizes.insert(site.to_owned(), n as u32);
                }
            }
        }
        Ok(())
    }

    /// Every known site, then any other site the user set, with the size in
    /// force for each.
    pub fn list(&self) -> Vec<SiteSize> {
        let known = SITES
            .iter()
            .map(|(id, name, _)| ((*id).to_owned(), (*name).to_owned()));
        let other = self
            .sizes
            .keys()
            .filter(|id| !SITES.iter().any(|(k, _, _)| k == &id.as_str()))
            .map(|id| (id.clone(), id.clone()));
        known
            .chain(other)
            .map(|(site, name)| SiteSize {
                result_chars: self.size_for(Some(&site)),
                default_chars: default_result_chars(&site),
                changed: self.sizes.contains_key(&site),
                min_chars: MIN_RESULT_CHARS,
                max_chars: MAX_RESULT_CHARS,
                site,
                name,
            })
            .collect()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn every_site_starts_at_the_full_size() {
        let s = SiteSettings::default();
        assert_eq!(s.size_for(None), MAX_RESULT_CHARS);
        assert_eq!(s.size_for(Some("chatgpt")), 8_000);
        assert_eq!(s.size_for(Some("a-site-nobody-knows")), 8_000);
        assert_eq!(s.list().len(), SITES.len());
        assert!(s.list().iter().all(|x| !x.changed));
    }

    #[test]
    fn a_size_is_kept_listed_and_put_back() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = SiteSettings::default();
        s.set("deepseek", Some(5_000)).unwrap();
        s.save(dir.path()).unwrap();
        let (back, warning) = SiteSettings::load(dir.path());
        assert!(warning.is_none());
        assert_eq!(back.size_for(Some("deepseek")), 5_000);
        assert_eq!(back.size_for(Some("gemini")), 8_000);
        let row = back
            .list()
            .into_iter()
            .find(|r| r.site == "deepseek")
            .unwrap();
        assert!(row.changed);
        assert_eq!((row.min_chars, row.max_chars), (4_000, 8_000));
        // The default size is not kept as a choice.
        let mut again = back;
        again.set("deepseek", Some(8_000)).unwrap();
        assert_eq!(again, SiteSettings::default());
    }

    #[test]
    fn a_size_outside_the_range_or_a_bad_id_is_refused() {
        let mut s = SiteSettings::default();
        assert!(s.set("chatgpt", Some(3_999)).is_err());
        assert!(s.set("chatgpt", Some(8_001)).is_err());
        assert!(s.set("chatgpt", Some(0)).is_err());
        assert!(s.set("Chat GPT", Some(5_000)).is_err());
        assert!(s.set("", Some(5_000)).is_err());
        assert_eq!(s, SiteSettings::default());
    }

    #[test]
    fn a_damaged_or_out_of_range_file_gives_the_full_size() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(SITE_SETTINGS_FILE), "garbage").unwrap();
        let (s, warning) = SiteSettings::load(dir.path());
        assert!(warning.is_some());
        assert_eq!(s.size_for(Some("grok")), 8_000);
        std::fs::write(
            dir.path().join(SITE_SETTINGS_FILE),
            r#"{"sizes":{"grok":9,"kimi":99999,"t3chat":4500}}"#,
        )
        .unwrap();
        let (s, warning) = SiteSettings::load(dir.path());
        assert!(warning.is_none());
        assert_eq!(s.size_for(Some("grok")), 8_000);
        assert_eq!(s.size_for(Some("kimi")), 8_000);
        assert_eq!(s.size_for(Some("t3chat")), 4_500);
    }

    #[test]
    fn the_known_sites_are_the_extensions_providers() {
        let mut ids: Vec<&str> = SITES.iter().map(|(id, _, _)| *id).collect();
        let n = ids.len();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), n, "no site twice");
        assert!(
            SITES
                .iter()
                .all(|(_, _, d)| (MIN_RESULT_CHARS..=MAX_RESULT_CHARS).contains(d))
        );
    }
}

#[cfg(test)]
mod rest_tests;
