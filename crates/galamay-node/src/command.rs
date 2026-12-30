//! Commands (section 7 item 15): where they may run, finding the program,
//! and the command line as people read it: on Windows the one the system
//! passes to the program, elsewhere the words quoted as a shell would need
//! them (no shell reads it; the program gets the arguments as they are).
//!
//! On Linux and macOS a program is often a link whose own name matters: `ls`
//! may lead to `coreutils`, `cargo` to `rustup`. So the program stays the
//! path that was found, and every check looks at each step of where it
//! leads as well ([`reached`]).

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use galamay_protocol::wire::{AtLimit, CommandPreview};

use crate::node::Inner;
use crate::paths::{self, display, display_full, is_within};
use crate::text::shown_str;
use crate::tools::RunArgs;
use crate::types::{Access, CallContext};

/// Longest command line, in UTF-16 code units: what Windows accepts. Kept
/// everywhere, so that a line can always be shown whole.
pub(crate) const LINE_MAX: usize = 8_191;
/// Default wait of a command in the foreground, in seconds.
pub(crate) const FOREGROUND_WAIT: u64 = 120;
/// Default first wait of a command started in the background, in seconds.
pub(crate) const BACKGROUND_WAIT: u64 = 5;

/// The sentence every command preview and reason starts with.
pub(crate) const NOT_FENCED: &str = "Commands are not limited to your granted folders, can use the network, and cannot be undone by Galamay.";

/// Characters an argument to a `.cmd` or `.bat` program may hold: cmd.exe
/// reads its arguments again by its own rules.
fn batch_safe(c: char) -> bool {
    c.is_alphanumeric()
        || matches!(
            c,
            ' ' | '-' | '_' | '.' | ',' | ':' | '=' | '/' | '\\' | '@' | '+' | '~' | '#'
        )
}

/// Whether the Rust runtime quotes this argument to a batch file.
fn batch_quoted(arg: &str) -> bool {
    arg.is_empty()
        || arg.ends_with('\\')
        || arg
            .chars()
            .any(|c| c.is_ascii() && !c.is_ascii_alphanumeric() && !"#$*+-./:?@\\_".contains(c))
}

/// One argument as the Microsoft C runtime splits command lines, quoted
/// when it holds a space or tab or is empty (the rules the Rust runtime
/// writes arguments by).
pub(crate) fn push_arg(out: &mut String, arg: &str, quote: bool) {
    if quote {
        out.push('"');
    }
    let mut backslashes = 0usize;
    for c in arg.chars() {
        if c == '\\' {
            backslashes += 1;
        } else {
            if c == '"' {
                out.extend(std::iter::repeat_n('\\', backslashes + 1));
            }
            backslashes = 0;
        }
        out.push(c);
    }
    if quote {
        out.extend(std::iter::repeat_n('\\', backslashes));
        out.push('"');
    }
}

/// Whether the program is run through cmd.exe.
pub(crate) fn is_batch(program: &Path) -> bool {
    program
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"))
}

/// One word as a POSIX shell would need it written.
fn posix_word(w: &str) -> String {
    let plain = !w.is_empty()
        && w.chars().all(|c| {
            c.is_alphanumeric()
                || matches!(
                    c,
                    '-' | '_' | '.' | ',' | ':' | '=' | '/' | '@' | '+' | '%' | '^'
                )
        });
    if plain {
        w.to_owned()
    } else {
        format!("'{}'", w.replace('\'', r"'\''"))
    }
}

/// The line for `program` and `args` on Linux and macOS.
fn posix_line(program: &Path, args: &[String]) -> String {
    let mut out = posix_word(&program.to_string_lossy());
    for a in args {
        out.push(' ');
        out.push_str(&posix_word(a));
    }
    out
}

/// The command line for `program` and `args`, as this system has it.
pub(crate) fn command_line(program: &Path, args: &[String]) -> String {
    line_on(cfg!(windows), program, args)
}

/// [`command_line`] on a system that is Windows or not.
fn line_on(windows: bool, program: &Path, args: &[String]) -> String {
    if windows {
        windows_line(program, args)
    } else {
        posix_line(program, args)
    }
}

/// The command line Windows gets for `program` and `args`.
fn windows_line(program: &Path, args: &[String]) -> String {
    let prog = program.to_string_lossy();
    let mut out = String::new();
    if is_batch(program) {
        out.push_str("cmd.exe /e:ON /v:OFF /d /c \"\"");
        out.push_str(&prog);
        out.push('"');
        for a in args {
            out.push(' ');
            push_arg(&mut out, a, batch_quoted(a));
        }
        out.push('"');
    } else {
        out.push('"');
        out.push_str(&prog);
        out.push('"');
        for a in args {
            out.push(' ');
            push_arg(&mut out, a, a.is_empty() || a.contains([' ', '\t']));
        }
    }
    out
}

