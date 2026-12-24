//! Screenshots on Linux and macOS, by the system's own programs.
//!
//! No library takes the picture: a program that the system already has does
//! (`screencapture` on macOS; `grim`, `gnome-screenshot`, `spectacle`,
//! `scrot`, `import` or `maim` on Linux). It is found only in fixed system
//! folders, never through a PATH, is started without a shell, with only the
//! variables it needs, without input and with a time limit, and writes a PNG
//! into a private folder that is removed afterwards.
//!
//! Everything here is plain code that runs on every system: the choice of
//! program, its arguments, the check of what it wrote and the wording of
//! what went wrong. Only [`SystemRunner`] starts a program; tests give the
//! [`Grabber`] a runner of their own.
//!
//! The module is built on every system so that its tests run everywhere; only
//! Linux and macOS use it for real.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use image::ImageReader;

use super::report::plain;
use super::{RawImage, ScreenSource, WindowChoice};

/// The only folders a screenshot program is looked for in.
const FOLDERS: [&str; 3] = ["/usr/bin", "/usr/local/bin", "/bin"];
/// The macOS program, by its fixed place.
const MAC_SHOT: &str = "/usr/sbin/screencapture";
/// The macOS program that lists the displays, by its fixed place.
const MAC_DISPLAYS: &str = "/usr/sbin/system_profiler";
/// How long one program may run.
const RUN_TIME: Duration = Duration::from_secs(20);
/// The largest picture file that is read, in bytes.
const FILE_MAX: u64 = 96 * 1024 * 1024;
/// The largest picture that is decoded, in pixels on a side.
const SIDE_MAX: u32 = 16_384;
/// The most memory decoding a picture may use, in bytes.
const DECODE_MAX: u64 = 768 * 1024 * 1024;
/// The most that is kept of what a program prints.
const OUT_MAX: usize = 1024 * 1024;
const ERR_MAX: usize = 4_096;

/// The variables a screenshot program gets, of those Galamay has, besides the
/// `LC_` ones: what it needs to reach the screen and the desktop. Keys and
/// tokens that are in the environment are not passed on.
const KEPT: [&str; 25] = [
    "DISPLAY",
    "XAUTHORITY",
    "WAYLAND_DISPLAY",
    "XDG_RUNTIME_DIR",
    "DBUS_SESSION_BUS_ADDRESS",
    "XDG_SESSION_TYPE",
    "XDG_SESSION_DESKTOP",
    "XDG_CURRENT_DESKTOP",
    "DESKTOP_SESSION",
    "KDE_FULL_SESSION",
    "KDE_SESSION_VERSION",
    "QT_QPA_PLATFORM",
    "XDG_CONFIG_HOME",
    "XDG_CONFIG_DIRS",
    "XDG_DATA_HOME",
    "XDG_DATA_DIRS",
    "XDG_CACHE_HOME",
    "HOME",
    "USER",
    "LOGNAME",
    "LANG",
    "LANGUAGE",
    "TMPDIR",
    "TZ",
    "__CF_USER_TEXT_ENCODING",
];
/// Their `PATH`, for a program they start themselves.
const PATH: &str = "/usr/bin:/usr/local/bin:/bin:/usr/sbin:/sbin";

/// The environment of a screenshot program: of `vars`, after the `changes`
/// every program Galamay starts gets (see [`crate::clean_env`]), those in
/// [`KEPT`].
fn program_env(
    vars: impl IntoIterator<Item = (OsString, OsString)>,
    changes: Vec<(OsString, Option<OsString>)>,
) -> BTreeMap<OsString, OsString> {
    let mut env: BTreeMap<OsString, OsString> = vars.into_iter().collect();
    for (k, v) in changes {
        match v {
            Some(v) => env.insert(k, v),
            None => env.remove(&k),
        };
    }
    env.retain(|k, _| {
        k.to_str()
            .is_some_and(|k| KEPT.contains(&k) || k.starts_with("LC_"))
    });
    env.insert("PATH".into(), PATH.into());
    env
}

/// What every window call answers where windows cannot be captured.
pub(super) const ONLY_SCREEN: &str = "on this system only the whole screen can be captured, not a single window. Ask for the screen instead";

const MAC_HINT: &str = "Galamay may not be allowed to record the screen: allow it in System Settings, under Privacy and Security, Screen Recording, then quit Galamay and start it again";

/// The kind of graphical session the picture is taken from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Session {
    Mac,
    Wayland,
    X11,
}

/// Which session this is, from the macOS flag and the environment.
pub(super) fn session(mac: bool, var: &dyn Fn(&str) -> Option<String>) -> Option<Session> {
    if mac {
        return Some(Session::Mac);
    }
    let set = |k: &str| var(k).is_some_and(|v| !v.trim().is_empty());
    match var("XDG_SESSION_TYPE")
        .map(|v| v.trim().to_ascii_lowercase())
        .as_deref()
    {
        Some("wayland") => return Some(Session::Wayland),
        Some("x11") => return Some(Session::X11),
        _ => {}
    }
    if set("WAYLAND_DISPLAY") {
        Some(Session::Wayland)
    } else if set("DISPLAY") {
        Some(Session::X11)
    } else {
        None
    }
}

/// A program that can take the picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Shot {
    Mac,
    Grim,
    GnomeScreenshot,
    Spectacle,
    Scrot,
    Import,
    Maim,
}

/// On Wayland, in the order they are tried. The programs for X11 would see
/// only what runs through XWayland there.
const WAYLAND: [Shot; 3] = [Shot::Grim, Shot::GnomeScreenshot, Shot::Spectacle];
/// On X11, in the order they are tried.
const X11: [Shot; 5] = [
    Shot::GnomeScreenshot,
    Shot::Spectacle,
    Shot::Scrot,
    Shot::Import,
    Shot::Maim,
];

