//! The Sites screen: the chat sites the extension supports, the chats open on
//! them, and opening a new chat in the user's browser.
//!
//! The list of sites comes from the extension (`sites`, protocol section 3),
//! never from a copy in this app. The window sends only a site's id. The
//! address that is opened is taken here, from that list, and checked again
//! before Windows is asked to open it: `https`, on one of the site's own
//! origins, and nothing but a plain path and query. An address from the AI,
//! from a tool result or from the window is never opened.

use std::sync::Arc;

use galamay_engine::{ChatView, ProbeReport, SiteEntry};
use serde::Serialize;
use tauri::{AppHandle, Runtime, State};

use crate::core::AppCore;
use crate::error::AppError;

/// A supported site as the window shows it. The address is not sent to the
/// window: it asks for a site by id and the address is looked up here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SiteView {
    /// The provider's id, as in `ChatView.chat.site`.
    pub id: String,
    /// The site's name.
    pub name: String,
}

/// What the Sites screen needs: the sites the extension listed and the chat
/// tabs it reported. Both are empty while no extension is connected.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SitesView {
    /// The sites, in the order the extension listed them.
    pub sites: Vec<SiteView>,
    /// The chat tabs, with the page's state, visibility and mode.
    pub chats: Vec<ChatView>,
    /// The newest site check of each of those tabs that has one.
    pub probes: Vec<ProbeReport>,
}

/// The address to open for the site with this id, from the sites the
/// extension listed. Refuses an id that is not on the list, and an entry
/// whose address is not `https` on one of its own origins (the engine already
/// refuses such an entry; this is the second check, at the place that opens
/// it).
pub fn new_chat_address(sites: &[SiteEntry], id: &str) -> Result<String, AppError> {
    let unknown = || AppError::Invalid("That is not a site Galamay knows.".into());
    let site = sites.iter().find(|s| s.id == id).ok_or_else(unknown)?;
    // Printable ASCII alone, from the space to the tilde.
    let printable = site
        .new_chat_url
        .bytes()
        .all(|b| (b' '..=b'~').contains(&b));
    if !site.new_chat_url.starts_with("https://") || site.check().is_err() | !printable {
        return Err(AppError::Refused(
            "Galamay will not open the address the extension gave for this site.".into(),
        ));
    }
    Ok(site.new_chat_url.clone())
}

impl AppCore {
    /// The sites and chats for the Sites screen.
    pub async fn sites_overview(&self) -> Result<SitesView, AppError> {
        let engine = self.engine().await?;
        let sites = engine
            .sites()
            .into_iter()
            .map(|s| SiteView {
                id: s.id,
                name: s.name,
            })
            .collect();
        let chats = engine.chats().await;
        chats
            .map(|chats| SitesView {
                probes: chats
                    .iter()
                    .filter_map(|c| engine.last_probe(c.tab))
                    .collect(),
                sites,
                chats,
            })
            .map_err(Into::into)
    }

    /// The address to open for a site (see [`new_chat_address`]).
    pub async fn site_address(&self, id: &str) -> Result<String, AppError> {
        let id = crate::validate::site_id(id)?;
        let engine = self.engine().await?;
        new_chat_address(&engine.sites(), id)
    }
}

/// Opens `address` in the default browser, as the project page is. Only an address from [`new_chat_address`] is given.
fn open_https<R: Runtime>(app: &AppHandle<R>, address: &str) -> Result<(), AppError> {
    let cmd = crate::opener::open(std::env::consts::OS, address);
    crate::system::start_program(app, cmd, "the page")
}

/// The sites the extension supports and the chats open on them.
#[tauri::command(rename_all = "snake_case")]
pub async fn sites_overview(core: State<'_, Arc<AppCore>>) -> Result<SitesView, AppError> {
    core.sites_overview().await
}

/// Opens a new chat of a site in the user's default browser. The window
/// sends only the site's id.
#[tauri::command(rename_all = "snake_case")]
pub async fn open_site<R: Runtime>(
    app: AppHandle<R>,
    core: State<'_, Arc<AppCore>>,
    site: String,
) -> Result<(), AppError> {
    let address = core.site_address(&site).await?;
    open_https(&app, &address)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn site(id: &str, origin: &str, url: &str) -> SiteEntry {
        SiteEntry {
            id: id.into(),
            name: "Site".into(),
            origins: vec![origin.into()],
            new_chat_url: url.into(),
        }
    }

    #[test]
    fn the_address_comes_from_the_list_by_id() {
        let list = vec![
            site("one", "https://one.example", "https://one.example/new"),
            site("two", "https://two.example", "https://two.example/"),
        ];
        assert_eq!(
            new_chat_address(&list, "two").ok().as_deref(),
            Some("https://two.example/")
        );
        assert_eq!(
            new_chat_address(&list, "one").ok().as_deref(),
            Some("https://one.example/new")
        );
    }

    #[test]
    fn an_id_that_is_not_listed_opens_nothing() {
        let list = vec![site("one", "https://one.example", "https://one.example/")];
        for id in ["", "two", "ONE", "one ", "https://evil.example/", "../one"] {
            assert!(new_chat_address(&list, id).is_err(), "{id:?}");
        }
        assert!(new_chat_address(&[], "one").is_err());
    }

    #[test]
    fn an_address_off_the_sites_own_origin_is_refused_even_when_listed() {
        for url in [
            "http://one.example/",
            "https://one.example.evil.example/",
            "https://one.example@evil.example/",
            "https://evil.example/",
            "https://one.example/ with space",
            "https://one.example/\u{0}",
            "https://one.example/\u{e9}",
            "javascript:alert(1)",
            "file:///C:/Windows/System32/calc.exe",
            "ms-msdt:/id",
            "",
        ] {
            let list = vec![site("one", "https://one.example", url)];
            assert!(new_chat_address(&list, "one").is_err(), "{url:?}");
        }
        // An origin that is not https is refused too.
        let list = vec![site("one", "http://one.example", "http://one.example/")];
        assert!(new_chat_address(&list, "one").is_err());
    }
}
