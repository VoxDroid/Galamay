//! The answer of `web.search`: reading what the search source gave back and
//! writing the numbered list for the AI.
//!
//! Two sources are read. DuckDuckGo's results page (the one that needs no
//! script) is read with the page reader of [`super::html`]; a SearXNG
//! instance answers JSON. Nothing is invented: a page that cannot be read
//! gives an error that says so, whatever the reason.

use galamay_node::web::{SearchCall, SearchSource, host_text, parse_url};
use hyper::header::HeaderMap;
use serde_json::Value;
use url::Url;

use super::html::{self, Tok};
use super::{BODY_CHARS, Hop, MARK_TEXT, WebOutput, failed, media_type, reason};

/// Longest title, in characters.
const TITLE_CHARS: usize = 200;
/// Longest short text, in characters.
const TEXT_CHARS: usize = 320;
/// Room kept in a result for the lines around the list.
const FRAME: usize = 700;
/// Most results read from one answer, before the site filter and `count`.
const HITS_MAX: usize = 200;

/// One result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Hit {
    pub title: String,
    pub url: String,
    pub text: String,
}

/// What a source's answer came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Parsed {
    /// The results.
    Hits(Vec<Hit>),
    /// The service says it found nothing. With SearXNG, how many of the
    /// instance's search engines did not answer.
    NoResults(usize),
    /// The service wants a person to pass a check.
    BotCheck,
    /// Neither results nor a known sign of why there are none.
    Unreadable,
}

/// Runs of white space as one space, control characters gone, cut.
fn tidy(s: &str, max: usize) -> String {
    let flat: String = s
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let one = flat.split_whitespace().collect::<Vec<_>>().join(" ");
    match one.char_indices().nth(max) {
        None => one,
        Some((end, _)) => format!("{}...", one[..end].trim_end()),
    }
}

fn has_class(attrs: &[(String, String)], class: &str) -> bool {
    attrs
        .iter()
        .find(|(k, _)| k == "class")
        .is_some_and(|(_, v)| v.split_whitespace().any(|c| c == class))
}

fn attr<'a>(attrs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.as_str())
}

fn is_duckduckgo(host: &str) -> bool {
    host == "duckduckgo.com" || host.ends_with(".duckduckgo.com")
}

/// The address a result link really points to. The results page wraps each
/// link in a redirect on its own host (`/l/?uddg=<address>`); the wrapper is
/// taken off. Links to the service's own pages (its ads, its settings) give
/// nothing, and neither does a link that is not `http` or `https`.
pub(crate) fn unwrap_link(href: &str, page: &Url) -> Option<Url> {
    let joined = page.join(href.trim()).ok()?;
    let host = host_text(&joined);
    if is_duckduckgo(&host) || host == host_text(page) {
        if joined.path() == "/l/" {
            let target = joined
                .query_pairs()
                .find(|(k, _)| k == "uddg")
                .map(|(_, v)| v.into_owned())?;
            let real = parse_url(&target).ok()?;
            return (!is_duckduckgo(&host_text(&real))).then_some(real);
        }
        if is_duckduckgo(&host) {
            return None;
        }
    }
    parse_url(joined.as_str()).ok()
}