impl Shot {
    /// The file name of the program.
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Mac => "screencapture",
            Self::Grim => "grim",
            Self::GnomeScreenshot => "gnome-screenshot",
            Self::Spectacle => "spectacle",
            Self::Scrot => "scrot",
            Self::Import => "import",
            Self::Maim => "maim",
        }
    }

    /// The arguments that write the whole screen to `file` as a PNG. The file
    /// is always the last one. `display` is the macOS display, 1 the main one.
    pub(super) fn args(self, file: &Path, display: u32) -> Vec<OsString> {
        let f = file.as_os_str().to_owned();
        let words = |w: &[&str]| w.iter().map(OsString::from).collect::<Vec<_>>();
        let mut a = match self {
            Self::Mac => {
                let mut a = words(&["-x", "-t", "png", "-D"]);
                a.push(display.to_string().into());
                a
            }
            Self::Grim | Self::Scrot | Self::Maim => Vec::new(),
            Self::GnomeScreenshot => words(&["-f"]),
            Self::Spectacle => words(&["-f", "-b", "-n", "-o"]),
            Self::Import => words(&["-window", "root"]),
        };
        a.push(f);
        a
    }
}

/// What a program did.
#[derive(Debug)]
pub(super) struct Exit {
    /// Its exit code; `None` when the system stopped it.
    pub code: Option<i32>,
    /// What it printed, cut.
    pub stdout: Vec<u8>,
    /// What it printed as errors, cut.
    pub stderr: String,
    /// It was stopped for taking longer than the limit.
    pub timed_out: bool,
}

/// Starts a program. `Err` is why it could not be started.
pub(super) trait Runner: Send + Sync {
    fn run(&self, program: &Path, args: &[OsString], limit: Duration) -> Result<Exit, String>;
}

/// The one place a program is started: no shell, no input, only the variables
/// it needs, no window and a time limit.
pub(super) struct SystemRunner;

fn reader(mut r: impl Read + Send + 'static, cap: usize) -> mpsc::Receiver<Vec<u8>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = r.by_ref().take(cap as u64).read_to_end(&mut buf);
        let _ = tx.send(buf);
        // Whatever follows is read and dropped, so the program never waits.
        let _ = std::io::copy(&mut r, &mut std::io::sink());
    });
    rx
}

fn collected(rx: Option<mpsc::Receiver<Vec<u8>>>) -> Vec<u8> {
    rx.and_then(|rx| rx.recv_timeout(Duration::from_millis(500)).ok())
        .unwrap_or_default()
}

impl Runner for SystemRunner {
    fn run(&self, program: &Path, args: &[OsString], limit: Duration) -> Result<Exit, String> {
        let mut cmd = Command::new(program);
        cmd.args(args)
            .env_clear()
            .envs(program_env(
                std::env::vars_os(),
                galamay_node::childenv::changes(),
            ))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = cmd.spawn().map_err(|e| e.to_string())?;
        let out = child.stdout.take().map(|r| reader(r, OUT_MAX));
        let err = child.stderr.take().map(|r| reader(r, ERR_MAX));
        let started = Instant::now();
        let (code, timed_out) = loop {
            match galamay_node::fault::at("grab.wait", program).and_then(|()| child.try_wait()) {
                Ok(Some(status)) => break (status.code(), false),
                Ok(None) if started.elapsed() < limit => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                Ok(None) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break (None, true);
                }
                Err(e) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(e.to_string());
                }
            }
        };
        Ok(Exit {
            code,
            stdout: collected(out),
            stderr: String::from_utf8_lossy(&collected(err)).into_owned(),
            timed_out,
        })
    }
}

/// A folder only this user can enter, made for one picture and removed with
/// everything in it when this is dropped.
struct PrivateDir(PathBuf);

impl PrivateDir {
    fn new(parent: &Path) -> Result<Self, String> {
        Self::named_by(parent, crate::secure::fill_random)
    }

    /// The folder's name comes from what `random` gives.
    fn named_by<E: std::fmt::Display>(
        parent: &Path,
        random: impl Fn(&mut [u8]) -> Result<(), E>,
    ) -> Result<Self, String> {
        for _ in 0..8 {
            let mut id = [0u8; 12];
            random(&mut id).map_err(|e| format!("no private folder could be made ({e})"))?;
            let name: String = id.iter().map(|b| format!("{b:02x}")).collect();
            let path = parent.join(format!("galamay-shot-{name}"));
            #[cfg(unix)]
            let b = {
                use std::os::unix::fs::DirBuilderExt;
                let mut b = std::fs::DirBuilder::new();
                b.mode(0o700);
                b
            };
            #[cfg(not(unix))]
            let b = std::fs::DirBuilder::new();
            match b.create(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(format!("no private folder could be made ({e})")),
            }
        }
        Err("no private folder could be made".to_owned())
    }
}

impl Drop for PrivateDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Why one program did not give a picture.
struct Failure {
    why: String,
    timed_out: bool,
}

fn failed(why: impl Into<String>) -> Failure {
    Failure {
        why: why.into(),
        timed_out: false,
    }
}

/// The first line a program wrote that says something, made safe to show.
fn first_words(text: &str) -> String {
    let line = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    plain(line, 160)
}

/// The decoded picture of a PNG file written by a screenshot program.
fn read_picture(file: &Path) -> Result<RawImage, Failure> {
    let (f, len) = std::fs::File::open(file)
        .and_then(|f| f.metadata().map(|m| (f, m.len())))
        .map_err(|_| failed("wrote no picture"))?;
    if len == 0 {
        return Err(failed("wrote an empty file"));
    }
    if len > FILE_MAX {
        return Err(failed("wrote a picture that is too large to read"));
    }
    let mut bytes = Vec::new();
    galamay_node::fault::at("grab.read_picture", file)
        .and_then(|()| f.take(FILE_MAX).read_to_end(&mut bytes))
        .map_err(|_| failed("wrote a picture that could not be read"))?;
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err(failed("wrote something that is not a PNG picture"));
    }
    let mut reader = ImageReader::with_format(std::io::Cursor::new(bytes), image::ImageFormat::Png);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(SIDE_MAX);
    limits.max_image_height = Some(SIDE_MAX);
    limits.max_alloc = Some(DECODE_MAX);
    reader.limits(limits);
    let img = reader
        .decode()
        .map_err(|_| failed("wrote a picture that cannot be read"))?
        .into_rgba8();
    with_something_in_it(img)
}

