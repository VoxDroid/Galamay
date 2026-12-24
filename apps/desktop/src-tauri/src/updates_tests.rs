//! Looking for and installing an update, against a release feed served on
//! this computer and signed with a key made for these tests. The installer is
//! never started: the call that would is written down (see `fakes`), or is
//! given bytes that are no installer.

use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::sync::atomic::AtomicUsize;

use serde_json::{Value, json};
use tauri::WebviewWindowBuilder;
use tauri::test::{MockRuntime, mock_builder, mock_context, noop_assets};

use super::*;
use crate::commands;
use crate::fakes::{self, Asked, Fakes, options, until};
use crate::system::WindowAsk;

/// What the tests' installer is: not one.
const PAYLOAD: &[u8] = b"not an installer: a payload of the tests";
/// The public key of a pair made for these tests; the other half was not kept.
const KEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXkgb2YgdGhlIHRlc3RzClJXUy9CS2w4cmdNaFRVS2MyU2FaV1V3Q0NhcmFBUWhJeXp1WlI1b3lkazZ2Mm9wVFlNSVpDWDJsCg==";
/// That key's signature of [`PAYLOAD`] as version 9.9.9.
const SIGNATURE: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBvZiB0aGUgdGVzdHMKUlVTL0JLbDhyZ01oVFp3R1ZpNUZmS1pCa0RlTEI3ZGlIbHdhY1ljQm1KYzdTL2tlMVcrV2VTRU5NejFyRlJ2YVArSExNWmNDNDV5eE5kMXY1RGtyNnZFS0dXeENqQjc1NFFJPQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNzAwMDAwMDAwCWZpbGU6dXBkYXRlLmJpbgl2ZXJzaW9uOjkuOS45CnhiSnkxc202VndoT3NjeENhUWZzTUI1ZzErU1piUE51eDJJOHplQlNueEtnbjRia3dRbUExWFBtMHErR3U4N0JLMkNwejB2cWI2UmFlODJLRUdHdUNBPT0K";

/// The release feed and the installer it names.
struct Server {
    base: String,
    /// The status and the text of the feed.
    feed: Mutex<(u16, String)>,
    /// The bytes of the installer, and whether their number is said first.
    app: Mutex<(Vec<u8>, bool)>,
    /// How often the feed was asked for.
    asked: AtomicUsize,
}

impl Server {
    fn start() -> Arc<Server> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let server = Arc::new(Server {
            base: format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port()),
            feed: Mutex::new((500, String::new())),
            app: Mutex::new((PAYLOAD.to_vec(), true)),
            asked: AtomicUsize::new(0),
        });
        let serving = server.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                serving.answer(stream.unwrap());
            }
        });
        server
    }

    fn answer(&self, mut stream: std::net::TcpStream) {
        let mut head = Vec::new();
        let mut byte = [0];
        while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap_or(0) == 1 {
            head.push(byte[0]);
        }
        let head = String::from_utf8_lossy(&head);
        let (status, body, say_length) = if head.starts_with("GET /latest.json ") {
            self.asked.fetch_add(1, Ordering::SeqCst);
            let (status, feed) = lock(&self.feed).clone();
            (status, feed.into_bytes(), true)
        } else {
            let (bytes, say_length) = lock(&self.app).clone();
            (200, bytes, say_length)
        };
        let length = if say_length {
            format!("Content-Length: {}\r\n", body.len())
        } else {
            String::new()
        };
        let top = format!("HTTP/1.1 {status} X\r\n{length}Connection: close\r\n\r\n");
        let _ = stream.write_all(top.as_bytes());
        let _ = stream.write_all(&body);
    }

    /// Offers this version, to be fetched from `from`.
    fn offers(&self, version: &str, from: &str) {
        let feed = json!({
            "version": version,
            "notes": " Fixes. \n",
            "url": format!("{from}/app"),
            "signature": SIGNATURE,
        });
        *lock(&self.feed) = (200, feed.to_string());
    }
}

/// An app with the updater of a release build, asking [`Server`].
struct Rig {
    app: tauri::App<MockRuntime>,
    core: Arc<AppCore>,
    fakes: Fakes,
    server: Arc<Server>,
    /// Every update view the window was told.
    told: Arc<Mutex<Vec<Value>>>,
    _data: tempfile::TempDir,
}

fn rig() -> Rig {
    rig_on(fakes::system())
}

fn rig_on(system: System<MockRuntime>) -> Rig {
    let server = Server::start();
    let endpoints = json!([format!("{}/latest.json", server.base)]);
    rig_with(server, endpoints, system)
}

