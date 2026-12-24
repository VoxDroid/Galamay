//! Updates from the project's releases on GitHub.
//!
//! Only a release build knows where to look: the address and the public key
//! are in `tauri.release.json`, which the release workflow adds to the
//! configuration. Every other build (a checkout, the tests) has no updater
//! at all and says so.
//!
//! Galamay looks by itself when the user lets it (Settings, About), and it
//! never installs by itself: the user starts an update, because it closes
//! Galamay and stops what runs. The installer is downloaded first and must
//! carry a signature made with the project's key for exactly the version
//! that was offered; only then is the engine stopped and the installer run. If the installer
//! cannot even be unpacked, the engine was never stopped.
//!
//! Each kind of installer is updated by its own kind (the `nsis`, `msi`,
//! `deb`, `rpm` and `appimage` entries of the feed, and `app` on macOS). On
//! Linux and macOS the new version takes the place of this one while Galamay
//! still runs; then the engine is stopped and Galamay starts again. A portable copy has no installer: it says that a
//! newer version exists, and the user unpacks that one over it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Config, Manager as _, Runtime};
use tauri_plugin_updater::{Update, UpdaterExt as _};

use crate::commands::Hub;
use crate::core::AppCore;
use crate::error::AppError;
use crate::model::UiEvent;
use crate::shell::hide_main;
use crate::system::System;

/// How long after the start the first look happens.
const FIRST_LOOK: Duration = Duration::from_secs(30);
/// How often Galamay looks after that.
const EVERY: Duration = Duration::from_secs(12 * 60 * 60);
/// How long one look may take.
const LOOK_TIMEOUT: Duration = Duration::from_secs(30);
/// How long the engine may take to stop (a running call finishes first)
/// before the installer starts anyway.
const STOP_TIMEOUT: Duration = Duration::from_secs(60);
/// The longest release note the window is given, in characters.
const MAX_NOTES: usize = 4_000;

/// Where an update stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum UpdateView {
    /// This build does not come from a release, so it cannot look.
    NotSetUp,
    /// Nothing is known yet.
    NotLooked,
    /// Galamay is asking GitHub.
    Looking,
    /// This is the newest version.
    Newest,
    /// A newer version can be installed.
    Available {
        /// Its version.
        version: String,
        /// What its release says, as plain text.
        notes: String,
        /// A portable copy: the user replaces it by hand.
        by_hand: bool,
    },
    /// The installer is being downloaded and checked.
    Downloading {
        /// Its version.
        version: String,
        /// How much is here, when the server said how much there is.
        percent: Option<u8>,
    },
    /// Galamay closes and the installer starts.
    Installing {
        /// Its version.
        version: String,
    },
    /// The look or the download did not work.
    Failed {
        /// Why, in plain words.
        message: String,
    },
}

/// What the app keeps about updates.
pub struct Updates {
    view: Mutex<UpdateView>,
    found: Mutex<Option<Update>>,
    busy: AtomicBool,
    /// Set when Galamay starts again as it ends.
    #[cfg(target_os = "linux")]
    again: AtomicBool,
}

impl Updates {
    /// The start: nothing known, or no way to look.
    pub fn new(set_up: bool) -> Self {
        Self {
            view: Mutex::new(if set_up {
                UpdateView::NotLooked
            } else {
                UpdateView::NotSetUp
            }),
            found: Mutex::new(None),
            busy: AtomicBool::new(false),
            #[cfg(target_os = "linux")]
            again: AtomicBool::new(false),
        }
    }

    /// Where the update stands now.
    pub fn view(&self) -> UpdateView {
        lock(&self.view).clone()
    }
}

/// Clears `busy` again however the work ends.
struct Busy<R: Runtime>(AppHandle<R>);

impl<R: Runtime> Busy<R> {
    fn take(app: &AppHandle<R>) -> Option<Self> {
        (!app.state::<Updates>().busy.swap(true, Ordering::SeqCst)).then(|| Self(app.clone()))
    }
}

