//! Terminals (section 6, "Terminals"): `proc.shell` runs each line in a new
//! shell that starts in the folder, and with the environment variables, the
//! line before it ended with.
//!
//! No shell is kept running between lines. Each line is a command of its
//! own, planned, shown and approved as the `proc.run` of its shell, with its
//! own time limit, log and Stop; a line that hangs or kills its shell never
//! takes the terminal with it. What passes from line to line is a small file
//! in the data folder that the shell writes as it ends and that is read and
//! deleted at once, because the environment can hold passwords and keys.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use galamay_node::{CallContext, Request, SHELLS, ShellCall};

/// The environment of a command: each variable with its value.
pub(crate) type Vars = BTreeMap<String, String>;

/// Most terminals of one chat.
const MAX_PER_CHAT: usize = 4;
/// Most terminals kept in all; the ones used longest ago go first.
const MAX_KEPT: usize = 64;
/// Largest state a shell may leave.
const STATE_MAX: u64 = 1024 * 1024;
/// Most environment variables kept.
const VARS_MAX: usize = 4_000;
/// The ending of the names of the state files.
pub(crate) const STATE_EXT: &str = "terminal";

/// What PowerShell runs around a line: the line as it is, its exit code, and
/// the folder and environment it left. The line comes in a variable of the
/// environment, so nothing in it can end or change this text.
const PS_WRAP: &str = r"$ProgressPreference='SilentlyContinue'; $galamayTo=$env:GALAMAY_STATE; $galamayText=$env:GALAMAY_LINE+[char]10+'$galamayGood=$?'; $env:GALAMAY_STATE=$null; $env:GALAMAY_LINE=$null; try { [Console]::OutputEncoding=New-Object System.Text.UTF8Encoding $false; $OutputEncoding=[Console]::OutputEncoding } catch {}; $galamayCode=0; try { $global:LASTEXITCODE=0; Invoke-Expression $galamayText; if (-not $galamayGood) { $galamayCode=1; if ($LASTEXITCODE) { $galamayCode=$LASTEXITCODE } } } catch { $galamayCode=1; [Console]::Error.Write(($_ | Out-String)) } finally { try { $galamayVars=[ordered]@{}; Get-ChildItem env: | ForEach-Object { $galamayVars[$_.Name]=[string]$_.Value }; ConvertTo-Json -Compress @{cwd=(Get-Location -PSProvider FileSystem).ProviderPath; env=$galamayVars} | Set-Content -LiteralPath $galamayTo -Encoding UTF8 } catch {} }; exit $galamayCode";

/// The same for bash, zsh and sh.
const SH_WRAP: &str = r#"galamay_to=$GALAMAY_STATE; galamay_line=$GALAMAY_LINE; unset GALAMAY_STATE GALAMAY_LINE
trap 'galamay_code=$?; { printf "%s\0" "$(pwd -P)"; env -0 2>/dev/null || env; } >"$galamay_to" 2>/dev/null; exit $galamay_code' EXIT
eval "$galamay_line""#;

/// What a line starts with, beside the command the node approved.
#[derive(Debug, Clone)]
pub(crate) struct ShellStart {
    /// The chat and the terminal's name.
    pub key: (String, String),
    /// The arguments the shell really gets.
    pub args: Vec<String>,
    /// The line.
    pub line: String,
    /// The environment earlier lines left; `None` for Galamay's own.
    pub env: Option<Vars>,
    /// Where the shell leaves its state.
    pub state: PathBuf,
    /// The shell's name, such as `bash`.
    pub shell: String,
}

#[derive(Debug, Clone)]
struct Term {
    shell: String,
    cwd: PathBuf,
    env: Option<Vars>,
    /// An earlier line changed the environment.
    carried: bool,
    /// The id of the line that runs now.
    running: Option<String>,
    used: u64,
    /// What the AI is told of the line that ended last.
    note: &'static str,
}

#[derive(Debug, Default)]
struct Kept {
    terms: BTreeMap<(String, String), Term>,
    clock: u64,
}

/// The terminals of every chat.
#[derive(Debug, Default)]
pub(crate) struct Terminals {
    kept: Mutex<Kept>,
}

/// Variables a shell sets for itself: they say nothing about what the line
/// changed, and are not handed on. `PSModulePath` is one, because PowerShell
/// writes it as it starts, and because one kept from a line could put other
/// code in the place of the commands of every later line: each line gets
/// Galamay's own.
fn own_variable(name: &str) -> bool {
    let up = name.to_ascii_uppercase();
    up.starts_with("GALAMAY_")
        || matches!(
            up.as_str(),
            "_" | "SHLVL" | "PWD" | "OLDPWD" | "PSMODULEPATH"
        )
        || name.starts_with('=')
}