/// A decoder refuses a PNG without a side already; this holds all the same.
fn with_something_in_it(img: image::RgbaImage) -> Result<RawImage, Failure> {
    if img.width() == 0 || img.height() == 0 {
        return Err(failed("wrote a picture with nothing in it"));
    }
    Ok(super::desktop::raw(img))
}

/// How many displays the JSON of `system_profiler SPDisplaysDataType -json`
/// lists, or `None` when it lists none or is not that JSON.
pub(super) fn count_displays(json: &[u8]) -> Option<u32> {
    let v: serde_json::Value = serde_json::from_slice(json).ok()?;
    let n: usize = v
        .get("SPDisplaysDataType")?
        .as_array()?
        .iter()
        .filter_map(|card| card.get("spdisplays_ndrvs")?.as_array().map(Vec::len))
        .sum();
    u32::try_from(n).ok().filter(|n| *n > 0)
}

type Exists = Box<dyn Fn(&Path) -> bool + Send + Sync>;
type Var = Box<dyn Fn(&str) -> Option<String> + Send + Sync>;

/// Takes pictures of the screen with the system's programs.
pub(super) struct Grabber {
    runner: Arc<dyn Runner>,
    /// Whether a program is there and can run.
    exists: Exists,
    /// A variable of the environment.
    var: Var,
    mac: bool,
    limit: Duration,
    /// Where the private folders are made.
    temp: PathBuf,
}

impl Grabber {
    pub(super) fn new(
        runner: Arc<dyn Runner>,
        exists: Exists,
        var: Var,
        mac: bool,
        temp: PathBuf,
    ) -> Self {
        Self {
            runner,
            exists,
            var,
            mac,
            limit: RUN_TIME,
            temp,
        }
    }

    /// The real one: this system's programs and environment.
    pub(super) fn system() -> Self {
        Self::new(
            Arc::new(SystemRunner),
            Box::new(super::real::may_run),
            Box::new(|k| std::env::var(k).ok()),
            cfg!(target_os = "macos"),
            std::env::temp_dir(),
        )
    }

    fn session(&self) -> Result<Session, String> {
        session(self.mac, &*self.var).ok_or_else(|| {
            "no graphical session was found (neither WAYLAND_DISPLAY nor DISPLAY is set), so there is no screen to capture"
                .to_owned()
        })
    }

    fn find(&self, name: &str) -> Option<PathBuf> {
        FOLDERS
            .iter()
            .map(|d| Path::new(d).join(name))
            .find(|p| (self.exists)(p))
    }

    /// The programs to try, in order, with where each is.
    fn plan(&self, session: Session) -> Result<Vec<(Shot, PathBuf)>, String> {
        let list: &[Shot] = match session {
            Session::Mac => {
                let p = PathBuf::from(MAC_SHOT);
                return if (self.exists)(&p) {
                    Ok(vec![(Shot::Mac, p)])
                } else {
                    Err(format!("the system program {MAC_SHOT} was not found"))
                };
            }
            Session::Wayland => &WAYLAND,
            Session::X11 => &X11,
        };
        let found: Vec<(Shot, PathBuf)> = list
            .iter()
            .filter_map(|s| self.find(s.name()).map(|p| (*s, p)))
            .collect();
        if found.is_empty() {
            let packages = if session == Session::Wayland {
                "grim (Sway and other wlroots desktops), gnome-screenshot (GNOME) or spectacle (KDE Plasma)"
            } else {
                "gnome-screenshot (GNOME), spectacle (KDE Plasma), scrot, maim, or imagemagick (it provides import)"
            };
            return Err(format!(
                "no program for screenshots was found in /usr/bin, /usr/local/bin or /bin. Install one of these packages: {packages}"
            ));
        }
        Ok(found)
    }

    /// One program, one try.
    fn attempt(
        &self,
        shot: Shot,
        program: &Path,
        file: &Path,
        display: u32,
    ) -> Result<RawImage, Failure> {
        let _ = std::fs::remove_file(file);
        let exit = self
            .runner
            .run(program, &shot.args(file, display), self.limit)
            .map_err(|e| failed(format!("could not be started ({})", first_words(&e))))?;
        if exit.timed_out {
            return Err(Failure {
                why: format!("did not finish within {} seconds", self.limit.as_secs()),
                timed_out: true,
            });
        }
        match exit.code {
            Some(0) => {}
            Some(c) => {
                // The home folder's path names the user: not for the AI.
                let mut printed = exit.stderr;
                if let Some(home) = (self.var)("HOME").filter(|h| h.len() > 1) {
                    printed = printed.replace(&home, "~");
                }
                let said = first_words(&printed);
                return Err(failed(if said.is_empty() {
                    format!("stopped with code {c}")
                } else {
                    format!("stopped with code {c} ({said})")
                }));
            }
            None => return Err(failed("was stopped by the system")),
        }
        read_picture(file)
    }

