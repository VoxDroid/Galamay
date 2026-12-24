//! The self-check: whether what Galamay needs works on this computer, tried
//! and not guessed. It writes one small file into Galamay's own data folder
//! and removes it, opens each granted folder (nothing is written there),
//! looks at the link with the extension and asks the open chat pages
//! whether they look as expected.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use galamay_engine::{EngineError, ProbeReport};
use serde::Serialize;

use crate::core::AppCore;
use crate::error::AppError;

/// How long the folders may take to open. A folder on a drive that is not
/// connected can hang; it is then named as not answering.
const FOLDERS_WAIT: Duration = Duration::from_secs(5);

/// The file the check writes into the data folder.
const CHECK_FILE: &str = "self-check.tmp";

/// At most this many chat pages are asked.
const MAX_PAGES: usize = 8;

/// What was checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckKind {
    /// Galamay's own data folder.
    Storage,
    /// The link with the browser extension.
    Extension,
    /// The granted folders.
    Folders,
    /// The open chat pages.
    Page,
}

/// What came of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckState {
    /// It works.
    Ok,
    /// Nothing is broken, and there is something left to do or to know.
    Todo,
    /// It does not work.
    Problem,
}

/// One line of the self-check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CheckLine {
    /// What was checked.
    pub check: CheckKind,
    /// What came of it.
    pub state: CheckState,
    /// What was found and what to do, in plain words.
    pub detail: String,
}

fn line(check: CheckKind, state: CheckState, detail: impl Into<String>) -> CheckLine {
    CheckLine {
        check,
        state,
        detail: detail.into(),
    }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// Writes a small file into `dir`, reads it back and removes it.
fn storage(dir: &Path) -> CheckLine {
    let tried = (|| -> std::io::Result<()> {
        let path = dir.join(CHECK_FILE);
        // One a check left when Galamay was stopped in the middle of it.
        let _ = std::fs::remove_file(&path);
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)?;
        let wrote = f.write_all(b"galamay").and_then(|()| f.sync_all());
        drop(f);
        let back = wrote.and_then(|()| std::fs::read(&path));
        let removed = std::fs::remove_file(&path);
        came_back(back, removed)
    })();
    match tried {
        Ok(()) => line(
            CheckKind::Storage,
            CheckState::Ok,
            "Galamay can save its settings and what undo needs.",
        ),
        Err(e) => line(
            CheckKind::Storage,
            CheckState::Problem,
            format!(
                "Galamay could not write in its data folder: {e}. Check that the disk is not full and that the folder is not blocked."
            ),
        ),
    }
}

/// Whether the file read back holds what was written, and could be removed.
fn came_back(back: std::io::Result<Vec<u8>>, removed: std::io::Result<()>) -> std::io::Result<()> {
    if back? != b"galamay" {
        return Err(std::io::Error::other("what was written came back changed"));
    }
    removed
}

fn extension(paired: bool, connected: bool, ext: Option<&str>, app: &str) -> CheckLine {
    let k = CheckKind::Extension;
    if !paired {
        return line(
            k,
            CheckState::Todo,
            "Not paired yet. Pair the browser extension first.",
        );
    }
    if !connected {
        return line(
            k,
            CheckState::Problem,
            "Paired, but not connected. Open the browser that has the Galamay extension, then check again.",
        );
    }
    match ext {
        Some(v) if v != app => line(
            k,
            CheckState::Todo,
            format!(
                "Connected. The extension is version {v} and this app is {app}. Use the same version of both."
            ),
        ),
        _ => line(k, CheckState::Ok, "Paired and connected."),
    }
}

/// What is wrong with a granted folder, when anything is.
fn folder_problem(path: &Path) -> Option<&'static str> {
    if !path.is_dir() {
        return Some("is not there");
    }
    match std::fs::read_dir(path) {
        Ok(mut entries) => first_entry_problem(entries.next()),
        Err(_) => Some("cannot be opened"),
    }
}

/// A folder that opens may still refuse to say what is in it.
fn first_entry_problem<T>(first: Option<std::io::Result<T>>) -> Option<&'static str> {
    matches!(first, Some(Err(_))).then_some("cannot be read")
}

