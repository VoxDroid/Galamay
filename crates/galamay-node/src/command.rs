//! Commands (section 7 item 15): where they may run, finding the program,
//! and the command line Windows passes to it.

use std::path::{Path, PathBuf};

use galamay_protocol::wire::{AtLimit, CommandPreview};

use crate::node::Inner;
use crate::paths::{self, display, display_full, is_within};
use crate::text::shown_str;
use crate::tools::RunArgs;
use crate::types::Access;

/// Longest command line Windows accepts, in UTF-16 code units.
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

/// Characters that make the Rust runtime quote an argument to a batch file.
const BATCH_SPECIAL: &[char] = &[
    '\t', ' ', '&', '(', ')', '[', ']', '{', '}', '^', '=', ';', '!', '\'', '+', ',', '`', '~',
];

/// One argument as the Microsoft C runtime splits command lines, quoted
/// when it holds a space or tab or is empty (the rules the Rust runtime
/// writes arguments by).
fn push_arg(out: &mut String, arg: &str, quote: bool) {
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

/// The command line Windows gets for `program` and `args`.
pub(crate) fn command_line(program: &Path, args: &[String]) -> String {
    let prog = program.to_string_lossy();
    let mut out = String::new();
    if is_batch(program) {
        out.push_str("cmd.exe /e:ON /v:OFF /d /c \"\"");
        out.push_str(&prog);
        out.push('"');
        for a in args {
            out.push(' ');
            let quote = a.is_empty() || a.contains(BATCH_SPECIAL);
            push_arg(&mut out, a, quote);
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

impl Inner {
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
            return self
                .real(&joined)
                .ok_or_else(|| format!("The program {} does not exist.", display(&joined)));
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
        Err(format!(
            "No program named {} was found in the folders of PATH (Galamay never looks in the working folder, nor in PATH folders inside granted read and write folders). Give its full path, or install it and restart Galamay.",
            crate::text::quote(program, 64)
        ))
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
        crate::types::RunFacts {
            class: preview
                .class
                .unwrap_or(galamay_protocol::wire::CommandClass::Caution),
            by_name: !a.program.contains(['/', '\\']),
            name: plain
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default()
                .to_lowercase(),
            path: crate::allow::normal_path(&plain.to_string_lossy()),
            writable: self.in_write_grant(program),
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
    ) -> Result<(PathBuf, String, CommandPreview), String> {
        if !cfg!(windows) {
            return Err("Commands run only on Windows in this version of Galamay.".into());
        }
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
        if !has_ext(&program, &RUNNABLE) {
            return Err(format!(
                "{shown} is not a program Galamay runs: it must end in .exe, .com, .cmd or .bat. To run a script, run its interpreter as the program."
            ));
        }
        if let Some(why) = paths::sensitive_reason(&program) {
            return Err(format!("{shown} is protected: {why}."));
        }
        if is_within(&program, &self.data_dir) || self.inside_data_dir(&program).unwrap_or(true) {
            return Err(format!(
                "{shown} is inside Galamay's own data folder, which no command may run from."
            ));
        }
        if std::env::current_exe()
            .ok()
            .is_some_and(|e| paths::same_entry(&e, &program))
        {
            return Err("A command may not run Galamay itself.".into());
        }
        let name = program
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if name == "sudo.exe" || name == "runas.exe" {
            return Err(format!(
                "{name} runs programs with other rights, so Galamay does not run it."
            ));
        }
        if is_batch(&program) {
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
                "The command line would be {units} characters long, and Windows takes at most {LINE_MAX}."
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
        let risk = crate::risk::classify(&program.to_string_lossy(), &a.args);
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
        };
        Ok((program, line, preview))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_lines_follow_the_c_runtime_rules() {
        let p = Path::new(r"C:\Tools\x.exe");
        let args: Vec<String> = ["a b", "", r#"say "hi""#, r"C:\dir\", "plain"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(
            command_line(p, &args),
            r#""C:\Tools\x.exe" "a b" "" "say \"hi\"" C:\dir\ plain"#
        );
        let b = Path::new(r"C:\Tools\run.cmd");
        assert_eq!(
            command_line(b, &["a,b".into(), "c".into()]),
            r#"cmd.exe /e:ON /v:OFF /d /c ""C:\Tools\run.cmd" "a,b" c""#
        );
        assert!(!"a&b".chars().all(batch_safe));
        assert!("C:/x y-1.txt".chars().all(batch_safe));
    }
}