fn rig_with(server: Arc<Server>, endpoints: Value, system: System<MockRuntime>) -> Rig {
    let data = tempfile::tempdir().unwrap();
    let core = AppCore::new(data.path(), options());
    let fakes = Fakes::default();
    let mut context = mock_context(noop_assets());
    context.config_mut().plugins.0.insert(
        "updater".into(),
        json!({
            "pubkey": KEY,
            "endpoints": endpoints,
            "dangerousInsecureTransportProtocol": true,
            "requireSignedVersion": true,
        }),
    );
    let app = mock_builder()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(core.clone())
        .manage(fakes.clone())
        .manage(system)
        .manage(Hub::default())
        .manage(Updates::new(true))
        .manage(crate::shell::StartHidden::default())
        .build(context)
        .unwrap();
    let told = Arc::new(Mutex::new(Vec::new()));
    let seen = told.clone();
    let channel = tauri::ipc::Channel::<UiEvent>::new(move |body| {
        let event: Value = body.deserialize().unwrap();
        lock(&seen).push(event["update"].clone());
        Ok(())
    });
    commands::subscribe(app.handle().clone(), app.state(), channel);
    Rig {
        app,
        core,
        fakes,
        server,
        told,
        _data: data,
    }
}

impl Rig {
    fn look(&self, quiet: bool) -> Result<(), AppError> {
        tauri::async_runtime::block_on(look(self.app.handle(), &self.core, quiet))
    }

    fn install(&self, version: &str) -> Result<(), AppError> {
        tauri::async_runtime::block_on(install(self.app.handle(), version))
    }

    fn view(&self) -> UpdateView {
        self.app.state::<Updates>().view()
    }

    /// Looks, finds 9.9.9 and forgets what was said of it.
    fn offered(&self) {
        self.server.offers("9.9.9", &self.server.base);
        self.look(false).unwrap();
        lock(&self.told).clear();
    }

    fn states(&self) -> Vec<(String, Option<u64>)> {
        lock(&self.told)
            .iter()
            .map(|v| {
                (
                    v["state"].as_str().unwrap().to_owned(),
                    v["percent"].as_u64(),
                )
            })
            .collect()
    }
}