    /// The whole screen as a picture. `n` is the macOS display; on Linux the
    /// whole desktop, all its screens together, is screen 1.
    pub(super) fn capture(&self, n: u32) -> Result<RawImage, String> {
        let session = self.session()?;
        if session != Session::Mac && n != 1 {
            return Err(
                "on this system the whole desktop is captured as screen 1, and there is no other"
                    .to_owned(),
            );
        }
        let plan = self.plan(session)?;
        let dir = PrivateDir::new(&self.temp)?;
        let file = dir.0.join("screen.png");
        let mut notes = Vec::new();
        for (shot, program) in &plan {
            match self.attempt(*shot, program, &file, n) {
                Ok(img) => return Ok(img),
                Err(f) => {
                    notes.push(format!("{} {}", shot.name(), f.why));
                    // A program that hangs is not followed by another one: the
                    // wait would only grow.
                    if f.timed_out {
                        break;
                    }
                }
            }
        }
        let mut text = if notes.len() == 1 {
            notes.remove(0)
        } else {
            format!("no screenshot program worked: {}", notes.join("; "))
        };
        if session == Session::Mac {
            text.push_str(". ");
            text.push_str(MAC_HINT);
        }
        Err(text)
    }

    /// The displays of a Mac, or 1 when they cannot be counted.
    fn mac_displays(&self) -> u32 {
        let p = PathBuf::from(MAC_DISPLAYS);
        if !(self.exists)(&p) {
            return 1;
        }
        let args = [
            OsString::from("SPDisplaysDataType"),
            OsString::from("-json"),
        ];
        match self.runner.run(&p, &args, self.limit) {
            Ok(Exit {
                code: Some(0),
                stdout,
                timed_out: false,
                ..
            }) => count_displays(&stdout).unwrap_or(1),
            _ => 1,
        }
    }
}

impl ScreenSource for Grabber {
    fn screen_count(&self) -> Result<u32, String> {
        match self.session()? {
            Session::Mac => Ok(self.mac_displays()),
            _ => Ok(1),
        }
    }

    fn capture_screen(&self, n: u32) -> Result<RawImage, String> {
        self.capture(n)
    }

    fn windows(&self) -> Result<Vec<WindowChoice>, String> {
        Err(ONLY_SCREEN.to_owned())
    }

    fn capture_window(&self, _: u32) -> Result<RawImage, String> {
        Err(ONLY_SCREEN.to_owned())
    }