/// Reads DuckDuckGo's results page.
pub(crate) fn from_duckduckgo(page_html: &str, page: &Url) -> Parsed {
    let toks = html::tokens(page_html);
    let mut hits: Vec<Hit> = Vec::new();
    let mut in_ad = false;
    // The index of the result the next short text belongs to.
    let mut last: Option<usize> = None;
    // A link being read: its address and its words.
    let mut title: Option<(Option<Url>, String)> = None;
    // A short text being read: the tag it is in, how deep, and its words.
    let mut snippet: Option<(String, u32, String)> = None;
    let mut no_results = false;
    for tok in &toks {
        match tok {
            Tok::Open(name, attrs) => {
                if let Some((n, depth, _)) = &mut snippet {
                    if n == name {
                        *depth += 1;
                    }
                    continue;
                }
                if has_class(attrs, "no-results") {
                    no_results = true;
                }
                if has_class(attrs, "result") {
                    in_ad = has_class(attrs, "result--ad");
                    last = None;
                }
                if name == "a" && has_class(attrs, "result__a") {
                    let url = attr(attrs, "href").and_then(|h| unwrap_link(h, page));
                    title = Some((url, String::new()));
                } else if has_class(attrs, "result__snippet") {
                    snippet = Some((name.clone(), 1, String::new()));
                }
            }
            Tok::Close(name) => {
                if let Some((n, depth, words)) = &mut snippet {
                    if n == name {
                        *depth -= 1;
                        if *depth == 0 {
                            if let Some(i) = last {
                                if hits[i].text.is_empty() {
                                    hits[i].text = tidy(words, TEXT_CHARS);
                                }
                            }
                            snippet = None;
                        }
                    }
                    continue;
                }
                if name == "a" {
                    if let Some((url, words)) = title.take() {
                        let words = tidy(&words, TITLE_CHARS);
                        last = None;
                        if let (false, false, Some(u)) = (in_ad, words.is_empty(), url) {
                            let u = u.to_string();
                            if hits.len() < HITS_MAX && !hits.iter().any(|h| h.url == u) {
                                hits.push(Hit {
                                    title: words,
                                    url: u,
                                    text: String::new(),
                                });
                                last = Some(hits.len() - 1);
                            }
                        }
                    }
                }
            }
            Tok::Text(t) => {
                if let Some((_, _, words)) = &mut snippet {
                    words.push_str(t);
                } else if let Some((_, words)) = &mut title {
                    words.push_str(t);
                } else if t.trim() == "No results." || t.trim().starts_with("No results found") {
                    no_results = true;
                }
            }
        }
    }
    if !hits.is_empty() {
        return Parsed::Hits(hits);
    }
    let lower = page_html.to_ascii_lowercase();
    let has = |marks: [&str; 2]| marks.iter().any(|m| lower.contains(m));
    // The service's own check page first. The looser words come after "no
    // results", so that a search for one of them is not taken for a check.
    if has(["anomaly-modal", "bots use duckduckgo"]) {
        return Parsed::BotCheck;
    }
    if no_results {
        return Parsed::NoResults(0);
    }
    if has(["captcha", "are you a human"]) {
        return Parsed::BotCheck;
    }
    Parsed::Unreadable
}

/// Reads a SearXNG instance's JSON answer. An error says why it is not one.
pub(crate) fn from_searxng(body: &str) -> Result<Parsed, String> {
    let v: Value = serde_json::from_str(body).map_err(|_| {
        "it did not answer with JSON; the instance may not allow the JSON format (format=json), which its owner has to switch on".to_owned()
    })?;
    let Some(list) = v.get("results").and_then(Value::as_array) else {
        return Err("its answer has no list of results".into());
    };
    let mut hits: Vec<Hit> = Vec::new();
    for r in list {
        if hits.len() == HITS_MAX {
            break;
        }
        let Some(url) = r
            .get("url")
            .and_then(Value::as_str)
            .and_then(|u| parse_url(u).ok())
        else {
            continue;
        };
        let url = url.to_string();
        let title = tidy(
            r.get("title").and_then(Value::as_str).unwrap_or(""),
            TITLE_CHARS,
        );
        if title.is_empty() || hits.iter().any(|h| h.url == url) {
            continue;
        }
        hits.push(Hit {
            title,
            url,
            text: tidy(
                r.get("content").and_then(Value::as_str).unwrap_or(""),
                TEXT_CHARS,
            ),
        });
    }
    Ok(if hits.is_empty() {
        let silent = v.get("unresponsive_engines").and_then(Value::as_array);
        Parsed::NoResults(silent.map_or(0, Vec::len))
    } else {
        Parsed::Hits(hits)
    })
}

/// Whether `url` is on `site` or a host below it.
fn on_site(url: &str, site: &str) -> bool {
    Url::parse(url).is_ok_and(|u| {
        let h = host_text(&u);
        h == site || h.ends_with(&format!(".{site}"))
    })
}

fn settings_hint(source: &SearchSource) -> &'static str {
    match source {
        SearchSource::Duckduckgo => {
            "The user can try again later, or choose a SearXNG instance as the search source in Galamay's settings (Web tools)"
        }
        _ => {
            "The user can check the address of the instance, or go back to the default search source, in Galamay's settings (Web tools)"
        }
    }
}

