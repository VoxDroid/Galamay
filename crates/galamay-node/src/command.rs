//! Commands (section 7 item 15): where they may run, finding the program,
//! and the command line as people read it: on Windows the one the system
//! passes to the program, elsewhere the words quoted as a shell would need
//! them (no shell reads it; the program gets the arguments as they are).
//!
//! On Linux and macOS a program is often a link whose own name matters: `ls`
//! may lead to `coreutils`, `cargo` to `rustup`. So the program stays the
//! path that was found, and every check looks at each step of where it
//! leads as well ([`reached`]).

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
    if cfg!(windows) {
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
    let mut out = vec![program.to_path_buf()];
    if cfg!(windows) {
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
        if let (Some(dir), Some(name)) = (at.parent(), at.file_name()) {
            if let Ok(dir) = dir.canonicalize() {
                at = dir.join(name);
            }
        }
        out.push(at.clone());
    }
    if let Ok(real) = program.canonicalize() {
        if !out.contains(&real) {
            out.push(real);
        }
    }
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
    let mut risk = crate::risk::classify(&program.to_string_lossy(), args);
    for step in reached(program).iter().skip(1) {
        let name = file_name(step);
        if name == file_name(program) || MANY_IN_ONE.contains(&name) {
            continue;
        }
        let other = crate::risk::classify(&step.to_string_lossy(), args);
        if other.class > risk.class {
            risk = other;
        }
    }
    risk
}

impl Inner {
    /// The git program the git tools run: found as a command's program is,
    /// so never one in a folder the AI may write to.
    pub(crate) fn find_git(&self) -> Result<PathBuf, String> {
        let name = if cfg!(windows) { "git.exe" } else { "git" };
        self.find_program(name, Path::new(""))
            .map(|p| crate::git::plain(&p))
            .map_err(|_| {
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

    /// Finds the program as section 7 item 15 says.
    pub(crate) fn find_program(&self, program: &str, cwd: &Path) -> Result<PathBuf, String> {
        if program.contains(['/', '\\']) {
            let p = Path::new(program);
            let joined = if p.is_absolute() {
                p.to_path_buf()
            } else {
                cwd.join(p)
            };
            let found = if cfg!(windows) {
                self.real(&joined)
            } else {
                self.with_real_folder(&joined)
            };
            return found
                .ok_or_else(|| format!("The program {} does not exist.", display(&joined)));
        }
        if !cfg!(windows) {
            return self.find_by_name(program);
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
        let path_var = std::env::var_os("PATH").unwrap_or_default();
        for entry in std::env::split_paths(&path_var) {
            if entry.as_os_str().is_empty() || !entry.is_absolute() {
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
        let name = p.file_name()?;
        let at = self.real(p.parent()?)?.join(name);
        at.exists().then_some(at)
    }

    /// Finds a bare name in the folders of PATH on Linux and macOS. A link
    /// keeps its own name, and one that leads into a read and write grant
    /// is passed over.
    fn find_by_name(&self, program: &str) -> Result<PathBuf, String> {
        for entry in std::env::split_paths(&crate::childenv::search_path()) {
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
            };
        }
        risk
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
    ) -> Result<CommandPreview, String> {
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
        let risk = crate::risk::classify_input(file_name(program), &whole);
        Ok(CommandPreview {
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
        })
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
            name: if cfg!(windows) {
                name.to_lowercase()
            } else {
                name.to_owned()
            },
            runs_code: reached(program)
                .iter()
                .any(|p| crate::allow::runs_code(file_name(p))),
            path: crate::allow::normal_path(&plain.to_string_lossy()),
            writable: self.any_in_write_grant(program),
            args: a.args.clone(),
        }
    }

    /// Plans `proc.run`: the working folder, the program and the command
    /// line. Returns the real working folder and program, the line and the
    /// preview of the command.
    pub(crate) fn plan_run(
        &self,
        a: &RunArgs,
        cwd: PathBuf,
        scope_index: usize,
        context: Option<&CallContext>,
    ) -> Result<(PathBuf, String, CommandPreview), String> {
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
            if is_within(step, &self.data_dir) || self.inside_data_dir(step).unwrap_or(true) {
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
        let line_shown = shown_str(&line);
        let args_shown: Vec<String> = a.args.iter().map(|s| shown_str(s)).collect();
        if line_shown.chars().count() > galamay_protocol::wire::MAX_COMMAND_LINE_CHARS
            || args_shown.iter().map(|s| s.chars().count()).sum::<usize>()
                > galamay_protocol::wire::MAX_COMMAND_LINE_CHARS
        {
            return Err(
                "The command line holds too many characters that must be shown escaped.".into(),
            );
        }
        // The class is read from the program that will run (its resolved
        // file name) and the arguments exactly as given.
        let risk = self.class_in(&program, &a.args, context);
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
        Ok((program, line, preview))
    }
}

fn not_found(program: &str) -> String {
    format!(
        "No program named {} was found in the folders of PATH (Galamay never looks in the working folder, nor in PATH folders inside granted read and write folders). Give its full path, or install it and restart Galamay.",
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