/// How a name is compared: Windows takes `Path` and `PATH` for one.
fn folded(name: &str) -> String {
    folded_on(cfg!(windows), name)
}

fn folded_on(windows: bool, name: &str) -> String {
    if windows {
        name.to_uppercase()
    } else {
        name.to_owned()
    }
}

fn is_powershell(shell: &str) -> bool {
    matches!(shell, "powershell" | "pwsh")
}

/// The arguments that give `shell` the line `command`, as the approval
/// shows them.
fn shown_args(shell: &str, command: &str) -> Vec<String> {
    let flags: &[&str] = if is_powershell(shell) {
        &["-NoLogo", "-NoProfile", "-NonInteractive", "-Command"]
    } else {
        &["-c"]
    };
    flags
        .iter()
        .copied()
        .chain([command])
        .map(str::to_string)
        .collect()
}

/// The folder and the variables a shell left, when the file can be read.
fn read_state(path: &Path) -> Option<(PathBuf, Vars)> {
    let size = fs::metadata(path).ok()?.len();
    if size == 0 || size > STATE_MAX {
        return None;
    }
    galamay_node::fault::at("terminal.state", path)
        .and_then(|()| fs::read(path))
        .ok()
        .and_then(|bytes| parse_state(&bytes))
}

fn parse_state(bytes: &[u8]) -> Option<(PathBuf, Vars)> {
    let text = String::from_utf8_lossy(bytes);
    let text = text.trim_start_matches('\u{FEFF}');
    let (cwd, pairs): (String, Vec<(String, String)>) = if text.starts_with('{') {
        let v: serde_json::Value = serde_json::from_str(text).ok()?;
        let vars = v.get("env")?.as_object()?;
        (
            v.get("cwd")?.as_str()?.to_string(),
            vars.iter()
                .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string())))
                .collect(),
        )
    } else {
        let (cwd, rest) = text.split_once('\0')?;
        let sep = if rest.contains('\0') { '\0' } else { '\n' };
        (
            cwd.to_string(),
            rest.split(sep)
                .filter_map(|l| l.split_once('='))
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        )
    };
    if cwd.is_empty() || pairs.len() > VARS_MAX {
        return None;
    }
    let env = pairs
        .into_iter()
        .filter(|(k, v)| !k.is_empty() && !own_variable(k) && !v.contains('\0'))
        .collect();
    Some((PathBuf::from(cwd), env))
}

/// Whether the line changed a variable it was given, set a new one or took
/// one away.
fn changed(before: &Vars, after: &Vars) -> bool {
    let of = |m: &Vars| -> Vars {
        m.iter()
            .filter(|(k, _)| !own_variable(k))
            .map(|(k, v)| (folded(k), v.clone()))
            .collect()
    };
    of(before) != of(after)
}