async fn folders(paths: Vec<String>) -> CheckLine {
    let k = CheckKind::Folders;
    if paths.is_empty() {
        return line(
            k,
            CheckState::Todo,
            "No folder is granted yet, so the AI can open no file.",
        );
    }
    let total = paths.len();
    let until = tokio::time::Instant::now() + FOLDERS_WAIT;
    // Each on a thread of its own, so one that hangs hides no other.
    let tries: Vec<_> = paths
        .into_iter()
        .map(|p| {
            let path = PathBuf::from(&p);
            (
                p,
                tokio::task::spawn_blocking(move || folder_problem(&path)),
            )
        })
        .collect();
    let mut bad = Vec::new();
    for (path, tried) in tries {
        let found = match tokio::time::timeout_at(until, tried).await {
            // A try that did not finish opened nothing.
            Ok(tried) => tried.unwrap_or(Some("cannot be opened")),
            Err(_) => Some("does not answer"),
        };
        if let Some(why) = found {
            bad.push((path, why));
        }
    }
    match bad.first() {
        None => line(
            k,
            CheckState::Ok,
            format!("{} can be opened.", plural(total, "folder", "folders")),
        ),
        Some((path, why)) => {
            let rest = match bad.len() - 1 {
                0 => String::new(),
                n => format!(" The same goes for {n} more."),
            };
            line(
                k,
                CheckState::Problem,
                format!(
                    "{path} {why}.{rest} Connect its drive or remove the folder from the list."
                ),
            )
        }
    }
}

/// `answers`: each asked page's site name with what it answered.
fn pages(connected: bool, answers: &[(String, Option<ProbeReport>)]) -> CheckLine {
    let k = CheckKind::Page;
    if !connected {
        return line(
            k,
            CheckState::Todo,
            "Checked once the extension is connected.",
        );
    }
    if answers.is_empty() {
        return line(
            k,
            CheckState::Todo,
            "No chat that uses Galamay is open. Open one, and if the side panel offers it choose \"Use Galamay in this chat\", then check again.",
        );
    }
    if let Some((site, _)) = answers
        .iter()
        .find(|(_, r)| r.as_ref().is_some_and(|r| !r.ok))
    {
        return line(
            k,
            CheckState::Problem,
            format!(
                "The page of {site} does not look the way Galamay expects. Make sure you are signed in there and reload the page. If it stays so, the site has changed and Galamay needs an update."
            ),
        );
    }
    if let Some((site, _)) = answers.iter().find(|(_, r)| r.is_none()) {
        return line(
            k,
            CheckState::Problem,
            format!("The page of {site} did not answer. Reload it, then check again."),
        );
    }
    line(
        k,
        CheckState::Ok,
        format!(
            "{} open, and Galamay finds what it needs there.",
            plural(answers.len(), "chat is", "chats are")
        ),
    )
}