impl<R: Runtime> Drop for Busy<R> {
    fn drop(&mut self) {
        self.0
            .state::<Updates>()
            .busy
            .store(false, Ordering::SeqCst);
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether the configuration says where updates come from and which key signs them.
pub fn set_up(config: &Config) -> bool {
    config.plugins.0.get("updater").is_some_and(|u| {
        u.get("pubkey")
            .and_then(|k| k.as_str())
            .is_some_and(|k| !k.trim().is_empty())
    })
}

fn show<R: Runtime>(app: &AppHandle<R>, view: UpdateView) {
    *lock(&app.state::<Updates>().view) = view.clone();
    app.state::<Hub>().send(UiEvent::Update { update: view });
}

fn notes(body: Option<&str>) -> String {
    let all = body.unwrap_or_default().trim();
    let mut cut: String = all.chars().take(MAX_NOTES).collect();
    if cut.len() < all.len() {
        cut.push_str("\n...");
    }
    cut
}

fn failed<R: Runtime>(app: &AppHandle<R>, message: &str) -> AppError {
    show(
        app,
        UpdateView::Failed {
            message: message.into(),
        },
    );
    AppError::Failed(message.into())
}

/// Asks GitHub whether a newer version exists. `quiet`: a look Galamay makes
/// by itself, whose failure (no network, for one) is not worth a message.
/// `core` is what has to stop before an installer runs.
pub async fn look<R: Runtime>(
    app: &AppHandle<R>,
    core: &Arc<AppCore>,
    quiet: bool,
) -> Result<(), AppError> {
    let updates = app.state::<Updates>();
    if updates.view() == UpdateView::NotSetUp {
        return Err(AppError::Refused(
            "This copy of Galamay was not made by a release, so it cannot look for updates.".into(),
        ));
    }
    let Some(_busy) = Busy::take(app) else {
        return Err(AppError::Busy("Galamay is already at it.".into()));
    };
    let before = updates.view();
    show(app, UpdateView::Looking);
    let builder = app
        .updater_builder()
        .timeout(LOOK_TIMEOUT)
        .on_before_exit(before_exit(app, core));
    let found = match builder.build() {
        Ok(u) => u.check().await,
        Err(e) => Err(e),
    };
    match found {
        Ok(Some(update)) if !same_place(app.config(), update.download_url.as_str()) => Err(failed(
            app,
            "The newest version is offered from a place that is not the project's. Nothing was downloaded.",
        )),
        Ok(Some(update)) => {
            let view = UpdateView::Available {
                version: update.version.clone(),
                notes: notes(update.body.as_deref()),
                by_hand: (app.state::<System<R>>().portable)().is_some(),
            };
            *lock(&updates.found) = Some(update);
            show(app, view);
            Ok(())
        }
        Ok(None) => {
            *lock(&updates.found) = None;
            show(app, UpdateView::Newest);
            Ok(())
        }
        Err(_) if quiet => {
            show(app, before);
            Ok(())
        }
        Err(_) => Err(failed(
            app,
            "Galamay could not ask GitHub for the newest version. Check the internet connection and try again.",
        )),
    }
}

/// Downloads the version that was offered, checks its signature, stops the
/// engine and hands over to the installer, which opens Galamay again.
pub async fn install<R: Runtime>(app: &AppHandle<R>, version: &str) -> Result<(), AppError> {
    let portable = (app.state::<System<R>>().portable)().is_some();
    install_as(app, version, portable).await
}

/// [`install`], for a copy that says whether it is a portable one.
async fn install_as<R: Runtime>(
    app: &AppHandle<R>,
    version: &str,
    portable: bool,
) -> Result<(), AppError> {
    by_hand(portable)?;
    let updates = app.state::<Updates>();
    let Some(_busy) = Busy::take(app) else {
        return Err(AppError::Busy("Galamay is already at it.".into()));
    };
    // Only the version the user was shown.
    let Some(update) = lock(&updates.found)
        .clone()
        .filter(|u| u.version == version)
    else {
        return Err(AppError::Changed(
            "This update is no longer the one on offer. Look for updates again.".into(),
        ));
    };
    let downloading = |percent| UpdateView::Downloading {
        version: version.to_owned(),
        percent,
    };
    show(app, downloading(None));
    let mut have: u64 = 0;
    let mut said = None;
    let bytes = update
        .download(
            |chunk, total| {
                have = have.saturating_add(chunk as u64);
                let percent = percent(have, total);
                if percent != said {
                    said = percent;
                    show(app, downloading(percent));
                }
            },
            || {},
        )
        .await;
    let Ok(bytes) = bytes else {
        return Err(failed(
            app,
            "The update could not be downloaded, or its signature is not the project's. Nothing was installed.",
        ));
    };
    show(
        app,
        UpdateView::Installing {
            version: version.to_owned(),
        },
    );
    // Unpacks the installer, stops the engine (`stop_for_installer`), starts the
    // installer and ends this process: on Windows it returns only when it failed.
    let installer = app.state::<System<R>>().install;
    let installing = app.clone();
    let done =
        tauri::async_runtime::spawn_blocking(move || installer(&installing, &update, bytes)).await;
    if matches!(done, Ok(true)) {
        #[cfg(not(windows))]
        {
            // The new version is in place: stop the engine, then start it.
            let core = app.state::<Arc<AppCore>>();
            let _ = tauri::async_runtime::spawn_blocking(before_exit(app, &core)).await;
            start_again(app);
            return Ok(());
        }
        #[cfg(windows)]
        {
            (app.state::<System<R>>().exit)(app);
            return Ok(());
        }
    }
    if app.state::<Arc<AppCore>>().is_quitting() {
        // The engine has stopped, so start afresh with the version that is here.
        start_again(app);
        return Ok(());
    }
    Err(failed(
        app,
        "The update was downloaded, but its installer could not be started. Nothing was installed, and Galamay goes on.",
    ))
}

/// The installer would put a second copy beside a portable one, with other
/// data, so a portable copy is replaced by hand.
fn by_hand(portable: bool) -> Result<(), AppError> {
    if portable {
        return Err(AppError::Refused(
            "This is a portable copy: unpack the new version over its folder.".into(),
        ));
    }
    Ok(())
}

/// What the updater runs once the installer is unpacked, right before it
/// starts. It holds the engine's core itself, so an update on offer keeps
/// hold of what has to stop before its installer runs.
fn before_exit<R: Runtime>(
    app: &AppHandle<R>,
    core: &Arc<AppCore>,
) -> impl Fn() + Send + Sync + 'static {
    let closing = app.clone();
    let core = core.clone();
    move || stop_for_installer(&closing, &core)
}

/// What quitting does, waited for: the installer replaces this program next.
/// Called from the blocking thread that `install` uses.
fn stop_for_installer<R: Runtime>(app: &AppHandle<R>, core: &AppCore) {
    hide_main(app);
    tauri::async_runtime::block_on(async move {
        let _ = tokio::time::timeout(STOP_TIMEOUT, core.shutdown()).await;
    });
    app.cleanup_before_exit();
}

/// Whether the installer lies at the same scheme, host and port as the place
/// Galamay asks for updates.
fn same_place(config: &Config, url: &str) -> bool {
    let from = config.plugins.0.get("updater");
    from.and_then(|u| u.get("endpoints")?.get(0)?.as_str())
        .is_some_and(|asked| same_origin(asked, url))
}

fn same_origin(a: &str, b: &str) -> bool {
    match (tauri::Url::parse(a), tauri::Url::parse(b)) {
        (Ok(a), Ok(b)) => a.origin() == b.origin(),
        _ => false,
    }
}

fn percent(have: u64, total: Option<u64>) -> Option<u8> {
    let total = total.filter(|t| *t > 0)?;
    u8::try_from((have.min(total) * 100) / total).ok()
}

/// Looks by itself, at the start and then twice a day, while the user lets it.
pub async fn keep_looking<R: Runtime>(app: AppHandle<R>) {
    keep_looking_every(app, FIRST_LOOK, EVERY).await;
}

async fn keep_looking_every<R: Runtime>(app: AppHandle<R>, first: Duration, every: Duration) {
    if app.state::<Updates>().view() == UpdateView::NotSetUp {
        return;
    }
    tokio::time::sleep(first).await;
    loop {
        let core = app.state::<Arc<AppCore>>().inner().clone();
        if core.is_quitting() {
            return;
        }
        let offered = matches!(app.state::<Updates>().view(), UpdateView::Available { .. });
        if core.look_for_updates() && !offered {
            let _ = look(&app, &core, true).await;
        }
        tokio::time::sleep(every).await;
    }
}

/// Ends Galamay and starts it again.
#[cfg(not(target_os = "linux"))]
fn start_again<R: Runtime>(app: &AppHandle<R>) {
    (app.state::<System<R>>().restart)(app);
}

/// Ends Galamay and starts it again.
#[cfg(target_os = "linux")]
fn start_again<R: Runtime>(app: &AppHandle<R>) {
    let env = (app.state::<System<R>>().env)(app);
    start_again_as(app, env.appimage.is_some());
}

/// An AppImage is started again by [`on_exit`], once this one has ended.
#[cfg(target_os = "linux")]
fn start_again_as<R: Runtime>(app: &AppHandle<R>, appimage: bool) {
    if appimage {
        app.state::<Updates>().again.store(true, Ordering::SeqCst);
        (app.state::<System<R>>().exit)(app);
    } else {
        (app.state::<System<R>>().restart)(app);
    }
}

/// The last thing Galamay does. An AppImage is started again here, with the
/// variables it would have had without this one: the version before would
/// otherwise leave its folder in those that say where libraries are.
#[cfg(target_os = "linux")]
pub fn on_exit<R: Runtime>(app: &AppHandle<R>) {
    if app.state::<Updates>().again.swap(false, Ordering::SeqCst) {
        let env = (app.state::<System<R>>().env)(app);
        run_again(env, std::env::var_os("HOME"));
    }
}

/// Starts the AppImage named in `env`, when it names one.
#[cfg(target_os = "linux")]
fn run_again(env: tauri::Env, home: Option<std::ffi::OsString>) {
    let Some(file) = env.appimage else {
        return;
    };
    let mut cmd = std::process::Command::new(file);
    cmd.args(env.args_os.iter().skip(1))
        .current_dir(home.map_or_else(|| "/".into(), std::path::PathBuf::from));
    galamay_engine::clean_env(&mut cmd);
    let _ = cmd.spawn();
}

#[cfg(test)]
#[path = "updates_tests.rs"]
mod flow_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_percentage_needs_a_size_and_never_passes_a_hundred() {
        assert_eq!(percent(5, None), None);
        assert_eq!(percent(5, Some(0)), None);
        assert_eq!(percent(5, Some(10)), Some(50));
        assert_eq!(percent(50, Some(10)), Some(100));
    }