impl Terminals {
    fn lock(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The `proc.run` that runs the line, for the node to plan and check as
    /// any command, or why the terminal takes no line now.
    pub(crate) fn request(
        &self,
        chat: &str,
        call: &ShellCall,
        call_id: &str,
    ) -> Result<Request, String> {
        let kept = self.lock();
        let name = &call.terminal;
        let known = kept.terms.get(&(chat.to_string(), name.clone()));
        if let Some(id) = known.and_then(|t| t.running.as_ref()) {
            return Err(format!(
                "The last line of the terminal {name} still runs as {id}. Wait for it with proc.read, stop it with proc.stop, or use another terminal."
            ));
        }
        if known.is_none() {
            let mine: Vec<&str> = kept
                .terms
                .keys()
                .filter(|(c, _)| c == chat)
                .map(|(_, n)| n.as_str())
                .collect();
            if mine.len() >= MAX_PER_CHAT {
                return Err(format!(
                    "This chat has {MAX_PER_CHAT} terminals already ({}). Use one of them; fresh true starts it over.",
                    mine.join(", ")
                ));
            }
        }
        let shell = match (&call.shell, known) {
            (Some(s), Some(t)) if s != &t.shell && !call.fresh => {
                return Err(format!(
                    "The terminal {name} runs {}. Give fresh true to start it over with {s}, or use another terminal.",
                    t.shell
                ));
            }
            (Some(s), _) => s.clone(),
            (None, Some(t)) => t.shell.clone(),
            (None, None) => SHELLS[0].to_string(),
        };
        let cwd = match (&call.cwd, known) {
            (Some(c), _) => c.clone(),
            (None, Some(t)) => galamay_node::shown_path(&t.cwd),
            (None, None) => {
                return Err(format!(
                    "The terminal {name} is new, so proc.shell needs cwd: the folder to start in."
                ));
            }
        };
        let mut args = serde_json::Map::new();
        args.insert("program".into(), shell.clone().into());
        args.insert("args".into(), shown_args(&shell, &call.command).into());
        args.insert("cwd".into(), cwd.into());
        if let Some(w) = call.wait_secs {
            args.insert("wait_secs".into(), w.into());
        }
        if call.stop_at_limit {
            args.insert("at_limit".into(), "stop".into());
        }
        let mut r = Request::new(call_id, "proc.run", serde_json::Value::Object(args));
        r.context = Some(CallContext::Terminal {
            name: name.clone(),
            carried: !call.fresh && known.is_some_and(|t| t.carried),
        });
        Ok(r)
    }

    /// What the approved line starts with. `state` is the file its shell
    /// leaves its state in, and `shell` the shell's name.
    pub(crate) fn start(
        &self,
        chat: &str,
        call: &ShellCall,
        shell: &str,
        state: PathBuf,
    ) -> ShellStart {
        let key = (chat.to_string(), call.terminal.clone());
        let env = if call.fresh {
            None
        } else {
            self.lock().terms.get(&key).and_then(|t| t.env.clone())
        };
        let args: &[&str] = if is_powershell(shell) {
            &[
                "-NoLogo",
                "-NoProfile",
                "-NonInteractive",
                "-OutputFormat",
                "Text",
                "-Command",
                PS_WRAP,
            ]
        } else {
            &["-c", SH_WRAP, "galamay"]
        };
        ShellStart {
            key,
            args: args.iter().map(|a| (*a).to_string()).collect(),
            line: call.command.clone(),
            env,
            state,
            shell: shell.to_string(),
        }
    }

    /// The process `id` runs a line of this terminal now, in `cwd`.
    pub(crate) fn began(&self, start: &ShellStart, id: &str, cwd: &Path) {
        let mut kept = self.lock();
        kept.clock += 1;
        let used = kept.clock;
        let old = kept.terms.remove(&start.key);
        kept.terms.insert(
            start.key.clone(),
            Term {
                shell: start.shell.clone(),
                cwd: cwd.to_path_buf(),
                carried: start.env.is_some() && old.is_some_and(|t| t.carried),
                env: start.env.clone(),
                running: Some(id.to_string()),
                used,
                note: "",
            },
        );
        while kept.terms.len() > MAX_KEPT {
            let oldest = kept
                .terms
                .iter()
                .filter(|(_, t)| t.running.is_none())
                .min_by_key(|(_, t)| t.used)
                .map(|(k, _)| k.clone());
            match oldest {
                Some(k) => kept.terms.remove(&k),
                None => break,
            };
        }
    }

    /// The line ended: takes the folder and environment it left, and deletes
    /// the file they were in. `gave` is the environment it started with.
    pub(crate) fn ended(&self, start: &ShellStart, gave: &Vars) {
        let left = read_state(&start.state);
        let _ = fs::remove_file(&start.state);
        let mut kept = self.lock();
        let Some(t) = kept.terms.get_mut(&start.key) else {
            return;
        };
        t.running = None;
        match left {
            Some((cwd, env)) => {
                t.cwd = cwd;
                // A line that broke PATH can leave no variables at all.
                if !env.is_empty() {
                    t.carried |= changed(gave, &env);
                    t.env = Some(env);
                }
            }
            None => {
                t.note = " (the line ended the shell itself, so its folder and environment stay as they were before it)";
            }
        }
    }

    /// The line of a result that says where the terminal is now.
    pub(crate) fn describe(&self, chat: &str, name: &str) -> String {
        let kept = self.lock();
        let Some(t) = kept.terms.get(&(chat.to_string(), name.to_string())) else {
            return String::new();
        };
        match &t.running {
            Some(id) => format!(
                "terminal: {name} ({}), busy with {id} until it ends\n",
                t.shell
            ),
            None => format!(
                "terminal: {name} ({}), now in {}{}\n",
                t.shell,
                galamay_node::shown_path(&t.cwd),
                t.note
            ),
        }
    }
}

impl ShellStart {
    /// Sets the line, the state file and the environment on the command, and
    /// returns the environment the command starts with.
    pub(crate) fn prepare(&self, c: &mut std::process::Command) -> Vars {
        if let Some(env) = &self.env {
            c.env_clear();
            c.envs(env);
            let own = std::env::var_os("PSModulePath");
            c.envs(own.map(|own| ("PSModulePath", own)));
        }
        c.env("GALAMAY_LINE", &self.line);
        c.env("GALAMAY_STATE", &self.state);
        let mut out: Vars = match &self.env {
            Some(env) => env.clone(),
            None => std::env::vars_os()
                .map(|(k, v)| {
                    (
                        k.to_string_lossy().into_owned(),
                        v.to_string_lossy().into_owned(),
                    )
                })
                .collect(),
        };
        for (k, v) in c.get_envs() {
            let name = k.to_string_lossy().into_owned();
            out.retain(|o, _| folded(o) != folded(&name));
            if let Some(v) = v {
                out.insert(name, v.to_string_lossy().into_owned());
            }
        }
        out
    }
}

/// Makes the empty state file, readable by the user alone.
pub(crate) fn make_state_file(path: &Path) -> std::io::Result<()> {
    let mut o = fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    o.open(path).map(|_| ())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn call(terminal: &str, cwd: Option<&str>) -> ShellCall {
        ShellCall {
            command: "echo hi".into(),
            cwd: cwd.map(str::to_string),
            terminal: terminal.into(),
            shell: None,
            fresh: false,
            wait_secs: None,
            stop_at_limit: false,
        }
    }

    #[test]
    fn states_are_read_as_either_shell_writes_them() {
        let json =
            "\u{FEFF}{\"cwd\":\"C:\\\\x\",\"env\":{\"A\":\"1\\n2\",\"GALAMAY_X\":\"no\"}}\r\n";
        let (cwd, env) = parse_state(json.as_bytes()).unwrap();
        assert_eq!(cwd, PathBuf::from("C:\\x"));
        assert_eq!(env.get("A").unwrap(), "1\n2");
        assert_eq!(env.len(), 1);
        let (cwd, env) = parse_state(b"/srv/a b\0A=1\n2\0B=x=y\0_=/bin/env\0PWD=/\0").unwrap();
        assert_eq!(cwd, PathBuf::from("/srv/a b"));
        assert_eq!(env.get("A").unwrap(), "1\n2");
        assert_eq!(env.get("B").unwrap(), "x=y");
        assert_eq!(env.len(), 2);
        // Where PowerShell looks for its commands is never handed on.
        let (_, env) = parse_state(b"/x\0PSModulePath=/mine\0A=1\0").unwrap();
        assert_eq!(env.into_keys().collect::<Vec<_>>(), ["A"]);
        // An `env` that knows no -0.
        let (_, env) = parse_state(b"/x\0A=1\nB=2\n").unwrap();
        assert_eq!(env.len(), 2);
        for bad in [&b""[..], b"no end", b"{\"cwd\":1}", b"\0A=1"] {
            assert!(parse_state(bad).is_none());
        }
    }

    #[test]
    fn a_new_terminal_needs_a_folder_and_a_chat_has_four() {
        let t = Terminals::default();
        let ask = |chat: &str, k: &ShellCall| t.request(chat, k, "x");
        assert!(
            ask("c", &call("main", None))
                .unwrap_err()
                .contains("needs cwd")
        );
        for n in ["a", "b", "c", "d"] {
            let k = call(n, Some("/w"));
            assert!(ask("c", &k).is_ok());
            let s = t.start("c", &k, SHELLS[0], PathBuf::from("/none/none"));
            t.began(&s, "p1", Path::new("/w"));
            assert!(ask("c", &k).unwrap_err().contains("still runs"));
            t.ended(&s, &Vars::new());
            assert!(t.describe("c", n).contains("stay as they were"));
            // The folder is known now.
            assert!(ask("c", &call(n, None)).is_ok());
        }
        let e = ask("c", &call("e", Some("/w"))).unwrap_err();
        assert!(e.contains("4 terminals"), "{e}");
        // Another chat has its own.
        assert!(ask("other", &call("a", None)).is_err());
        assert!(ask("other", &call("a", Some("/w"))).is_ok());
        let mut other = call("a", None);
        other.shell = Some(SHELLS[1].into());
        assert!(ask("c", &other).unwrap_err().contains("fresh"));
        other.fresh = true;
        assert!(ask("c", &other).is_ok());
    }

    #[test]
    fn only_a_real_change_of_the_environment_counts() {
        let m = |v: &[(&str, &str)]| -> Vars {
            v.iter()
                .map(|(a, b)| ((*a).to_string(), (*b).to_string()))
                .collect()
        };
        let base = m(&[("PATH", "/bin"), ("GALAMAY_LINE", "x")]);
        assert!(!changed(&base, &m(&[("PATH", "/bin"), ("SHLVL", "1")])));
        assert!(changed(&base, &m(&[("PATH", "/other:/bin")])));
        assert!(changed(&base, &m(&[("PATH", "/bin"), ("X", "1")])));
        assert!(changed(&base, &m(&[])));
    }

    #[test]
    fn a_line_is_put_as_its_shell_takes_it_with_its_limits() {
        let t = Terminals::default();
        for (shell, flag) in [("sh", "-c"), ("pwsh", "-NonInteractive")] {
            let mut k = call(shell, Some("/w"));
            k.shell = Some(shell.into());
            k.wait_secs = Some(7);
            k.stop_at_limit = true;
            let r = t.request("c", &k, "x").unwrap();
            let args = r.args["args"].as_array().unwrap();
            assert!(args.iter().any(|a| a == flag), "{args:?}");
            assert_eq!(args.last().unwrap(), "echo hi");
            assert_eq!(r.args["wait_secs"], 7);
            assert_eq!(r.args["at_limit"], "stop");
            let s = t.start("c", &k, shell, PathBuf::from("/none/none"));
            assert_eq!(s.args.iter().any(|a| a == "-c"), shell == "sh");
        }
    }

    #[test]
    fn a_state_too_large_to_be_trusted_is_not_taken() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("state");
        assert!(read_state(&file).is_none(), "no file");
        fs::write(&file, "").unwrap();
        assert!(read_state(&file).is_none());
        let mut big = b"/w\0".to_vec();
        big.resize(STATE_MAX as usize + 1, b'a');
        fs::write(&file, &big).unwrap();
        assert!(read_state(&file).is_none());
        let many: String = (0..=VARS_MAX).map(|i| format!("V{i}=1\0")).collect();
        assert!(parse_state(format!("/w\0{many}").as_bytes()).is_none());
        let (_, env) = parse_state(b"/w\0=x\0A=1\0").unwrap();
        assert_eq!(env.into_keys().collect::<Vec<_>>(), ["A"]);
    }

