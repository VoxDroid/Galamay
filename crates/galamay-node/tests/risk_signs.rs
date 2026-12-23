//! Signs with a meaning of their own in one shell and none in another: what
//! follows them is still read as the command it is (section 6, "Command risk
//! classes"). Every test only classifies text; no command is ever run.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use galamay_node::risk::classify;
use galamay_protocol::wire::CommandClass::{self, Dangerous, Safe};

#[track_caller]
fn lines(shell: [&str; 2], want: CommandClass, texts: &[&str]) {
    let mut bad = Vec::new();
    for text in texts {
        let got = classify(shell[0], &[shell[1].to_owned(), (*text).to_owned()]);
        if got.class != want {
            bad.push(format!("{text:?}: got {:?} ({})", got.class, got.why));
        }
    }
    assert!(bad.is_empty(), "wanted {want:?}\n{}", bad.join("\n"));
}

const PS: [&str; 2] = ["powershell", "-Command"];
const SH: [&str; 2] = ["sh", "-c"];
const CMD: [&str; 2] = ["cmd", "/c"];

#[test]
fn a_sign_powershell_reads_in_its_own_way_hides_nothing_after_it() {
    lines(
        PS,
        Dangerous,
        &[
            // An escaped blank is a part of the word, any other sign too.
            "echo a` b; rm -Recurse y",
            "r`m -Recurse y",
            "echo a`tb; rm -Recurse y",
            // `<` stands for nothing yet, alone or in a name.
            "echo a < b; rm -Recurse y",
            "echo x >a<b; rm -Recurse y",
            // `--%` holds the line up to a `|` or `&&` that is not quoted.
            "tool --% \"a|b\" && rm -Recurse y",
            "tool --% a & b | rm -Recurse y",
            "tool --% \"a&&b\" c | rm -Recurse y",
            // Written another way it is a word like any other.
            "echo `--%; rm -Recurse y",
            "echo \"--%\"; rm -Recurse y",
            "echo x--%; rm -Recurse y",
            // An entry with nothing in it.
            "$x = @{;a = $(rm -Recurse y)}",
            "$x = @{}; rm -Recurse y",
            "echo $? $$ $^; rm -Recurse y",
        ],
    );
}

#[test]
fn the_same_signs_in_the_other_shells_hide_nothing_either() {
    lines(
        SH,
        Dangerous,
        &[
            "echo $?; rm -rf y",
            "echo $^; rm -rf y",
            "echo x >a<b; rm -rf y",
            "echo x >a<b && rm -rf y",
        ],
    );
    lines(
        CMD,
        Dangerous,
        &[
            "echo $$ & rd /s /q y",
            "echo $? & rd /s /q y",
            "echo x >a<b & rd /s /q y",
            "echo x >a(b & rd /s /q y",
        ],
    );
}

#[test]
fn such_signs_in_a_line_that_only_prints_make_it_no_worse() {
    lines(PS, Safe, &["echo a` b", "echo $?", "echo a`tb"]);
    lines(SH, Safe, &["echo $?", "echo $$"]);
}