fn has_ext(p: &Path, exts: &[&str]) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| exts.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

const RUNNABLE: [&str; 4] = ["exe", "com", "cmd", "bat"];

/// Programs that do the work of many, by the name they are started with. A
/// link to one is judged by its own name alone.
const MANY_IN_ONE: [&str; 5] = ["coreutils", "busybox", "toybox", "gnucoreutils", "rustup"];

/// Programs that give other rights to what they start.
const OTHER_RIGHTS: [&str; 11] = [
    "sudo.exe",
    "runas.exe",
    "sudo",
    "sudo-rs",
    "sudoedit",
    "su",
    "su-rs",
    "doas",
    "pkexec",
    "run0",
    "runuser",
];

/// The program and each step of where its links lead, the real file last.
/// On Windows the program is already the real file.
fn reached(program: &Path) -> Vec<PathBuf> {
    reached_on(cfg!(windows), program)
}

/// [`reached`] on a system that is Windows or not.
fn reached_on(windows: bool, program: &Path) -> Vec<PathBuf> {
    let mut out = vec![program.to_path_buf()];
    if windows {
        return out;
    }
    let mut at = program.to_path_buf();
    // The system follows at most 40 links.
    for _ in 0..40 {
        let Ok(to) = std::fs::read_link(&at) else {
            break;
        };
        at = at.parent().unwrap_or(Path::new("/")).join(to);
        // The folder is made real, so that a check of where it lies holds.
        let real = at
            .parent()
            .zip(at.file_name())
            .and_then(|(dir, name)| Some(dir.canonicalize().ok()?.join(name)));
        at = real.unwrap_or(at);
        out.push(at.clone());
    }
    let real = program.canonicalize().ok().filter(|r| !out.contains(r));
    out.extend(real);
    out
}

fn file_name(p: &Path) -> &str {
    p.file_name().and_then(|n| n.to_str()).unwrap_or_default()
}