    /// The next line starts with what the last one left, but where the shell
    /// looks for commands is Galamay's own, and what is taken out of the
    /// command's environment is gone from what it is said to start with.
    #[test]
    fn the_next_line_starts_with_the_environment_the_last_one_left() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("state");
        let t = Terminals::default();
        let k = call("main", Some("/w"));
        let first = t.start("c", &k, "sh", file.clone());
        assert!(t.describe("c", "main").is_empty(), "not there yet");
        t.began(&first, "p1", Path::new("/w"));
        let busy = t.describe("c", "main");
        assert!(busy.contains("busy with p1"), "{busy}");
        fs::write(&file, b"/elsewhere\0A=1\0").unwrap();
        t.ended(&first, &Vars::new());
        assert!(!file.exists(), "the state file is deleted at once");
        let now = t.describe("c", "main");
        assert!(now.contains("now in /elsewhere"), "{now}");

        let next = t.start("c", &k, "sh", file);
        // Only made ready, never started.
        let mut c = std::process::Command::new("sh");
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            c.creation_flags(CREATE_NO_WINDOW);
        }
        c.env_remove("A");
        let gave = next.prepare(&mut c);
        assert_eq!(gave.get("GALAMAY_LINE").unwrap(), "echo hi");
        assert!(gave.contains_key("GALAMAY_STATE"));
        assert_eq!(
            gave.contains_key("PSModulePath"),
            std::env::var_os("PSModulePath").is_some()
        );
    }

    /// Only so many terminals are kept over all chats: the one used longest
    /// ago goes, but never one whose line still runs.
    #[test]
    fn the_terminal_used_longest_ago_makes_room() {
        let t = Terminals::default();
        let k = call("main", Some("/w"));
        let start = |chat: &str| {
            let s = t.start(chat, &k, "sh", PathBuf::from("/none/none"));
            t.began(&s, "p1", Path::new("/w"));
            s
        };
        start("running");
        let mut others = Vec::new();
        for i in 0..MAX_KEPT {
            let s = start(&format!("c{i}"));
            t.ended(&s, &Vars::new());
            others.push(s);
        }
        assert!(t.describe("running", "main").contains("busy"));
        assert!(t.describe("c0", "main").is_empty(), "the oldest went");
        assert!(!t.describe("c1", "main").is_empty());
        // A line of a terminal that went changes nothing.
        t.ended(&others[0], &Vars::new());
        assert!(t.describe("c0", "main").is_empty());
        // All of them running: none is taken away.
        for i in 0..=MAX_KEPT {
            start(&format!("r{i}"));
        }
        assert!(t.describe("r0", "main").contains("busy"));
        assert!(t.describe("running", "main").contains("busy"));
    }
}

#[cfg(test)]
mod rest_tests;