/// Writes the answer of the search service as the result of `web.search`.
pub(super) fn present(source: &SearchSource, url: &Url, call: &SearchCall, hop: &Hop) -> WebOutput {
    let name = source.name();
    let hint = settings_hint(source);
    if hop.status >= 400 {
        let mut text = format!(
            "The search was not done: {name} answered HTTP {} {}.",
            hop.status,
            reason(hop.status)
        );
        if matches!(source, SearchSource::Duckduckgo) {
            text.push_str(
                " The results page may be refusing searches that do not come from a browser.",
            );
        } else if hop.status == 403 {
            text.push_str(" The instance may not allow the JSON format (format=json), which its owner has to switch on.");
        }
        text.push_str(&format!(" {hint}. No results were made up."));
        return failed(text);
    }
    if hop.status >= 300 {
        return failed(format!(
            "The search was not done: {name} answered HTTP {} with no results. {hint}. No results were made up.",
            hop.status
        ));
    }
    let body = super::decode_body(&hop.headers, &hop.body);
    let parsed = match source {
        SearchSource::Duckduckgo => {
            if !is_text_page(&hop.headers) {
                return failed(format!(
                    "The search was not done: {name} answered with a page of type {}, not a results page. {hint}. No results were made up.",
                    media_type(&hop.headers).unwrap_or_default()
                ));
            }
            from_duckduckgo(&body, url)
        }
        _ => match from_searxng(&body) {
            Ok(p) => p,
            Err(why) => {
                return failed(format!(
                    "The search was not done: {name} answered, but {why}. {hint}. No results were made up."
                ));
            }
        },
    };
    let words = |s: &str| tidy(s, 120);
    match parsed {
        Parsed::BotCheck => failed(format!(
            "The search was not done: {name} asked for a check that only a person can pass (a bot check), so no results could be read. {hint}. No results were made up."
        )),
        Parsed::Unreadable => failed(format!(
            "The search was not done: the {name} answer holds no results in a layout Galamay can read. The page may have changed, or it may not be a results page. {hint}. No results were made up."
        )),
        Parsed::NoResults(silent) => {
            let mut text = format!(
                "{}\nNo results for \"{}\"{}.",
                head(source, call),
                words(&call.query),
                site_words(call)
            );
            if silent > 0 {
                text.push_str(&format!(
                    " The instance says {silent} of its search engines did not answer, so this may not mean there is nothing."
                ));
            }
            WebOutput { ok: true, text }
        }
        Parsed::Hits(all) => {
            let found = all.len();
            let kept: Vec<Hit> = match &call.site {
                Some(site) => all.into_iter().filter(|h| on_site(&h.url, site)).collect(),
                None => all,
            };
            if kept.is_empty() {
                return WebOutput {
                    ok: true,
                    text: format!(
                        "{}\nNo results for \"{}\"{}: the service gave {found}, none of them on that site.",
                        head(source, call),
                        words(&call.query),
                        site_words(call)
                    ),
                };
            }
            list(source, call, &kept)
        }
    }
}

fn is_text_page(h: &HeaderMap) -> bool {
    match media_type(h) {
        None => true,
        Some(t) => t.starts_with("text/") || t == "application/xhtml+xml",
    }
}

fn site_words(call: &SearchCall) -> String {
    call.site
        .as_ref()
        .map(|s| format!(" on {s}"))
        .unwrap_or_default()
}

fn head(source: &SearchSource, call: &SearchCall) -> String {
    format!(
        "[Web search for \"{}\"{} with {}. {MARK_TEXT}]",
        tidy(&call.query, 120),
        site_words(call),
        source.name()
    )
}

