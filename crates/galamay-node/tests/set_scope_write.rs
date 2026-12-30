//! A listed folder made read and write with its commands as chosen, in one
//! step.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;

use common::*;
use galamay_node::{Access, Node};

/// Closes the node, runs `sql` on its journal and opens it again.
fn with_journal(e: Env, sql: &str) -> Env {
    let Env {
        node,
        data,
        scope,
        outside,
        home,
        opts,
        tmp,
        far_tmp,
    } = e;
    drop(node);
    rusqlite::Connection::open(data.join("journal.db"))
        .unwrap()
        .execute_batch(sql)
        .unwrap();
    let node = Node::open_with(&data, opts.clone()).unwrap().0;
    Env {
        node,
        data,
        scope,
        outside,
        home,
        opts,
        tmp,
        far_tmp,
    }
}

#[test]
fn a_folder_looked_at_only_is_raised_with_the_commands_that_were_asked_for() {
    let e = Env::new();
    fs::create_dir(e.sp("Notes")).unwrap();
    let path = fwd(&e.sp("Notes"));
    let added = e.node.add_scope(&path, Access::Read).unwrap();
    let listed = || {
        e.node
            .listed_scope(&path)
            .map(|s| (s.access, s.commands, s.added_at))
            .unwrap()
    };

    let mut before = (Access::Read, false);
    for commands in [false, true, false] {
        let (was, raised) = e.node.set_scope_write(&path, commands).unwrap();
        assert_eq!((was.access, was.commands), before);
        before = (raised.access, raised.commands);
        assert_eq!(raised.path, added.path);
        assert_eq!(raised.access, Access::ReadWrite);
        assert_eq!(raised.commands, commands);
        assert_eq!(listed(), (Access::ReadWrite, commands, added.added_at));
    }

    // Only a folder with a grant of its own, and only one that is there.
    fs::create_dir(e.sp("Notes/inside")).unwrap();
    for refused in [format!("{path}/inside"), format!("{path}/nothing")] {
        assert!(e.node.set_scope_write(&refused, true).is_err(), "{refused}");
    }
    assert!(e.node.set_scope_write("not/absolute", true).is_err());
    assert_eq!(listed(), (Access::ReadWrite, false, added.added_at));
}

#[test]
fn a_level_the_journal_cannot_take_is_not_reported_as_set() {
    // The change itself fails; then it goes in and the list cannot be read back.
    for (sql, says) in [
        (
            "CREATE TRIGGER damage BEFORE UPDATE ON grants
             BEGIN SELECT RAISE(ABORT, 'the disk is full'); END;",
            "the disk is full",
        ),
        (
            "CREATE TRIGGER damage AFTER UPDATE ON grants
             BEGIN UPDATE grants SET added_at = 'x' WHERE id <> NEW.id; END;",
            "journal",
        ),
    ] {
        let e = Env::new();
        fs::create_dir(e.sp("Notes")).unwrap();
        let path = fwd(&e.sp("Notes"));
        e.node.add_scope(&path, Access::Read).unwrap();
        let e = with_journal(e, sql);
        let why = e.node.set_scope_write(&path, true).unwrap_err().to_string();
        assert!(why.contains(says), "{why}");
    }
}