/// Whether the system would start this file at all.
#[cfg(unix)]
fn may_execute(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    p.metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn may_execute(p: &Path) -> bool {
    p.is_file()
}

/// How risky the command is: the worst of what the program's name says and
/// what the file it leads to says.
pub(crate) fn risk_of(program: &Path, args: &[String]) -> crate::risk::Risk {
    risk_on(cfg!(windows), program, args)
}

/// [`risk_of`] on a system that is Windows or not.
fn risk_on(windows: bool, program: &Path, args: &[String]) -> crate::risk::Risk {
    let mut risk = crate::risk::classify(&program.to_string_lossy(), args);
    for step in reached_on(windows, program).iter().skip(1) {
        let name = file_name(step);
        if name == file_name(program) || MANY_IN_ONE.contains(&name) {
            continue;
        }
        let other = crate::risk::classify(&step.to_string_lossy(), args);
        if other.class > risk.class || other.critical && !risk.critical {
            risk = other;
        }
    }
    risk
}

impl Inner {
    /// The git program the git tools run: found as a command's program is,
    /// so never one in a folder the AI may write to.
    pub(crate) fn find_git(&self) -> Result<PathBuf, String> {
        self.find_git_on(cfg!(windows), &crate::childenv::search_path())
    }

    /// [`Inner::find_git`] on a system that is Windows or not, looked for in
    /// the folders of `path_var`.
    fn find_git_on(&self, windows: bool, path_var: &OsStr) -> Result<PathBuf, String> {
        let name = if windows { "git.exe" } else { "git" };
        crate::fault::at("git.find", &self.data_dir)
            .ok()
            .and_then(|()| self.find_program_on(windows, name, Path::new(""), path_var).ok())
            .map(|p| crate::git::plain(&p))
            .ok_or_else(|| {
                "Git was not found: no git program is in a folder on PATH (folders you gave the AI to change are not looked in). Install Git, or run git with proc.run.".to_string()
            })
    }

    /// The real location of `p`, when it exists.
    fn real(&self, p: &Path) -> Option<PathBuf> {
        let text = p.to_str()?;
        let parsed = paths::parse(text, self.opts.home.as_deref()).ok()?;
        let res = paths::resolve(&parsed).ok()?;
        res.exists().then_some(res.path)
    }

    /// Whether `dir` is inside a read and write grant.
    fn in_write_grant(&self, dir: &Path) -> bool {
        matches!(self.scope_of(dir), Ok(Some((i, _))) if self.scopes[i].access == Access::ReadWrite)
    }

    /// Whether `dir`, there or not yet, is surely outside every read and
    /// write grant. False when its place cannot be found out.
    fn surely_outside(&self, dir: &Path) -> bool {
        let place = dir
            .to_str()
            .and_then(|text| paths::parse(text, self.opts.home.as_deref()).ok())
            .and_then(|parsed| paths::resolve(&parsed).ok());
        // A folder that is not there yet is judged by the ones above it.
        place.is_some_and(|res| match self.scope_of(&res.path) {
            Ok(Some((i, _))) => self.scopes[i].access != Access::ReadWrite,
            found => found.is_ok(),
        })
    }

    /// `path_var` without its folders inside a read and write grant, without
    /// those that are not full paths, and without those that cannot be
    /// judged.
    pub(crate) fn without_write_grants(&self, path_var: &OsStr) -> std::ffi::OsString {
        let kept = std::env::split_paths(path_var)
            .filter(|entry| entry.is_absolute() && self.surely_outside(entry));
        // What was split apart can always be written as a list again.
        std::env::join_paths(kept).unwrap_or_default()
    }

    /// Finds the program as section 7 item 15 says.
    pub(crate) fn find_program(&self, program: &str, cwd: &Path) -> Result<PathBuf, String> {
        self.find_program_on(cfg!(windows), program, cwd, &crate::childenv::search_path())
    }

    /// [`Inner::find_program`] on a system that is Windows or not, with the
    /// folders of `path_var` for a bare name.
    fn find_program_on(
        &self,
        windows: bool,
        program: &str,
        cwd: &Path,
        path_var: &OsStr,
    ) -> Result<PathBuf, String> {
        if program.contains(['/', '\\']) {
            let p = Path::new(program);
            let joined = if p.is_absolute() {
                p.to_path_buf()
            } else {
                cwd.join(p)
            };
            let found = if windows {
                self.real(&joined)
            } else {
                self.with_real_folder(&joined)
            };
            return found
                .ok_or_else(|| format!("The program {} does not exist.", display(&joined)));
        }
        if !windows {
            return self.find_by_name(program, path_var);
        }
        let own = std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(Path::to_path_buf));
        let pathext: Vec<String> = std::env::var("PATHEXT")
            .unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into())
            .split(';')
            .map(|e| e.trim().trim_start_matches('.').to_ascii_lowercase())
            .filter(|e| RUNNABLE.contains(&e.as_str()))
            .collect();
        let names: Vec<String> = if has_ext(Path::new(program), &RUNNABLE) {
            vec![program.to_string()]
        } else {
            pathext.iter().map(|e| format!("{program}.{e}")).collect()
        };
        for entry in std::env::split_paths(path_var) {
            if !entry.is_absolute() {
                continue;
            }
            let Some(dir) = self.real(&entry) else {
                continue;
            };
            if self.in_write_grant(&dir)
                || own.as_deref().is_some_and(|o| paths::same_entry(o, &dir))
            {
                continue;
            }
            for name in &names {
                let candidate = dir.join(name);
                if candidate.is_file() {
                    if let Some(real) = self.real(&candidate) {
                        return Ok(real);
                    }
                }
            }
        }
        Err(not_found(program))
    }

    /// `p` with its folder made real and its own name kept, when it exists.
    fn with_real_folder(&self, p: &Path) -> Option<PathBuf> {
        p.file_name()
            .zip(p.parent())
            .and_then(|(name, dir)| Some(self.real(dir)?.join(name)))
            .filter(|at| at.exists())
    }

    /// Finds a bare name in the folders of PATH on Linux and macOS. A link
    /// keeps its own name, and one that leads into a read and write grant
    /// is passed over.
    fn find_by_name(&self, program: &str, path_var: &OsStr) -> Result<PathBuf, String> {
        for entry in std::env::split_paths(path_var) {
            if !entry.is_absolute() {
                continue;
            }
            let Some(at) = self.with_real_folder(&entry.join(program)) else {
                continue;
            };
            if may_execute(&at) && !self.any_in_write_grant(&at) {
                return Ok(at);
            }
        }
        Err(not_found(program))
    }

    /// How risky the command is. The name of a file the AI may have written
    /// says nothing about it, so such a program is never called safe.
    pub(crate) fn class_of(&self, program: &Path, args: &[String]) -> crate::risk::Risk {
        let risk = risk_of(program, args);
        if risk.class == galamay_protocol::wire::CommandClass::Safe
            && self.any_in_write_grant(program)
        {
            return crate::risk::Risk {
                class: galamay_protocol::wire::CommandClass::Caution,
                why: "the program is in a folder you gave the AI to change",
                critical: false,
            };
        }
        risk
    }

    /// The class of a command, with what the engine knows of it: a line of
    /// a terminal whose environment earlier lines changed is never safe,
    /// because a word of it may run something else than usual.
    pub(crate) fn class_in(
        &self,
        program: &Path,
        args: &[String],
        context: Option<&CallContext>,
    ) -> crate::risk::Risk {
        let risk = self.class_of(program, args);
        if risk.class == galamay_protocol::wire::CommandClass::Safe
            && matches!(context, Some(CallContext::Terminal { carried: true, .. }))
        {
            return crate::risk::Risk {
                class: galamay_protocol::wire::CommandClass::Caution,
                why: "earlier lines of this terminal changed its environment",
                critical: false,
            };
        }
        risk
    }

    /// Whether `rm -rf *` run in `cwd` would delete the home folder.
    fn is_critical_folder(&self, cwd: &Path) -> bool {
        crate::critical::place(&cwd.to_string_lossy()) == crate::critical::Place::Critical
            || self
                .opts
                .home
                .as_deref()
                .is_some_and(|home| paths::same_entry(home, cwd))
    }

    /// Plans `proc.write`: the text goes to a process that runs already, so
    /// what is checked is that commands are still on for its folder. The
    /// preview shows the whole text, after what was typed before without
    /// Enter (`pending`): the program reads both as one line, so both are
    /// shown and judged together.
    pub(crate) fn plan_input(
        &self,
        id: &str,
        program: &Path,
        cwd: &Path,
        pending: &str,
        text: &str,
    ) -> Result<(CommandPreview, bool), String> {
        let on = matches!(self.scope_of(cwd), Ok(Some((i, _))) if self.scopes[i].commands);
        if !on {
            return Err(format!(
                "Commands are no longer on for {}, the folder {id} runs in, so nothing is typed into it.",
                display(cwd)
            ));
        }
        if self.elevated {
            return Err("Galamay runs with administrator rights, so it runs no commands. Start Galamay normally.".into());
        }
        let program_shown = shown_str(&display_full(program));
        if program_shown.chars().count() > galamay_protocol::wire::MAX_COMMAND_PROGRAM_CHARS {
            return Err("The program's path is too long to show.".into());
        }
        let max = galamay_protocol::wire::MAX_COMMAND_LINE_CHARS;
        let whole = format!("{pending}{text}");
        let (line, complete) = crate::extras::shown_text(&whole, max);
        if !complete || line.chars().count() > max {
            return Err(if pending.is_empty() {
                "The text holds too many characters that must be shown escaped.".into()
            } else {
                "With what was typed before without Enter, the text is too long to show. End that line first: proc.write with text \"\" and enter true.".to_string()
            });
        }
        // A line is never empty (section 3); without text only the end of a
        // line, or of the input, is sent.
        let line = if line.is_empty() {
            "(no text)".to_string()
        } else {
            line
        };
        let risk =
            crate::risk::from_place(&cwd.to_string_lossy(), self.is_critical_folder(cwd), || {
                crate::risk::classify_input(file_name(program), &whole)
            });
        let preview = CommandPreview {
            program: program_shown,
            args: Vec::new(),
            line,
            background: true,
            wait_secs: BACKGROUND_WAIT,
            at_limit: AtLimit::Background,
            limit_secs: None,
            class: Some(risk.class),
            class_why: Some(risk.why.to_string()),
            input: Some(id.to_string()),
            terminal: None,
        };
        Ok((preview, risk.critical))
    }

    /// Whether the program, or a step of where it leads, lies where the AI
    /// may write.
    fn any_in_write_grant(&self, program: &Path) -> bool {
        reached(program).iter().any(|p| self.in_write_grant(p))
    }

    /// What a planned command is, for the Auto allow-list (section 6,
    /// "Auto allow-list"): the resolved program, the arguments, and the
    /// class of the command.
    pub(crate) fn run_facts(
        &self,
        a: &RunArgs,
        program: &Path,
        preview: &CommandPreview,
    ) -> crate::types::RunFacts {
        let plain = crate::git::plain(program);
        let name = file_name(&plain);
        crate::types::RunFacts {
            class: preview
                .class
                .unwrap_or(galamay_protocol::wire::CommandClass::Caution),
            why: preview.class_why.clone().unwrap_or_default(),
            by_name: !a.program.contains(['/', '\\']),
            name: rule_name(cfg!(windows), name),
            runs_code: reached(program)
                .iter()
                .any(|p| crate::allow::runs_code(file_name(p))),
            path: crate::allow::normal_path(&plain.to_string_lossy()),
            writable: self.any_in_write_grant(program),
            args: a.args.clone(),
        }
    }

    /// Plans `proc.run`: the working folder, the program and the command
    /// line. Returns the real working folder and program, the line, the
    /// preview of the command and whether it is one that asks in every mode.
    pub(crate) fn plan_run(
        &self,
        a: &RunArgs,
        cwd: PathBuf,
        scope_index: usize,
        context: Option<&CallContext>,
    ) -> Result<(PathBuf, String, CommandPreview, bool), String> {
        let scope = &self.scopes[scope_index];
        if !scope.commands {
            return Err(format!(
                "Commands are off for {}. The user can switch them on for that folder in the Galamay app.",
                display(&scope.root)
            ));
        }
        if !cwd.is_dir() {
            return Err(format!("{} is not a folder.", display(&cwd)));
        }
        if self.elevated {
            return Err("Galamay runs with administrator rights, so it runs no commands: every command would get those rights too. Start Galamay normally.".into());
        }
        let program = self.find_program(&a.program, &cwd)?;
        let shown = display(&program);
        if !program.is_file() {
            return Err(format!("{shown} is not a file."));
        }
        if !may_execute(&program) {
            return Err(format!(
                "{shown} is not marked as a program. To run a script, run its interpreter as the program."
            ));
        }
        if cfg!(windows) && !has_ext(&program, &RUNNABLE) {
            return Err(format!(
                "{shown} is not a program Galamay runs: it must end in .exe, .com, .cmd or .bat. To run a script, run its interpreter as the program."
            ));
        }
        let steps = reached(&program);
        for step in &steps {
            if let Some(why) = paths::sensitive_reason(step) {
                return Err(format!("{shown} is protected: {why}."));
            }
            // What cannot be told to lie outside it counts as inside.
            let inside = crate::fault::at("command.step", step)
                .map_err(|e| e.to_string())
                .and_then(|()| self.inside_data_dir(step))
                .unwrap_or(true);
            if is_within(step, &self.data_dir) || inside {
                return Err(format!(
                    "{shown} is inside Galamay's own data folder, which no command may run from."
                ));
            }
            let name = file_name(step).to_ascii_lowercase();
            if OTHER_RIGHTS.contains(&name.as_str()) {
                return Err(format!(
                    "{name} runs programs with other rights, so Galamay does not run it."
                ));
            }
        }
        // An AppImage runs from a folder of its own; the file it came from
        // is Galamay too.
        let own = std::env::current_exe()
            .ok()
            .into_iter()
            .chain(std::env::var_os("APPIMAGE").map(PathBuf::from));
        let real = steps.last().unwrap_or(&program);
        if own.into_iter().any(|e| paths::same_entry(&e, real)) {
            return Err("A command may not run Galamay itself.".into());
        }
        if cfg!(windows) && is_batch(&program) {
            if let Some((i, _)) = a
                .args
                .iter()
                .enumerate()
                .find(|(_, s)| !s.chars().all(batch_safe))
            {
                return Err(format!(
                    "Argument {} holds a character cmd.exe would read by its own rules. Arguments to a .cmd or .bat program may hold only letters, digits, spaces and - _ . , : = / \\ @ + ~ #. To pass others, run cmd.exe or another program as the program.",
                    i + 1
                ));
            }
        }
        let line = command_line(&program, &a.args);
        let units = line.encode_utf16().count();
        if units > LINE_MAX {
            return Err(format!(
                "The command line would be {units} characters long, and at most {LINE_MAX} are taken."
            ));
        }
        // The line people and the AI read names the program without the
        // `\\?\` prefix; the process starts from `program` and the
        // arguments, not from this text.
        let line = command_line(&crate::git::plain(&program), &a.args);
        let program_shown = shown_str(&display_full(&program));
        if program_shown.chars().count() > galamay_protocol::wire::MAX_COMMAND_PROGRAM_CHARS {
            return Err("The program's path is too long to show.".into());
        }
        // The line holds every argument, and quoting only adds characters, so
        // arguments too long to show make a line too long to show.
        let line_shown = shown_str(&line);
        let args_shown: Vec<String> = a.args.iter().map(|s| shown_str(s)).collect();
        if line_shown.chars().count() > galamay_protocol::wire::MAX_COMMAND_LINE_CHARS {
            return Err(
                "The command line holds too many characters that must be shown escaped.".into(),
            );
        }
        // The class is read from the program that will run (its resolved
        // file name) and the arguments exactly as given.
        let risk = crate::risk::from_place(
            &cwd.to_string_lossy(),
            self.is_critical_folder(&cwd),
            || self.class_in(&program, &a.args, context),
        );
        let preview = CommandPreview {
            program: program_shown,
            args: args_shown,
            line: line_shown,
            background: a.background,
            wait_secs: a.wait_secs.unwrap_or(if a.background {
                BACKGROUND_WAIT
            } else {
                FOREGROUND_WAIT
            }),
            at_limit: if a.stop_at_limit {
                AtLimit::Stop
            } else {
                AtLimit::Background
            },
            limit_secs: a.limit_secs,
            class: Some(risk.class),
            class_why: Some(risk.why.to_string()),
            input: None,
            terminal: match context {
                Some(CallContext::Terminal { name, .. }) => Some(name.clone()),
                _ => None,
            },
        };
        Ok((program, line, preview, risk.critical))
    }
}