    fn windows_unsupported(&self) -> Option<String> {
        Some(ONLY_SCREEN.to_owned())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Mutex;

    type Act = Box<dyn Fn(&Path, &[OsString]) -> Result<Exit, String> + Send + Sync>;

    /// A runner that starts nothing: it records each call and lets a closure
    /// decide what the program did, such as writing its file.
    struct Stand {
        calls: Mutex<Vec<(PathBuf, Vec<OsString>)>>,
        act: Act,
    }

    impl Runner for Stand {
        fn run(&self, p: &Path, a: &[OsString], _: Duration) -> Result<Exit, String> {
            self.calls.lock().unwrap().push((p.to_owned(), a.to_vec()));
            (self.act)(p, a)
        }
    }

    /// A program that ended well and printed nothing.
    fn ok() -> Exit {
        Exit {
            code: Some(0),
            stdout: Vec::new(),
            stderr: String::new(),
            timed_out: false,
        }
    }

    fn png(w: u32, h: u32) -> Vec<u8> {
        let mut out = Vec::new();
        let rgba = [200u8, 100, 50, 255].repeat((w * h) as usize);
        image::ImageEncoder::write_image(
            image::codecs::png::PngEncoder::new(&mut out),
            &rgba,
            w,
            h,
            image::ExtendedColorType::Rgba8,
        )
        .unwrap();
        out
    }

    fn writes(bytes: Vec<u8>) -> Act {
        Box::new(move |_, a| {
            std::fs::write(a.last().unwrap(), &bytes).unwrap();
            Ok(ok())
        })
    }

    fn at(dir: &str, name: &str) -> PathBuf {
        Path::new(dir).join(name)
    }

    struct Rig {
        grabber: Grabber,
        stand: Arc<Stand>,
        temp: tempfile::TempDir,
        asked: Arc<Mutex<Vec<PathBuf>>>,
    }

    /// A grabber whose system has `present` and whose environment is `env`.
    fn rig(present: &[PathBuf], env: &[(&str, &str)], mac: bool, act: Act) -> Rig {
        let stand = Arc::new(Stand {
            calls: Mutex::new(Vec::new()),
            act,
        });
        let temp = tempfile::tempdir().unwrap();
        let asked = Arc::new(Mutex::new(Vec::new()));
        let present = present.to_vec();
        let asked_in = asked.clone();
        let env: HashMap<String, String> = env
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        let grabber = Grabber::new(
            stand.clone(),
            Box::new(move |p| {
                asked_in.lock().unwrap().push(p.to_owned());
                present.iter().any(|x| x == p)
            }),
            Box::new(move |k| env.get(k).cloned()),
            mac,
            temp.path().to_owned(),
        );
        Rig {
            grabber,
            stand,
            temp,
            asked,
        }
    }

    impl Rig {
        fn programs(&self) -> Vec<PathBuf> {
            self.stand
                .calls
                .lock()
                .unwrap()
                .iter()
                .map(|(p, _)| p.clone())
                .collect()
        }
        fn leftovers(&self) -> usize {
            std::fs::read_dir(self.temp.path()).unwrap().count()
        }
    }

    const WAY: &[(&str, &str)] = &[("XDG_SESSION_TYPE", "wayland"), ("WAYLAND_DISPLAY", "w-0")];
    const X: &[(&str, &str)] = &[("XDG_SESSION_TYPE", "x11"), ("DISPLAY", ":0")];

    #[test]
    fn the_session_is_read_from_the_environment() {
        let s = |mac: bool, env: &[(&str, &str)]| {
            let env: HashMap<String, String> = env
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect();
            session(mac, &|k| env.get(k).cloned())
        };
        assert_eq!(s(true, &[]), Some(Session::Mac));
        assert_eq!(s(false, WAY), Some(Session::Wayland));
        assert_eq!(s(false, X), Some(Session::X11));
        assert_eq!(
            s(false, &[("WAYLAND_DISPLAY", "w-0")]),
            Some(Session::Wayland)
        );
        assert_eq!(s(false, &[("DISPLAY", ":1")]), Some(Session::X11));
        // Both set and the session type says which one is meant.
        assert_eq!(
            s(false, &[("DISPLAY", ":0"), ("XDG_SESSION_TYPE", "wayland")]),
            Some(Session::Wayland)
        );
        // A login on a terminal says nothing; the display variables decide.
        assert_eq!(
            s(false, &[("XDG_SESSION_TYPE", "tty"), ("DISPLAY", ":0")]),
            Some(Session::X11)
        );
        assert_eq!(s(false, &[("DISPLAY", " ")]), None);
        assert_eq!(s(false, &[]), None);
    }

    #[test]
    fn each_program_gets_the_arguments_that_write_a_png_to_the_file() {
        let f = Path::new("out.png");
        let a = |s: Shot, n: u32| {
            s.args(f, n)
                .iter()
                .map(|x| x.to_string_lossy().into_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(a(Shot::Mac, 1), ["-x", "-t", "png", "-D", "1", "out.png"]);
        assert_eq!(a(Shot::Mac, 2), ["-x", "-t", "png", "-D", "2", "out.png"]);
        assert_eq!(a(Shot::Grim, 1), ["out.png"]);
        assert_eq!(a(Shot::GnomeScreenshot, 1), ["-f", "out.png"]);
        assert_eq!(a(Shot::Spectacle, 1), ["-f", "-b", "-n", "-o", "out.png"]);
        assert_eq!(a(Shot::Scrot, 1), ["out.png"]);
        assert_eq!(a(Shot::Import, 1), ["-window", "root", "out.png"]);
        assert_eq!(a(Shot::Maim, 1), ["out.png"]);
    }

    #[test]
    fn on_wayland_the_wayland_programs_that_exist_are_tried_in_order() {
        let present = [
            at("/usr/bin", "gnome-screenshot"),
            at("/usr/local/bin", "grim"),
            at("/usr/bin", "scrot"),
        ];
        let r = rig(
            &present,
            WAY,
            false,
            Box::new(|_, _| {
                Ok(Exit {
                    code: Some(1),
                    ..ok()
                })
            }),
        );
        assert!(r.grabber.capture(1).is_err());
        // scrot is an X11 program and is never tried on Wayland.
        assert_eq!(
            r.programs(),
            [
                at("/usr/local/bin", "grim"),
                at("/usr/bin", "gnome-screenshot")
            ]
        );
    }

    #[test]
    fn on_x11_the_programs_are_tried_in_the_given_order() {
        let names = ["maim", "import", "scrot", "spectacle", "gnome-screenshot"];
        let present: Vec<PathBuf> = names.iter().map(|n| at("/bin", n)).collect();
        let r = rig(
            &present,
            X,
            false,
            Box::new(|_, _| {
                Ok(Exit {
                    code: Some(1),
                    ..ok()
                })
            }),
        );
        let e = r.grabber.capture(1).unwrap_err();
        let order: Vec<String> = r
            .programs()
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            order,
            ["gnome-screenshot", "spectacle", "scrot", "import", "maim"]
        );
        for n in names {
            assert!(e.contains(n), "{e}");
        }
        assert!(e.starts_with("no screenshot program worked"), "{e}");
    }

    #[test]
    fn a_program_is_looked_for_only_in_the_fixed_system_folders() {
        let r = rig(
            &[
                PathBuf::from("/home/someone/bin/grim"),
                at("/opt/tools", "grim"),
            ],
            WAY,
            false,
            writes(png(8, 4)),
        );
        let e = r.grabber.capture(1).unwrap_err();
        assert!(e.contains("no program for screenshots was found"), "{e}");
        assert!(r.programs().is_empty());
        let asked = r.asked.lock().unwrap();
        assert!(!asked.is_empty());
        for p in asked.iter() {
            let parent = p.parent().unwrap();
            assert!(
                [
                    Path::new("/usr/bin"),
                    Path::new("/usr/local/bin"),
                    Path::new("/bin")
                ]
                .contains(&parent),
                "{}",
                p.display()
            );
        }
    }

    #[test]
    fn with_no_program_the_packages_to_install_are_named() {
        let w = rig(&[], WAY, false, writes(png(2, 2)))
            .grabber
            .capture(1)
            .unwrap_err();
        for p in ["grim", "gnome-screenshot", "spectacle"] {
            assert!(w.contains(p), "{w}");
        }
        assert!(!w.contains("scrot"), "{w}");
        let x = rig(&[], X, false, writes(png(2, 2)))
            .grabber
            .capture(1)
            .unwrap_err();
        for p in [
            "gnome-screenshot",
            "spectacle",
            "scrot",
            "maim",
            "imagemagick",
        ] {
            assert!(x.contains(p), "{x}");
        }
    }

    #[test]
    fn with_no_graphical_session_it_says_so() {
        let r = rig(&[at("/usr/bin", "grim")], &[], false, writes(png(2, 2)));
        let e = r.grabber.capture(1).unwrap_err();
        assert!(e.contains("no graphical session"), "{e}");
        assert!(r.grabber.screen_count().is_err());
        assert!(r.programs().is_empty());
    }

    #[test]
    fn a_picture_comes_back_and_nothing_is_left_behind() {
        let r = rig(&[at("/usr/bin", "grim")], WAY, false, writes(png(40, 20)));
        let img = r.grabber.capture(1).unwrap();
        assert_eq!((img.width, img.height), (40, 20));
        assert_eq!(img.rgba.len(), 40 * 20 * 4);
        assert_eq!(&img.rgba[..4], &[200, 100, 50, 255]);
        let calls = r.stand.calls.lock().unwrap();
        let file = PathBuf::from(calls[0].1.last().unwrap());
        // The file was in a folder made for it, inside the temporary folder.
        assert_ne!(file.parent().unwrap(), r.temp.path());
        assert_eq!(file.parent().unwrap().parent().unwrap(), r.temp.path());
        drop(calls);
        assert_eq!(r.leftovers(), 0);
    }

    #[test]
    fn a_failing_program_is_followed_by_the_next_one() {
        let n = Arc::new(Mutex::new(0));
        let n2 = n.clone();
        let good = png(10, 6);
        let r = rig(
            &[
                at("/usr/bin", "gnome-screenshot"),
                at("/usr/bin", "spectacle"),
            ],
            X,
            false,
            Box::new(move |_, a| {
                let mut n = n2.lock().unwrap();
                *n += 1;
                if *n == 1 {
                    Ok(Exit {
                        code: Some(2),
                        stderr: "no display".into(),
                        ..ok()
                    })
                } else {
                    std::fs::write(a.last().unwrap(), &good).unwrap();
                    Ok(ok())
                }
            }),
        );
        let img = r.grabber.capture(1).unwrap();
        assert_eq!((img.width, img.height), (10, 6));
        assert_eq!(r.programs().len(), 2);
        assert_eq!(r.leftovers(), 0);
    }

    fn fails_with(act: Act) -> (String, Rig) {
        let r = rig(&[at("/usr/bin", "grim")], WAY, false, act);
        let e = r.grabber.capture(1).unwrap_err();
        (e, r)
    }

    #[test]
    fn what_a_program_gets_wrong_is_reported_never_passed_on() {
        // A bad exit code, with what it said.
        let (e, r) = fails_with(Box::new(|_, _| {
            Ok(Exit {
                code: Some(3),
                stderr: "\ncompositor does not support it\nmore\n".into(),
                ..ok()
            })
        }));
        assert_eq!(
            e,
            "grim stopped with code 3 (compositor does not support it)"
        );
        assert_eq!(r.leftovers(), 0);

        // Even a good-looking file does not count after a bad exit code.
        let good = png(4, 4);
        let (e, _) = fails_with(Box::new(move |_, a| {
            std::fs::write(a.last().unwrap(), &good).unwrap();
            Ok(Exit {
                code: Some(1),
                ..ok()
            })
        }));
        assert!(e.contains("stopped with code 1"), "{e}");

        // Stopped by a signal.
        let (e, _) = fails_with(Box::new(|_, _| Ok(Exit { code: None, ..ok() })));
        assert_eq!(e, "grim was stopped by the system");

        // No file.
        let (e, _) = fails_with(Box::new(|_, _| Ok(ok())));
        assert_eq!(e, "grim wrote no picture");

        // An empty file.
        let (e, _) = fails_with(writes(Vec::new()));
        assert_eq!(e, "grim wrote an empty file");

        // Text, an image of another kind, and a PNG that is cut short.
        let (e, _) = fails_with(writes(b"Cannot open display".to_vec()));
        assert_eq!(e, "grim wrote something that is not a PNG picture");
        let (e, _) = fails_with(writes(b"\xff\xd8\xff\xe0 jpeg".to_vec()));
        assert!(e.contains("not a PNG picture"), "{e}");
        let mut cut = png(30, 30);
        cut.truncate(40);
        let (e, _) = fails_with(writes(cut));
        assert_eq!(e, "grim wrote a picture that cannot be read");

        // A program that cannot be started.
        let (e, _) = fails_with(Box::new(|_, _| Err("permission denied".into())));
        assert_eq!(e, "grim could not be started (permission denied)");
    }

    #[test]
    fn what_a_program_says_is_made_safe_to_show() {
        let (e, _) = fails_with(Box::new(|_, _| {
            Ok(Exit {
                code: Some(1),
                stderr: "bad \u{1b}[31mred\u{202E}x\u{7}".into(),
                ..ok()
            })
        }));
        assert!(
            !e.contains('\u{1b}') && !e.contains('\u{202E}') && !e.contains('\u{7}'),
            "{e:?}"
        );
    }

    #[test]
    fn the_home_folder_is_not_named_in_what_a_program_said() {
        let r = rig(
            &[at("/usr/bin", "grim")],
            &[("WAYLAND_DISPLAY", "w-0"), ("HOME", "/home/someone")],
            false,
            Box::new(|_, _| {
                Ok(Exit {
                    code: Some(1),
                    stderr: "cannot read /home/someone/.config/grim".into(),
                    ..ok()
                })
            }),
        );
        assert_eq!(
            r.grabber.capture(1).unwrap_err(),
            "grim stopped with code 1 (cannot read ~/.config/grim)"
        );
    }

    #[test]
    fn a_program_gets_what_it_needs_for_the_screen_and_no_secrets() {
        let needed = [
            "DISPLAY",
            "WAYLAND_DISPLAY",
            "XDG_RUNTIME_DIR",
            "DBUS_SESSION_BUS_ADDRESS",
            "XAUTHORITY",
            "HOME",
            "LC_TIME",
        ];
        let withheld = [
            "SOME_API_KEY",
            "GITHUB_TOKEN",
            "AWS_SECRET_ACCESS_KEY",
            "SSH_AUTH_SOCK",
            "LD_PRELOAD",
            "LD_LIBRARY_PATH",
            "GALAMAY_DATA",
        ];
        let vars = needed
            .iter()
            .chain(&withheld)
            .chain(&["PATH"])
            .map(|k| (OsString::from(k), OsString::from("x")));
        let env = program_env(vars, Vec::new());
        for k in needed {
            assert_eq!(env.get(&OsString::from(k)), Some(&"x".into()), "{k}");
        }
        for k in withheld {
            assert!(!env.contains_key(&OsString::from(k)), "{k}");
        }
        assert_eq!(env[&OsString::from("PATH")], PATH);
        assert_eq!(env.len(), needed.len() + 1);

        // What is taken out for every program Galamay starts stays out.
        let env = program_env(
            [("XDG_DATA_DIRS", "/tmp/.mount_x/usr/share")].map(|(k, v)| (k.into(), v.into())),
            vec![("XDG_DATA_DIRS".into(), None)],
        );
        assert!(!env.contains_key(&OsString::from("XDG_DATA_DIRS")));
    }

    /// Cargo gives the tests variables of its own, which a program started
    /// for a screenshot must not see.
    #[cfg(unix)]
    #[test]
    fn the_real_runner_starts_a_program_without_the_other_variables() {
        assert!(std::env::var_os("CARGO_MANIFEST_DIR").is_some());
        let e = SystemRunner
            .run(Path::new("/usr/bin/env"), &[], Duration::from_secs(10))
            .unwrap();
        let said = String::from_utf8_lossy(&e.stdout);
        assert!(said.contains(&format!("PATH={PATH}")), "{said}");
        assert!(!said.contains("CARGO_"), "{said}");
    }

    #[test]
    fn a_program_that_takes_too_long_is_reported_and_no_other_is_tried() {
        let r = rig(
            &[
                at("/usr/bin", "gnome-screenshot"),
                at("/usr/bin", "spectacle"),
            ],
            X,
            false,
            Box::new(|_, _| {
                Ok(Exit {
                    timed_out: true,
                    ..ok()
                })
            }),
        );
        let e = r.grabber.capture(1).unwrap_err();
        assert_eq!(e, "gnome-screenshot did not finish within 20 seconds");
        assert_eq!(r.programs().len(), 1);
        assert_eq!(r.leftovers(), 0);
    }

    #[test]
    fn linux_has_one_screen_and_no_windows() {
        let r = rig(&[at("/usr/bin", "grim")], WAY, false, writes(png(6, 6)));
        assert_eq!(r.grabber.screen_count(), Ok(1));
        let e = r.grabber.capture_screen(2).unwrap_err();
        assert!(e.contains("screen 1"), "{e}");
        assert!(r.programs().is_empty());
        assert!(r.grabber.capture_screen(1).is_ok());
        for e in [
            r.grabber.windows().unwrap_err(),
            r.grabber.capture_window(1).unwrap_err(),
            r.grabber.windows_unsupported().unwrap(),
        ] {
            assert!(e.contains("only the whole screen can be captured"), "{e}");
        }
    }

    #[test]
    fn macos_runs_its_own_program_for_the_chosen_display() {
        let r = rig(&[PathBuf::from(MAC_SHOT)], &[], true, writes(png(12, 8)));
        let img = r.grabber.capture_screen(2).unwrap();
        assert_eq!((img.width, img.height), (12, 8));
        let calls = r.stand.calls.lock().unwrap();
        assert_eq!(calls[0].0, PathBuf::from(MAC_SHOT));
        let a: Vec<String> = calls[0]
            .1
            .iter()
            .map(|x| x.to_string_lossy().into_owned())
            .collect();
        assert_eq!(&a[..5], ["-x", "-t", "png", "-D", "2"]);
        assert_eq!(a.len(), 6);
    }

    #[test]
    fn macos_failures_say_where_to_allow_the_screen() {
        for act in [
            Box::new(|_: &Path, _: &[OsString]| {
                Ok(Exit {
                    code: Some(1),
                    stderr: "could not create image from display".into(),
                    ..ok()
                })
            }) as Act,
            Box::new(|_, _| Ok(ok())),
            writes(Vec::new()),
        ] {
            let r = rig(&[PathBuf::from(MAC_SHOT)], &[], true, act);
            let e = r.grabber.capture(1).unwrap_err();
            assert!(e.starts_with("screencapture "), "{e}");
            assert!(
                e.contains("System Settings, under Privacy and Security, Screen Recording"),
                "{e}"
            );
        }
        // The program itself missing is another failure, with no permission.
        let r = rig(&[], &[], true, writes(png(2, 2)));
        let e = r.grabber.capture(1).unwrap_err();
        assert!(e.contains("/usr/sbin/screencapture was not found"), "{e}");
        assert!(!e.contains("Screen Recording"), "{e}");
    }

    #[test]
    fn the_displays_of_a_mac_are_counted_from_its_own_listing() {
        let json = br#"{"SPDisplaysDataType":[{"_name":"gpu","spdisplays_ndrvs":[{"_name":"a"},{"_name":"b"}]},{"_name":"gpu2"}]}"#;
        assert_eq!(count_displays(json), Some(2));
        assert_eq!(
            count_displays(br#"{"SPDisplaysDataType":[{"_name":"gpu"}]}"#),
            None
        );
        assert_eq!(count_displays(b"not json"), None);
        assert_eq!(count_displays(br#"{"other":1}"#), None);

        let listing = json.to_vec();
        let r = rig(
            &[PathBuf::from(MAC_SHOT), PathBuf::from(MAC_DISPLAYS)],
            &[],
            true,
            Box::new(move |p, a| {
                assert_eq!(p, Path::new(MAC_DISPLAYS));
                assert_eq!(a, [OsString::from("SPDisplaysDataType"), "-json".into()]);
                Ok(Exit {
                    code: Some(0),
                    stdout: listing.clone(),
                    ..ok()
                })
            }),
        );
        assert_eq!(r.grabber.screen_count(), Ok(2));

        // Not counted when the program is missing, fails or says nothing sensible.
        let r = rig(&[PathBuf::from(MAC_SHOT)], &[], true, writes(png(2, 2)));
        assert_eq!(r.grabber.screen_count(), Ok(1));
        let r = rig(
            &[PathBuf::from(MAC_DISPLAYS)],
            &[],
            true,
            Box::new(|_, _| {
                Ok(Exit {
                    code: Some(1),
                    stdout: b"{}".to_vec(),
                    ..ok()
                })
            }),
        );
        assert_eq!(r.grabber.screen_count(), Ok(1));
    }

    /// Through the extra tools: the picture is shown first and attached when
    /// allowed, and a window is refused in plain words.
    #[test]
    fn the_tool_gives_a_png_of_the_screen_and_refuses_a_window() {
        use super::super::fakes::{FakeClipboard, FakeSystem};
        use super::super::{ExtraBackends, ExtraState};
        let r = rig(&[at("/usr/bin", "grim")], WAY, false, writes(png(64, 32)));
        let backends = ExtraBackends {
            clipboard: Arc::new(FakeClipboard::default()),
            screen: Arc::new(r.grabber),
            system: Arc::new(FakeSystem { tools: Vec::new() }),
        };
        let s = ExtraState::new(backends);
        let args = |t: &str| {
            serde_json::json!({ "target": t })
                .as_object()
                .cloned()
                .unwrap()
        };
        let p = s
            .prepare("t:1:c1", "screen.capture", &args("screen"))
            .unwrap()
            .unwrap();
        assert_eq!(p.image.as_ref().unwrap().what, "Screen 1");
        let out = s.run("t:1:c1", "screen.capture", &serde_json::Value::Null, &[]);
        assert!(out.ok, "{}", out.body);
        let file = out.file.unwrap();
        assert_eq!(file.mime, "image/png");
        assert!(file.bytes.starts_with(b"\x89PNG"));
        assert!(out.body.contains("64 by 32 pixels"), "{}", out.body);

        let e = s
            .prepare("t:1:c2", "screen.capture", &args("window"))
            .unwrap_err();
        assert_eq!(
            e,
            "On this system only the whole screen can be captured, not a single window. Ask for the screen instead."
        );
        let e = s
            .prepare("t:1:c3", "screen.capture", &args("screen 2"))
            .unwrap_err();
        assert!(e.contains("this computer has 1"), "{e}");
        assert_eq!(r.stand.calls.lock().unwrap().len(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn the_private_folder_is_for_this_user_only_and_goes_when_dropped() {
        use std::os::unix::fs::PermissionsExt;
        let t = tempfile::tempdir().unwrap();
        let d = PrivateDir::new(t.path()).unwrap();
        let path = d.0.clone();
        assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o700);
        std::fs::write(path.join("x"), b"x").unwrap();
        drop(d);
        assert!(!path.exists());
        assert_ne!(
            PrivateDir::new(t.path()).unwrap().0,
            PrivateDir::new(t.path()).unwrap().0
        );
    }

    /// The real runner, with a program every system running the tests has:
    /// the test program itself.
    #[test]
    fn the_real_runner_gives_the_exit_code_and_the_output() {
        let me = std::env::current_exe().unwrap();
        let ok = SystemRunner
            .run(
                &me,
                &["--list".into(), "--format".into(), "terse".into()],
                Duration::from_secs(30),
            )
            .unwrap();
        assert_eq!(ok.code, Some(0));
        assert!(!ok.timed_out);
        assert!(String::from_utf8_lossy(&ok.stdout).contains("a_picture_comes_back"));
        let bad = SystemRunner
            .run(&me, &["--no-such-flag".into()], Duration::from_secs(30))
            .unwrap();
        assert_ne!(bad.code, Some(0));
        assert!(!bad.stderr.is_empty());
        assert!(
            SystemRunner
                .run(Path::new("/no/such/program"), &[], Duration::from_secs(1))
                .is_err()
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_real_runner_stops_a_program_that_runs_too_long() {
        let started = Instant::now();
        let e = SystemRunner
            .run(
                Path::new("/bin/sleep"),
                &["30".into()],
                Duration::from_millis(300),
            )
            .unwrap();
        assert!(e.timed_out);
        assert_eq!(e.code, None);
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    /// The program the next test starts: it takes its time only when asked
    /// to by that test.
    #[test]
    fn takes_its_time_when_asked() {
        if std::env::args().any(|a| a == "take-your-time") {
            std::thread::sleep(Duration::from_secs(30));
        }
    }

    #[test]
    fn the_real_runner_ends_a_program_that_takes_too_long() {
        let me = std::env::current_exe().unwrap();
        let args: Vec<OsString> = [
            "extras::grab::tests::takes_its_time_when_asked",
            "--exact",
            "--skip",
            "take-your-time",
        ]
        .iter()
        .map(OsString::from)
        .collect();
        let started = Instant::now();
        let exit = SystemRunner
            .run(&me, &args, Duration::from_millis(500))
            .unwrap();
        assert!(exit.timed_out, "it ran on");
        assert_eq!(exit.code, None);
        assert!(started.elapsed() < Duration::from_secs(20));
    }

    #[test]
    fn a_change_to_every_programs_environment_reaches_a_screenshot_program() {
        let env = program_env(
            [(OsString::from("LANG"), OsString::from("C"))],
            vec![
                (OsString::from("LANG"), Some(OsString::from("en_GB"))),
                (OsString::from("OTHER"), Some(OsString::from("x"))),
            ],
        );
        assert_eq!(env.get(&OsString::from("LANG")).unwrap(), "en_GB");
        assert!(!env.contains_key(&OsString::from("OTHER")), "not kept");
    }

    #[test]
    fn what_is_no_folder_and_no_small_picture_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a-file");
        std::fs::write(&file, "x").unwrap();
        let why = PrivateDir::new(&file).map(|_| ()).unwrap_err();
        assert!(why.contains("no private folder could be made"), "{why}");
        let big = dir.path().join("big.png");
        std::fs::File::create(&big)
            .unwrap()
            .set_len(FILE_MAX + 1)
            .unwrap();
        let why = read_picture(&big).map(|_| ()).unwrap_err().why;
        assert!(why.contains("too large"), "{why}");
        assert_eq!(count_displays(br#"{"SPDisplaysDataType": 1}"#), None);
    }
}

#[cfg(test)]
mod rest_tests;