fn failure(r: Result<(), AppError>) -> String {
    match r.unwrap_err() {
        AppError::Failed(message) => message,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_look_says_whether_a_newer_version_exists() {
    let r = rig();
    r.server.offers("0.0.1", &r.server.base);
    r.look(false).unwrap();
    assert_eq!(r.view(), UpdateView::Newest);
    assert_eq!(
        r.states(),
        [("looking".into(), None), ("newest".into(), None)]
    );
    r.server.offers("9.9.9", &r.server.base);
    r.look(false).unwrap();
    assert_eq!(
        r.view(),
        UpdateView::Available {
            version: "9.9.9".into(),
            notes: "Fixes.".into(),
            by_hand: false,
        }
    );
}

#[test]
fn a_portable_copy_is_shown_the_version_to_fetch_by_hand_and_installs_nothing() {
    let r = rig_on(System {
        portable: fakes::portable_folder,
        ..fakes::system()
    });
    r.offered();
    let offered = r.view();
    assert!(
        matches!(offered, UpdateView::Available { by_hand: true, .. }),
        "{offered:?}"
    );
    let asked = r.server.asked.load(Ordering::SeqCst);
    let why = r.install("9.9.9").unwrap_err().to_string();
    assert!(why.contains("portable"), "{why}");
    assert_eq!(r.server.asked.load(Ordering::SeqCst), asked);
    assert_eq!(r.states(), []);
    assert_eq!(r.fakes.asked(), []);
}

/// The plugin runs what `before_exit` makes, and only on Windows, so it cannot
/// be run here with a real installer. What shows that an offered update carries
/// it is that the engine's core is held for as long as the update is on offer.
#[cfg(windows)]
#[test]
fn an_offered_update_holds_on_to_the_engine_it_has_to_stop() {
    let r = rig();
    let before = Arc::strong_count(&r.core);
    r.offered();
    assert_eq!(Arc::strong_count(&r.core), before + 1);
    // Nothing newer any more, so nothing is kept to run.
    r.server.offers("0.0.1", &r.server.base);
    r.look(false).unwrap();
    assert_eq!(Arc::strong_count(&r.core), before);
}

#[test]
fn an_installer_offered_from_another_place_is_not_taken() {
    let r = rig();
    let elsewhere = r.server.base.replace("127.0.0.1", "localhost");
    r.server.offers("9.9.9", &elsewhere);
    let why = failure(r.look(true));
    assert!(why.contains("not the project's"), "{why}");
    assert_eq!(r.view(), UpdateView::Failed { message: why });
    // Nothing is there to install.
    assert!(matches!(r.install("9.9.9"), Err(AppError::Changed(_))));
}

#[test]
fn a_look_that_fails_is_told_unless_galamay_looked_by_itself() {
    let r = rig();
    r.look(true).unwrap();
    assert_eq!(r.view(), UpdateView::NotLooked, "as it was before");
    let why = failure(r.look(false));
    assert!(why.contains("could not ask GitHub"), "{why}");
    assert_eq!(r.view(), UpdateView::Failed { message: why });
    // The same when the configuration names nowhere to ask.
    let nowhere = rig_with(Server::start(), json!([]), fakes::system());
    let why = failure(nowhere.look(false));
    assert!(why.contains("could not ask GitHub"), "{why}");
    assert_eq!(nowhere.server.asked.load(Ordering::SeqCst), 0);
}

#[test]
fn one_look_or_download_at_a_time() {
    let r = rig();
    r.offered();
    let at_it = Busy::take(r.app.handle()).unwrap();
    assert!(Busy::take(r.app.handle()).is_none());
    assert!(matches!(r.look(false), Err(AppError::Busy(_))));
    assert!(matches!(r.install("9.9.9"), Err(AppError::Busy(_))));
    assert_eq!(r.states(), []);
    drop(at_it);
    r.look(false).unwrap();
}

#[test]
fn only_the_version_the_user_was_shown_is_installed() {
    let r = rig();
    assert!(matches!(r.install("9.9.9"), Err(AppError::Changed(_))));
    r.offered();
    assert!(matches!(r.install("9.9.8"), Err(AppError::Changed(_))));
    assert_eq!(r.states(), [], "nothing was downloaded");
    assert_eq!(r.fakes.asked(), []);
}

#[test]
fn a_portable_copy_is_replaced_by_hand() {
    assert_eq!(by_hand(false), Ok(()));
    let why = by_hand(true).unwrap_err().to_string();
    assert!(why.contains("portable"), "{why}");
}

#[test]
fn an_installer_the_key_did_not_sign_is_not_run() {
    let r = rig();
    r.offered();
    lock(&r.server.app).0 = b"not what was signed".to_vec();
    let why = failure(r.install("9.9.9"));
    assert!(why.contains("signature"), "{why}");
    assert_eq!(r.view(), UpdateView::Failed { message: why });
    // Signed, but for another version than the one offered.
    r.server.offers("9.9.8", &r.server.base);
    r.look(false).unwrap();
    lock(&r.server.app).0 = PAYLOAD.to_vec();
    assert!(failure(r.install("9.9.8")).contains("signature"));
    assert_eq!(r.fakes.asked(), [], "no installer was started");
    assert!(!r.core.is_quitting());
}

#[test]
fn a_checked_download_goes_to_the_installer_and_galamay_ends() {
    let r = rig();
    r.offered();
    r.fakes.answers().installs = true;
    r.install("9.9.9").unwrap();
    assert_eq!(
        r.states(),
        [
            ("downloading".into(), None),
            ("downloading".into(), Some(100)),
            ("installing".into(), None),
        ]
    );
    let installed = Asked::Install("9.9.9".into(), PAYLOAD.to_vec());
    let after = if cfg!(windows) {
        Asked::Exit
    } else {
        Asked::Restart
    };
    assert_eq!(r.fakes.asked(), [installed, after]);
}

#[test]
fn a_download_of_unknown_size_has_no_percentage() {
    let r = rig();
    r.offered();
    lock(&r.server.app).1 = false;
    r.fakes.answers().installs = true;
    r.install("9.9.9").unwrap();
    assert_eq!(
        r.states(),
        [("downloading".into(), None), ("installing".into(), None)]
    );
}

#[test]
fn an_installer_that_does_not_start_is_told_and_galamay_goes_on() {
    let r = rig();
    r.offered();
    let why = failure(r.install("9.9.9"));
    assert!(why.contains("could not be started"), "{why}");
    assert_eq!(r.view(), UpdateView::Failed { message: why });
    assert!(!r.core.is_quitting());
    // With the engine already stopped for it, Galamay starts afresh instead.
    tauri::async_runtime::block_on(r.core.shutdown());
    r.fakes.take();
    r.install("9.9.9").unwrap();
    assert_eq!(r.fakes.asked().last(), Some(&Asked::Restart));
}

#[test]
fn a_portable_copy_is_told_to_update_by_hand_and_nothing_is_fetched() {
    let r = rig();
    let done = install_as(r.app.handle(), "9.9.9", true);
    let why = tauri::async_runtime::block_on(done).unwrap_err();
    assert_eq!(
        why.to_string(),
        "This is a portable copy: unpack the new version over its folder."
    );
    assert_eq!(r.server.asked.load(Ordering::SeqCst), 0);
    assert_eq!(r.fakes.asked(), []);
}

/// The real call, with bytes that are neither a program nor an archive of
/// one: the updater refuses them before it starts or stops anything. Only on
/// Windows: elsewhere such bytes would take the place of this program.
#[cfg(windows)]
#[test]
fn the_updater_refuses_what_is_no_installer_and_stops_nothing() {
    let r = rig_on(System {
        install: System::<MockRuntime>::real(false).install,
        ..fakes::system()
    });
    r.offered();
    let why = failure(r.install("9.9.9"));
    assert!(why.contains("could not be started"), "{why}");
    assert!(!r.core.is_quitting(), "the engine was never stopped");
}

#[test]
fn before_the_installer_starts_the_window_goes_and_the_engine_stops() {
    let r = rig();
    tauri::async_runtime::block_on(r.core.start()).unwrap();
    let _view = WebviewWindowBuilder::new(&r.app, "main", tauri::WebviewUrl::default())
        .build()
        .unwrap();
    let run = before_exit(r.app.handle(), &r.core);
    assert!(!r.core.is_quitting());
    run();
    assert_eq!(r.fakes.asked(), [Asked::Window(WindowAsk::Hide)]);
    assert!(r.core.is_quitting());
    assert!(!r.core.engine_may_be_running());
}

#[test]
fn galamay_looks_by_itself_while_the_user_lets_it_and_nothing_is_offered() {
    let r = rig();
    let short = Duration::from_millis(20);
    let asked = |r: &Rig| r.server.asked.load(Ordering::SeqCst);
    let some_rounds = || std::thread::sleep(Duration::from_millis(300));
    r.server.offers("0.0.1", &r.server.base);
    r.core.set_look_for_updates(false).unwrap();
    let looking =
        tauri::async_runtime::spawn(keep_looking_every(r.app.handle().clone(), short, short));
    some_rounds();
    assert_eq!(asked(&r), 0, "not while the user does not let it");
    r.core.set_look_for_updates(true).unwrap();
    assert!(until(|| asked(&r) >= 2), "again and again");
    // Once a newer version is offered it is not asked again.
    r.server.offers("9.9.9", &r.server.base);
    assert!(until(|| matches!(r.view(), UpdateView::Available { .. })));
    let so_far = asked(&r);
    some_rounds();
    assert_eq!(asked(&r), so_far);
    // It ends with the app.
    tauri::async_runtime::block_on(async {
        r.core.shutdown().await;
        tokio::time::timeout(Duration::from_secs(10), looking)
            .await
            .unwrap()
            .unwrap();
    });
}

#[test]
fn a_build_that_cannot_look_does_not_try() {
    let fakes_app = crate::fakes::Mock::new();
    let app = fakes_app.app.handle().clone();
    // Returns at once, long before the first look would be due.
    tauri::async_runtime::block_on(async {
        tokio::time::timeout(Duration::from_secs(5), keep_looking(app))
            .await
            .unwrap();
    });
    assert!(matches!(
        tauri::async_runtime::block_on(look(fakes_app.app.handle(), &fakes_app.core, false)),
        Err(AppError::Refused(_))
    ));
}

#[cfg(target_os = "linux")]
#[test]
fn an_appimage_ends_first_and_any_other_copy_is_restarted() {
    let r = rig();
    let again = |r: &Rig| r.app.state::<Updates>().again.load(Ordering::SeqCst);
    // A copy that is no AppImage.
    start_again(r.app.handle());
    assert_eq!(r.fakes.take(), [Asked::Restart]);
    assert!(!again(&r));
    // One that is: it ends, and notes that it has to be started.
    r.fakes.answers().appimage = Some("/no/such/galamay.AppImage".into());
    start_again(r.app.handle());
    assert_eq!(r.fakes.take(), [Asked::Exit]);
    assert!(again(&r));
    // The end of the run takes the note with it. The file named is not there,
    // so nothing is started.
    crate::shell::on_run_event(r.app.handle(), tauri::RunEvent::Exit);
    assert!(!again(&r));
}

#[cfg(target_os = "linux")]
#[test]
fn the_appimage_is_started_again_with_the_same_arguments_from_the_home_folder() {
    let home = tempfile::tempdir().unwrap();
    let said = home.path().join("said");
    // A shell stands for the AppImage and writes down where it was started
    // and with what.
    let mut env = tauri::Env::default();
    env.appimage = Some("/bin/sh".into());
    env.args_os = vec![
        "galamay".into(),
        "-c".into(),
        "printf '%s %s' \"$PWD\" \"$0\" > \"$1\"".into(),
        "--autostart".into(),
        said.clone().into(),
    ];
    // Without a home folder, from the top; and no AppImage, no start.
    for (home, from) in [
        (Some(home.path().into()), home.path().display().to_string()),
        (None, "/".into()),
    ] {
        run_again(env.clone(), home);
        let expected = format!("{from} --autostart");
        assert!(until(
            || std::fs::read_to_string(&said).is_ok_and(|t| t == expected)
        ));
    }
    std::fs::remove_file(&said).unwrap();
    env.appimage = None;
    run_again(env, None);
    std::thread::sleep(Duration::from_millis(300));
    assert!(!said.exists());
}