    #[test]
    fn an_installer_comes_from_the_host_that_was_asked() {
        let asked = "https://github.com/VoxDroid/Galamay/releases/latest/download/latest.json";
        assert!(same_origin(
            asked,
            "https://github.com/VoxDroid/Galamay/releases/download/v1.0.0/a.exe"
        ));
        for other in [
            "http://github.com/a.exe",
            "https://github.com.example.org/a.exe",
            "https://github.com:8443/a.exe",
            "https://github.com@example.org/a.exe",
            "a.exe",
        ] {
            assert!(!same_origin(asked, other), "{other}");
        }
    }

    #[test]
    fn long_release_notes_are_cut() {
        assert_eq!(notes(None), "");
        assert_eq!(notes(Some(" Fixes. \n")), "Fixes.");
        let long = "a".repeat(MAX_NOTES + 1);
        assert_eq!(notes(Some(&long)).chars().count(), MAX_NOTES + 4);
    }

    #[test]
    fn the_checked_in_configuration_has_no_updater_and_the_release_one_wants_signed_versions() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let read = |name: &str| -> serde_json::Value {
            serde_json::from_slice(&std::fs::read(dir.join(name)).unwrap()).unwrap()
        };
        assert!(read("tauri.conf.json")["plugins"]["updater"].is_null());
        let release = &read("tauri.release.json")["plugins"]["updater"];
        assert_eq!(release["requireSignedVersion"], true);
        assert_eq!(
            release["endpoints"],
            serde_json::json!([
                "https://github.com/VoxDroid/Galamay/releases/latest/download/latest.json"
            ])
        );
        assert!(release["dangerousInsecureTransportProtocol"].is_null());
    }

    fn configured(updater: serde_json::Value) -> Config {
        let mut c = Config::default();
        c.plugins.0.insert("updater".into(), updater);
        c
    }

    #[test]
    fn only_a_configuration_with_a_key_can_look_for_updates() {
        assert!(!set_up(&Config::default()));
        for none in [
            serde_json::json!({}),
            serde_json::json!({"pubkey": ""}),
            serde_json::json!({"pubkey": "  "}),
            serde_json::json!({"pubkey": 5}),
        ] {
            assert!(!set_up(&configured(none.clone())), "{none}");
        }
        assert!(set_up(&configured(serde_json::json!({"pubkey": "k"}))));
    }

    #[test]
    fn an_installer_is_only_taken_from_where_the_configuration_asks() {
        let c = configured(serde_json::json!({"endpoints": ["https://a.example/latest.json"]}));
        assert!(same_place(&c, "https://a.example/app.exe"));
        assert!(!same_place(&c, "https://b.example/app.exe"));
        // Nowhere to ask: nowhere is the same place.
        for none in [
            serde_json::json!({}),
            serde_json::json!({"endpoints": []}),
            serde_json::json!({"endpoints": [1]}),
        ] {
            assert!(
                !same_place(&configured(none.clone()), "https://a.example/app.exe"),
                "{none}"
            );
        }
        assert!(!same_place(&Config::default(), "https://a.example/app.exe"));
    }

    #[test]
    fn a_build_with_updates_has_not_looked_yet_and_one_without_says_so() {
        assert_eq!(Updates::new(true).view(), UpdateView::NotLooked);
        assert_eq!(Updates::new(false).view(), UpdateView::NotSetUp);
    }
}