impl AppCore {
    /// Tries what Galamay needs, one line each in a fixed order.
    pub async fn self_check(&self) -> Result<Vec<CheckLine>, AppError> {
        // Asked for once: one that Galamay quits under goes on to its end, and
        // the quit waits for it.
        let engine = self.engine().await?;
        let cannot = |e: std::io::Error| EngineError::Io(e.to_string());
        let status = galamay_node::fault::at("selfcheck.status", self.data_dir())
            .map_err(cannot)
            .and(engine.status().await)?;
        let dir = self.data_dir().to_path_buf();
        let stored = tokio::task::spawn_blocking(move || storage(&dir));
        let granted = galamay_node::fault::at("selfcheck.folders", self.data_dir())
            .map_err(cannot)
            .and(engine.scopes().await)?;
        let opened = folders(granted.into_iter().map(|s| s.path).collect()).await;
        let mut asked = Vec::new();
        if status.connected {
            let open = galamay_node::fault::at("selfcheck.chats", self.data_dir())
                .map_err(cannot)
                .and(engine.chats().await)?;
            for c in open.into_iter().filter(|c| c.present).take(MAX_PAGES) {
                let engine = &engine;
                asked.push(async move {
                    let answer = engine.probe_chat(c.tab).await.ok();
                    (
                        c.chat
                            .site_name
                            .or(c.chat.site)
                            .as_deref()
                            .unwrap_or("this chat")
                            .to_owned(),
                        answer,
                    )
                });
            }
        }
        // All at once: each may take as long as a page may.
        let answers = futures_util::future::join_all(asked).await;
        let unfinished = AppError::Failed("The check could not be finished.".into());
        stored.await.ok().ok_or(unfinished).map(|stored| {
            vec![
                stored,
                extension(
                    status.paired_origin.is_some(),
                    status.connected,
                    status.ext_version.as_deref(),
                    env!("CARGO_PKG_VERSION"),
                ),
                opened,
                pages(status.connected, &answers),
            ]
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::common::Env;

    #[test]
    fn the_data_folder_is_tried_and_left_as_it_was() {
        let t = tempfile::tempdir().unwrap();
        assert_eq!(storage(t.path()).state, CheckState::Ok);
        assert_eq!(std::fs::read_dir(t.path()).unwrap().count(), 0);
        let gone = storage(&t.path().join("missing"));
        assert_eq!(gone.state, CheckState::Problem);
    }

    #[test]
    fn the_extension_line_says_what_is_missing() {
        let s = |p, c, v| extension(p, c, v, "0.2.0").state;
        assert_eq!(s(false, false, None), CheckState::Todo);
        assert_eq!(s(true, false, None), CheckState::Problem);
        assert_eq!(s(true, true, Some("0.2.0")), CheckState::Ok);
        assert_eq!(s(true, true, Some("0.1.0")), CheckState::Todo);
    }

    #[tokio::test]
    async fn a_folder_that_is_gone_is_named() {
        let t = tempfile::tempdir().unwrap();
        let here = t.path().display().to_string();
        let gone = t.path().join("gone").display().to_string();
        assert_eq!(folders(vec![]).await.state, CheckState::Todo);
        assert_eq!(folders(vec![here.clone()]).await.state, CheckState::Ok);
        let l = folders(vec![here, gone.clone()]).await;
        assert_eq!(l.state, CheckState::Problem);
        assert!(l.detail.starts_with(&format!("{gone} is not there.")));
    }

    #[test]
    fn a_folder_in_the_way_of_the_check_file_is_reported_as_a_problem() {
        let t = tempfile::tempdir().unwrap();
        std::fs::create_dir(t.path().join(CHECK_FILE)).unwrap();
        let l = storage(t.path());
        assert_eq!(l.state, CheckState::Problem);
        assert!(l.detail.contains("could not write"), "{}", l.detail);
        assert!(t.path().join(CHECK_FILE).is_dir(), "left as it was");
    }

    #[test]
    fn a_file_left_by_a_stopped_check_does_not_make_the_next_one_fail() {
        let t = tempfile::tempdir().unwrap();
        std::fs::write(t.path().join(CHECK_FILE), b"left").unwrap();
        assert_eq!(storage(t.path()).state, CheckState::Ok);
        assert!(!t.path().join(CHECK_FILE).exists());
    }

    #[test]
    fn a_connected_extension_that_names_no_version_is_fine() {
        let l = extension(true, true, None, "0.2.0");
        assert_eq!(l.state, CheckState::Ok);
    }

    fn answer(ok: bool) -> Option<ProbeReport> {
        Some(ProbeReport {
            tab: 1,
            provider: "chatgpt".into(),
            ok,
            checks: Vec::new(),
            busy: false,
            composer_chars: 0,
            took_ms: 1,
            at_ms: 1,
        })
    }

    #[test]
    fn the_page_line_names_the_first_page_that_does_not_work() {
        let asked = |answers: &[(&str, Option<ProbeReport>)]| {
            let answers: Vec<_> = answers
                .iter()
                .map(|(s, r)| ((*s).to_owned(), r.clone()))
                .collect();
            pages(true, &answers)
        };
        assert_eq!(pages(false, &[]).state, CheckState::Todo);
        assert!(asked(&[]).detail.starts_with("No chat"));
        let one = asked(&[("A", answer(true))]);
        assert_eq!(one.state, CheckState::Ok);
        assert!(one.detail.starts_with("1 chat is open"), "{}", one.detail);
        let two = asked(&[("A", answer(true)), ("B", answer(true))]);
        assert!(two.detail.starts_with("2 chats are open"), "{}", two.detail);
        // A page that looks wrong is named before one that said nothing.
        let wrong = asked(&[("Silent", None), ("Changed", answer(false))]);
        assert_eq!(wrong.state, CheckState::Problem);
        assert!(wrong.detail.contains("page of Changed"), "{}", wrong.detail);
        let silent = asked(&[("A", answer(true)), ("Silent", None)]);
        assert_eq!(silent.state, CheckState::Problem);
        assert!(
            silent.detail.contains("Silent did not answer"),
            "{}",
            silent.detail
        );
    }

    #[tokio::test]
    async fn more_than_one_folder_that_is_gone_is_counted() {
        let t = tempfile::tempdir().unwrap();
        let at = |n: &str| t.path().join(n).display().to_string();
        let l = folders(vec![at("a"), at("b"), at("c")]).await;
        assert_eq!(l.state, CheckState::Problem);
        assert!(
            l.detail.contains("The same goes for 2 more."),
            "{}",
            l.detail
        );
        let here = t.path().display().to_string();
        let both = folders(vec![here.clone(), here]).await;
        assert_eq!(both.detail, "2 folders can be opened.");
    }

    /// A folder that another program holds so that nobody else may list it.
    #[cfg(windows)]
    #[tokio::test]
    async fn a_folder_that_cannot_be_listed_is_named() {
        use std::os::windows::fs::OpenOptionsExt as _;
        // FILE_FLAG_BACKUP_SEMANTICS, which opens a folder.
        const FOLDER: u32 = 0x0200_0000;
        let t = tempfile::tempdir().unwrap();
        let held = t.path().join("held");
        std::fs::create_dir(&held).unwrap();
        let _hold = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .custom_flags(FOLDER)
            .open(&held)
            .unwrap();
        let path = held.display().to_string();
        let l = folders(vec![path.clone()]).await;
        assert_eq!(l.state, CheckState::Problem);
        assert!(
            l.detail.starts_with(&format!("{path} cannot be opened.")),
            "{}",
            l.detail
        );
    }

    /// The one thread that opens folders is taken, so the folder is never
    /// looked at, as on a drive that hangs.
    #[test]
    fn a_folder_that_does_not_answer_is_named_after_the_wait() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .max_blocking_threads(1)
            .build()
            .unwrap();
        let t = tempfile::tempdir().unwrap();
        let path = t.path().display().to_string();
        let (release, held) = std::sync::mpsc::channel::<()>();
        let begun = std::time::Instant::now();
        let l = runtime.block_on(async {
            let busy = tokio::task::spawn_blocking(move || held.recv());
            let l = folders(vec![path.clone()]).await;
            release.send(()).unwrap();
            let _ = busy.await;
            l
        });
        assert!(begun.elapsed() >= FOLDERS_WAIT);
        assert_eq!(l.state, CheckState::Problem);
        assert!(
            l.detail.starts_with(&format!("{path} does not answer.")),
            "{}",
            l.detail
        );
    }

    #[test]
    fn what_came_back_changed_or_could_not_be_removed_is_a_problem() {
        let fine = || Ok(b"galamay".to_vec());
        assert!(came_back(fine(), Ok(())).is_ok());
        let changed = came_back(Ok(b"gala".to_vec()), Ok(())).unwrap_err();
        assert!(changed.to_string().contains("came back changed"));
        let unread = Err(std::io::Error::other("unreadable"));
        assert_eq!(
            came_back(unread, Ok(())).unwrap_err().to_string(),
            "unreadable"
        );
        let kept = Err(std::io::Error::other("held"));
        assert_eq!(came_back(fine(), kept).unwrap_err().to_string(), "held");
    }

    #[test]
    fn a_folder_that_opens_and_cannot_say_what_is_in_it_is_named() {
        let broken: Option<std::io::Result<()>> = Some(Err(std::io::Error::other("x")));
        assert_eq!(first_entry_problem(broken), Some("cannot be read"));
        assert_eq!(first_entry_problem(Some(Ok(()))), None);
        assert_eq!(first_entry_problem::<()>(None), None);
    }

    /// The check is made of questions to the engine; one that is refused ends
    /// it with that answer, not with a line that says all is well.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_question_the_engine_cannot_answer_ends_the_check_with_an_error() {
        let mut env = Env::new().await;
        let mut c = env.session().await;
        c.chat_ready(1).await;
        for point in ["selfcheck.status", "selfcheck.folders", "selfcheck.chats"] {
            let armed = galamay_node::fault::arm(
                point,
                env.data.path(),
                0,
                std::io::ErrorKind::PermissionDenied,
            );
            assert!(env.core.self_check().await.is_err(), "{point}");
            assert_eq!(armed.fired(), 1, "{point}");
        }
        assert_eq!(env.core.self_check().await.unwrap().len(), 4);
        env.core.shutdown().await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_check_that_galamay_quits_under_is_finished_and_later_ones_are_refused() {
        let env = Env::new().await;
        let (check, ()) = tokio::join!(biased; env.core.self_check(), env.core.shutdown());
        assert_eq!(check.unwrap().len(), 4);
        assert_eq!(env.core.self_check().await, Err(AppError::engine_down()));
    }
}