/// A program's name as a rule of the Auto allow-list holds it: without
/// letter case on Windows, where the system takes no notice of it.
fn rule_name(windows: bool, name: &str) -> String {
    if windows {
        name.to_lowercase()
    } else {
        name.to_owned()
    }
}

fn not_found(program: &str) -> String {
    format!(
        "No program named {} was found in the folders of PATH (Galamay never looks in the working folder, nor in PATH folders inside granted read and write folders). Give its full path, or install it.",
        crate::text::quote(program, 64)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_outside_windows_is_quoted_as_a_shell_needs_it() {
        let args: Vec<String> = ["a b", "", "it's", "$HOME", "--x=1", "a;b", "src/*.rs"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(
            posix_line(Path::new("/usr/bin/x"), &args),
            r"/usr/bin/x 'a b' '' 'it'\''s' '$HOME' --x=1 'a;b' 'src/*.rs'"
        );
        assert_eq!(
            posix_line(Path::new("/opt/My App/x"), &[]),
            "'/opt/My App/x'"
        );
    }

    #[test]
    fn command_lines_follow_the_c_runtime_rules() {
        let p = Path::new(r"C:\Tools\x.exe");
        let args: Vec<String> = ["a b", "", r#"say "hi""#, r"C:\dir\", "plain"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(
            windows_line(p, &args),
            r#""C:\Tools\x.exe" "a b" "" "say \"hi\"" C:\dir\ plain"#
        );
        let b = Path::new(r"C:\Tools\run.cmd");
        assert_eq!(
            windows_line(b, &["a,b".into(), "c".into()]),
            r#"cmd.exe /e:ON /v:OFF /d /c ""C:\Tools\run.cmd" "a,b" c""#
        );
        assert!(!"a&b".chars().all(batch_safe));
        assert!("C:/x y-1.txt".chars().all(batch_safe));
    }
}

/// Finding a program and judging it by where it leads, as each system does.
#[cfg(test)]
mod system_tests {
    use super::*;
    use crate::node::Node;
    use crate::test_link::dir_link as link_to;

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn a_link_is_judged_by_what_it_leads_to_unless_that_does_the_work_of_many() {
        let d = tempfile::tempdir().unwrap();
        let base = d.path().canonicalize().unwrap();
        let base = crate::git::plain(&base);
        for dir in ["rm", "busybox"] {
            std::fs::create_dir(base.join(dir)).unwrap();
        }
        let (tidy, ls, same) = (base.join("tidy"), base.join("ls"), base.join("sub"));
        link_to(&tidy, &base.join("rm"));
        link_to(&ls, &base.join("busybox"));
        let steps = reached_on(false, &tidy);
        assert_eq!(steps.first(), Some(&tidy));
        assert!(paths::same_entry(&steps[1], &base.join("rm")), "{steps:?}");
        assert_eq!(reached_on(true, &tidy), std::slice::from_ref(&tidy));

        let a = args(&["-rf", "x"]);
        assert_eq!(
            risk_on(false, &tidy, &a),
            crate::risk::classify("rm", &a),
            "the program the link leads to"
        );
        assert_eq!(risk_on(true, &tidy, &a), crate::risk::classify("tidy", &a));
        assert_eq!(
            risk_on(false, &ls, &a),
            crate::risk::classify("ls", &a),
            "a program that does the work of many is judged by the link's name"
        );
        // A link to a folder of its own name changes nothing.
        std::fs::create_dir_all(base.join("deeper").join("sub")).unwrap();
        link_to(&same, &base.join("deeper").join("sub"));
        assert_eq!(risk_on(false, &same, &a), crate::risk::classify("sub", &a));
    }

    /// Both are dangerous by their class; only one of them always asks, and
    /// whichever that is, the command does.
    #[test]
    fn a_link_to_a_program_that_always_asks_makes_the_command_ask() {
        let d = tempfile::tempdir().unwrap();
        let base = crate::git::plain(&d.path().canonicalize().unwrap());
        std::fs::create_dir(base.join("diskpart")).unwrap();
        let none = args(&[]);
        assert!(!crate::risk::classify("shutdown", &none).critical);
        for name in ["shutdown", "mkswap"] {
            link_to(&base.join(name), &base.join("diskpart"));
            let risk = risk_on(false, &base.join(name), &none);
            assert!(risk.critical, "{name}: {risk:?}");
        }
    }

    #[test]
    fn a_command_that_runs_in_a_drive_s_root_runs_in_a_critical_folder() {
        let d = tempfile::tempdir().unwrap();
        let (node, _) = Node::open(d.path()).unwrap();
        let inner = node.lock().unwrap();
        let root = if cfg!(windows) { r"C:\" } else { "/" };
        assert!(inner.is_critical_folder(Path::new(root)));
        assert!(!inner.is_critical_folder(d.path()));
    }

    #[test]
    fn a_line_and_a_rule_name_are_written_as_the_system_has_them() {
        let a = args(&["a b"]);
        let p = Path::new("Tool");
        assert_eq!(line_on(true, p, &a), "\"Tool\" \"a b\"");
        assert_eq!(line_on(false, p, &a), "Tool 'a b'");
        assert_eq!(rule_name(true, "Git.EXE"), "git.exe");
        assert_eq!(rule_name(false, "Git.EXE"), "Git.EXE");
    }

    /// Outside Windows a bare name is the first file of that name in the
    /// folders of PATH that may be run, and never one the AI may write.
    #[test]
    fn a_bare_name_is_looked_for_in_the_folders_of_the_path() {
        let d = tempfile::tempdir().unwrap();
        let base = crate::git::plain(&d.path().canonicalize().unwrap());
        let (granted, empty, bin) = (base.join("granted"), base.join("empty"), base.join("bin"));
        for dir in [&granted, &empty, &bin] {
            std::fs::create_dir(dir).unwrap();
        }
        for at in [granted.join("git"), bin.join("git")] {
            std::fs::write(&at, "#!/bin/sh\n").unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
        }
        let (node, _) = Node::open(base.join("data")).unwrap();
        node.add_scope(&display(&granted), Access::ReadWrite)
            .unwrap();
        let inner = node.lock().unwrap();
        let path = std::env::join_paths([
            Path::new("relative"),
            &base.join("missing"),
            &granted,
            &empty,
            &bin,
        ])
        .unwrap();
        let found = inner
            .find_program_on(false, "git", Path::new(""), &path)
            .unwrap();
        assert!(paths::same_entry(&found, &bin.join("git")), "{found:?}");
        let git = inner.find_git_on(false, &path).unwrap();
        assert_eq!(git, crate::git::plain(&found));
        // What a connected server is started with holds no folder the AI may
        // write to, there or not yet, and nothing that is not a full path.
        let kept = inner.without_write_grants(
            &std::env::join_paths([
                Path::new("relative"),
                &base.join("missing"),
                &granted,
                &granted.join("later"),
                &bin,
            ])
            .unwrap(),
        );
        let kept: Vec<_> = std::env::split_paths(&kept).collect();
        assert_eq!(kept, [base.join("missing"), bin.clone()]);
        // A path with folders in it is taken as it stands, below the working
        // folder.
        let named = inner
            .find_program_on(false, "bin/git", &base, &path)
            .unwrap();
        assert!(paths::same_entry(&named, &found), "{named:?}");
        let not = inner
            .find_program_on(false, "bin/none", &base, &path)
            .unwrap_err();
        assert!(not.contains("does not exist"), "{not}");

        let only = std::env::join_paths([&granted]).unwrap();
        let not = inner
            .find_program_on(false, "git", Path::new(""), &only)
            .unwrap_err();
        assert!(not.contains("No program named git "), "{not}");
        let not = inner.find_git_on(false, &only).unwrap_err();
        assert!(not.starts_with("Git was not found"), "{not}");
        let not = inner.find_git_on(true, &only).unwrap_err();
        assert!(not.starts_with("Git was not found"), "{not}");
    }

    /// A folder that is not there yet counts as the one a link above it leads
    /// to, and one that cannot be judged is left out.
    #[test]
    fn a_server_never_gets_a_folder_that_leads_to_one_the_ai_may_write_to() {
        let d = tempfile::tempdir().unwrap();
        let base = crate::git::plain(&d.path().canonicalize().unwrap());
        let (granted, readable) = (base.join("granted"), base.join("readable"));
        std::fs::create_dir(&granted).unwrap();
        std::fs::create_dir(&readable).unwrap();
        let link = base.join("link");
        link_to(&link, &granted);
        let (node, _) = Node::open(base.join("data")).unwrap();
        for (dir, access) in [(&granted, Access::ReadWrite), (&readable, Access::Read)] {
            node.add_scope(&display(dir), access).unwrap();
        }
        #[cfg(windows)]
        let unclear = PathBuf::from("C:\\tools:stream");
        #[cfg(unix)]
        let unclear = {
            use std::os::unix::ffi::OsStrExt;
            base.join(OsStr::from_bytes(b"\xff"))
        };
        let path = std::env::join_paths([&link.join("later"), &unclear, &link, &readable]).unwrap();
        let kept = node.lock().unwrap().without_write_grants(&path);
        let kept: Vec<_> = std::env::split_paths(&kept).collect();
        assert_eq!(kept, [readable]);
    }

    /// A link to nothing, and a program spelled another way than the disk
    /// spells it, are followed as far as they go.
    #[test]
    fn what_a_link_leads_to_is_followed_as_far_as_it_goes() {
        let d = tempfile::tempdir().unwrap();
        let base = std::fs::canonicalize(d.path()).unwrap();
        std::fs::write(base.join("tool"), "x").unwrap();
        let steps = reached_on(false, &d.path().join("tool"));
        assert_eq!(
            steps.last().unwrap().canonicalize().unwrap(),
            base.join("tool")
        );
        let link = base.join("nowhere");
        link_to(&link, &base.join("gone").join("deeper"));
        let steps = reached_on(false, &link);
        assert_eq!(steps.len(), 2, "{steps:?}");
        assert!(steps[1].ends_with("gone/deeper"), "{steps:?}");
    }

    #[test]
    fn a_link_never_makes_a_command_less_risky() {
        let d = tempfile::tempdir().unwrap();
        let base = std::fs::canonicalize(d.path()).unwrap();
        std::fs::create_dir(base.join("ls")).unwrap();
        link_to(&base.join("rm"), &base.join("ls"));
        let args = args(&["-rf", "/"]);
        let risk = risk_on(false, &base.join("rm"), &args);
        assert_eq!(risk.class, galamay_protocol::wire::CommandClass::Dangerous);
    }

    #[test]
    fn a_folder_named_like_a_program_or_no_folder_at_all_is_not_found() {
        let d = tempfile::tempdir().unwrap();
        let base = std::fs::canonicalize(d.path()).unwrap();
        std::fs::create_dir_all(base.join("bin").join("tool")).unwrap();
        let (node, _) = Node::open(base.join("data")).unwrap();
        let inner = node.lock().unwrap();
        for folder in [base.join("bin"), base.join("none")] {
            let path_var = std::env::join_paths([&folder]).unwrap();
            let why = inner.find_by_name("tool", &path_var).unwrap_err();
            assert!(why.contains("tool"), "{why}");
        }
    }

    /// A node with commands on for a folder of its own.
    fn commands_in(base: &Path) -> (Node, PathBuf) {
        let work = base.join("work");
        std::fs::create_dir(&work).unwrap();
        let (node, _) = Node::open(base.join("data")).unwrap();
        let shown = work.to_string_lossy();
        node.add_scope(&shown, crate::Access::ReadWrite).unwrap();
        node.set_commands(&shown, true).unwrap();
        node.set_elevated(false).unwrap();
        (node, work)
    }

    fn planned(node: &Node, work: &Path, program: &Path) -> crate::Planned {
        let request = crate::Request::new(
            "r",
            "proc.run",
            serde_json::json!({
                "program": crate::paths::display_raw(program),
                "args": [],
                "cwd": crate::paths::display_raw(work),
            }),
        );
        node.plan("t", &[request]).unwrap().remove(0)
    }

    #[test]
    fn a_program_that_cannot_be_told_to_be_outside_the_data_folder_is_not_run() {
        let d = tempfile::tempdir().unwrap();
        let base = std::fs::canonicalize(d.path()).unwrap();
        let (node, work) = commands_in(&base);
        let program = base.join("tool.exe");
        std::fs::write(&program, "never started").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let runs = std::fs::Permissions::from_mode(0o755);
            std::fs::set_permissions(&program, runs).unwrap();
        }
        let _no = crate::fault::arm(
            "command.step",
            &base,
            0,
            std::io::ErrorKind::PermissionDenied,
        );
        let p = planned(&node, &work, &program);
        assert_eq!(p.verdict, crate::Verdict::Blocked, "{}", p.summary);
        assert!(p.reason.contains("own data folder"), "{}", p.reason);
    }

    #[cfg(unix)]
    #[test]
    fn a_file_not_marked_as_a_program_is_not_run() {
        let d = tempfile::tempdir().unwrap();
        let base = std::fs::canonicalize(d.path()).unwrap();
        let (node, work) = commands_in(&base);
        let program = base.join("tool");
        std::fs::write(&program, "never started").unwrap();
        let p = planned(&node, &work, &program);
        assert_eq!(p.verdict, crate::Verdict::Blocked, "{}", p.summary);
        assert!(p.reason.contains("not marked as a program"), "{}", p.reason);
    }
}