/// The numbered list, cut to the room a result has.
fn list(source: &SearchSource, call: &SearchCall, hits: &[Hit]) -> WebOutput {
    let mut out = head(source, call);
    out.push('\n');
    let room = BODY_CHARS.saturating_sub(FRAME);
    let mut shown = 0usize;
    for (n, h) in hits.iter().take(call.count).enumerate() {
        let mut item = format!("{}. {}\n   {}\n", n + 1, h.title, h.url);
        if !h.text.is_empty() {
            item.push_str(&format!("   {}\n", h.text));
        }
        if out.chars().count() + item.chars().count() > room {
            break;
        }
        out.push_str(&item);
        shown += 1;
    }
    out.push_str(&format!(
        "[{shown} result{}. No page was read; to read one, call web.fetch with its address.",
        if shown == 1 { "" } else { "s" }
    ));
    if shown < call.count && shown == hits.len() {
        out.push_str(" The service gave no more.");
    }
    if shown < hits.len().min(call.count) {
        out.push_str(" The rest did not fit in one result; ask again with a smaller count or narrower words.");
    }
    if call.count_lowered {
        out.push_str(&format!(
            " The count was lowered to {}, the most.",
            call.count
        ));
    }
    out.push(']');
    WebOutput {
        ok: true,
        text: super::cut(&out, BODY_CHARS),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn page() -> Url {
        Url::parse("https://html.duckduckgo.com/html/?q=x").unwrap()
    }

    #[test]
    fn redirect_wrappers_are_taken_off_and_the_service_own_links_are_not_results() {
        let p = page();
        let real = |h: &str| unwrap_link(h, &p).map(|u| u.to_string());
        assert_eq!(
            real("//duckduckgo.com/l/?uddg=https%3A%2F%2Fexample.org%2Fa%3Fb%3D1&rut=abc")
                .as_deref(),
            Some("https://example.org/a?b=1")
        );
        assert_eq!(
            real("/l/?kh=-1&uddg=http%3A%2F%2Fexample.org%2F").as_deref(),
            Some("http://example.org/")
        );
        // A direct link stays as it is.
        assert_eq!(
            real("https://example.org/x").as_deref(),
            Some("https://example.org/x")
        );
        // The service's own pages, ads and other schemes are not results.
        for bad in [
            "//duckduckgo.com/y.js?ad_provider=x&u3=https%3A%2F%2Fad.example",
            "/html/?q=other",
            "javascript:void(0)",
            "mailto:a@b.example",
            "//duckduckgo.com/l/?uddg=javascript%3Aalert(1)",
            "//duckduckgo.com/l/?uddg=https%3A%2F%2Fduckduckgo.com%2Fy.js",
            "//duckduckgo.com/l/?rut=nothing",
            "",
        ] {
            assert_eq!(real(bad), None, "{bad}");
        }
        // The wrapper of another site is not taken off.
        assert_eq!(
            real("https://evil.example/l/?uddg=https%3A%2F%2Fexample.org%2F").as_deref(),
            Some("https://evil.example/l/?uddg=https%3A%2F%2Fexample.org%2F")
        );
    }

    #[test]
    fn a_tag_past_the_limit_of_one_tag_is_read_without_failing() {
        // A two-byte letter lies across the largest size of one tag.
        for lead in ["", "a"] {
            let page_html = format!("<a {lead}{}>", "\u{e9}".repeat(40_000));
            assert_eq!(from_duckduckgo(&page_html, &page()), Parsed::Unreadable);
        }
    }

    #[test]
    fn text_is_made_tidy_and_short() {
        assert_eq!(tidy("  a \n\t b\u{7}c  ", 20), "a b c");
        assert_eq!(tidy("abcdefghij", 4), "abcd...");
    }

    #[test]
    fn a_site_matches_its_own_hosts_only() {
        assert!(on_site("https://docs.rs/x", "docs.rs"));
        assert!(on_site("https://a.b.docs.rs/x", "docs.rs"));
        assert!(!on_site("https://notdocs.rs/x", "docs.rs"));
        assert!(!on_site("https://docs.rs.evil.example/x", "docs.rs"));
        assert!(!on_site("not an address", "docs.rs"));
    }

    #[test]
    fn a_results_page_gives_no_more_results_than_the_limit_and_each_once() {
        let mut html = String::new();
        for i in 0..HITS_MAX + 5 {
            for _ in 0..2 {
                html.push_str(&format!(
                    "<div class=result><a class=result__a href=\"https://example.org/{i}\">n {i}</a></div>"
                ));
            }
        }
        let Parsed::Hits(hits) = from_duckduckgo(&html, &page()) else {
            panic!("no results were read");
        };
        assert_eq!(hits.len(), HITS_MAX);
        assert_eq!(hits[1].url, "https://example.org/1");
    }
}
