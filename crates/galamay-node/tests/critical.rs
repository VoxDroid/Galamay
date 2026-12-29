//! Commands that ask in every mode, as the node plans them, and commands on
//! by default in a new grant. Nothing here is run.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::path::PathBuf;

use common::*;
use galamay_node::{Access, CallContext, NodeOptions, Planned};
use serde_json::json;

fn shell(e: &Env, line: &str, cwd: &str) -> Planned {
    let (program, flag) = if cfg!(windows) {
        ("cmd", "/c")
    } else {
        ("sh", "-c")
    };
    let call = json!({"program": program, "args": [flag, line], "cwd": cwd});
    e.plan("t", &[req("r", "proc.run", call)]).remove(0)
}

const ALWAYS: &str = "It asks in every approval mode, Bypass included.";
const BUT_BYPASS: &str = "A dangerous command asks in every approval mode except Bypass.";

fn ready() -> Env {
    let e = Env::new();
    e.node.set_commands(&e.p(""), true).unwrap();
    e.node.set_elevated(false).unwrap();
    e
}

#[test]
fn a_plan_says_that_a_critical_command_asks_in_every_mode() {
    let e = ready();
    let p = shell(&e, "vssadmin delete shadows /all", &e.p(""));
    assert!(p.critical, "{p:?}");
    assert!(p.reason.ends_with(ALWAYS), "{}", p.reason);
    assert!(!p.reason.contains(BUT_BYPASS), "{}", p.reason);
    assert!(p.reason.starts_with("Dangerous: "), "{}", p.reason);

    let p = shell(&e, "shutdown -h now", &e.p(""));
    assert!(!p.critical);
    assert!(p.reason.ends_with(BUT_BYPASS), "{}", p.reason);
}

#[test]
fn a_delete_of_everything_here_is_critical_only_in_the_home_folder() {
    let e = ready();
    let home = fwd(&e.home);
    e.node.add_scope(&home, Access::ReadWrite).unwrap();
    e.node.set_commands(&home, true).unwrap();
    let line = if cfg!(windows) {
        "rd /s /q ."
    } else {
        "rm -rf ."
    };
    let p = shell(&e, line, &home);
    assert!(p.critical, "{}", p.reason);
    assert!(p.reason.contains("your home folder"), "{}", p.reason);
    assert!(!shell(&e, line, &e.p("")).critical);
}

#[test]
fn text_typed_into_a_shell_is_looked_at_too() {
    let e = ready();
    let mut r = req("c", "proc.write", json!({"id": "p1", "text": "rm -rf /"}));
    r.context = Some(CallContext::Input {
        instance: 1,
        program: PathBuf::from(if cfg!(windows) {
            "C:/Program Files/Git/bin/bash.exe"
        } else {
            "/bin/sh"
        }),
        args: Vec::new(),
        cwd: e.scope.clone(),
        pending: String::new(),
    });
    let p = e.plan("t", &[r]).remove(0);
    assert!(p.critical, "{}", p.reason);
    assert!(p.reason.ends_with(ALWAYS), "{}", p.reason);
}

fn commands(e: &Env, path: &str) -> bool {
    e.node
        .scopes()
        .unwrap()
        .iter()
        .find(|s| s.path.replace('\\', "/").ends_with(path))
        .unwrap()
        .commands
}

#[test]
fn a_new_read_and_write_grant_has_commands_on_where_the_app_asks_for_it() {
    let e = Env::with(NodeOptions {
        commands_with_write: true,
        ..NodeOptions::default()
    });
    // The grant the helper made, new.
    assert!(commands(&e, "scope"));
    std::fs::create_dir(e.outside.join("a")).unwrap();
    let a = e.o("a");
    assert!(e.node.add_scope(&a, Access::ReadWrite).unwrap().commands);
    // Switched off by the user, and granted again: what they chose stays.
    e.node.set_commands(&a, false).unwrap();
    assert!(!e.node.add_scope(&a, Access::ReadWrite).unwrap().commands);
    // Read only has none, and a raise to read and write has them again.
    assert!(!e.node.add_scope(&a, Access::Read).unwrap().commands);
    assert!(e.node.add_scope(&a, Access::ReadWrite).unwrap().commands);
}

#[test]
fn a_new_grant_has_commands_off_in_the_library() {
    let e = Env::new();
    assert!(!commands(&e, "scope"));
    std::fs::create_dir(e.outside.join("a")).unwrap();
    let a = e.o("a");
    assert!(!e.node.add_scope(&a, Access::Read).unwrap().commands);
    assert!(!e.node.add_scope(&a, Access::ReadWrite).unwrap().commands);
    // Rows that are there are never touched: opening with the setting on
    // changes nothing until a folder is granted.
    let Env {
        node,
        data,
        mut opts,
        tmp,
        ..
    } = e;
    drop(node);
    opts.commands_with_write = true;
    let (node, _) = galamay_node::Node::open_with(&data, opts).unwrap();
    assert!(node.scopes().unwrap().iter().all(|s| !s.commands));
    drop(node);
    drop(tmp);
}

#[test]
fn the_options_show_the_setting() {
    let shown = format!("{:?}", NodeOptions::default());
    assert!(shown.contains("commands_with_write: false"), "{shown}");
}
