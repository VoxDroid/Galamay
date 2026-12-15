//! The site probe (section 3, `probe` and `probe_result`): the engine asks
//! a tab what the extension finds on the page, to see whether the site still
//! looks as its adapter expects.

use std::collections::HashMap;
use std::time::Duration;

use galamay_protocol::wire::{ProbeCheck, TabId};
use serde::Serialize;

/// How long the extension has to answer a `probe`.
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(5);

/// What the extension found on a tab's page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProbeReport {
    /// The tab.
    pub tab: TabId,
    /// The site's id, such as `chatgpt`.
    pub provider: String,
    /// Whether the extension found what it needs to work on the page.
    pub ok: bool,
    /// What was looked for and how many of each were found.
    pub checks: Vec<ProbeCheck>,
    /// Whether the AI was writing.
    pub busy: bool,
    /// How many characters the page's text box held.
    pub composer_chars: u32,
    /// How long the extension took to answer, in milliseconds.
    pub took_ms: u64,
    /// When the answer arrived, in milliseconds since 1970.
    pub at_ms: i64,
}

/// The last report of each tab.
#[derive(Debug, Default)]
pub(crate) struct LastProbes {
    by_tab: HashMap<TabId, ProbeReport>,
}

impl LastProbes {
    pub(crate) fn set(&mut self, report: ProbeReport) {
        self.by_tab.insert(report.tab, report);
    }

    pub(crate) fn get(&self, tab: TabId) -> Option<ProbeReport> {
        self.by_tab.get(&tab).cloned()
    }
}
