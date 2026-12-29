//! The grant a folder has of its own, asked for before a folder is added: it
//! goes by the folder's identity on disk, and changes nothing.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;

use common::*;
use galamay_node::Access;

#[test]
fn only_the_listed_folder_itself_is_answered_however_it_is_spelled() {
    let e = Env::new();
    fs::create_dir(e.sp("Notes")).unwrap();
    fs::create_dir(e.sp("Notes/inside")).unwrap();
    let path = fwd(&e.sp("Notes"));
    assert!(e.node.listed_scope(&path).is_none());
    let before = e.node.scopes().unwrap().len();
    let added = e.node.add_scope(&path, Access::Read).unwrap();

    for spelled in [
        path.clone(),
        format!("{path}/"),
        format!("{path}/inside/.."),
    ] {
        let found = e.node.listed_scope(&spelled).expect(&spelled);
        assert_eq!(found.path, added.path, "{spelled}");
        assert_eq!(found.access, Access::Read);
        assert!(!found.commands);
    }

    // A folder inside it has no grant of its own; nor has a path that cannot be read.
    assert!(e.node.listed_scope(&format!("{path}/inside")).is_none());
    assert!(e.node.listed_scope(&format!("{path}/nothing")).is_none());
    assert!(e.node.listed_scope("not/absolute").is_none());

    // Another folder under the old name is not the folder that was listed.
    fs::rename(e.sp("Notes"), e.sp("Moved")).unwrap();
    fs::create_dir(e.sp("Notes")).unwrap();
    assert!(e.node.listed_scope(&path).is_none());
    // Asking changed nothing.
    assert_eq!(e.node.scopes().unwrap().len(), before + 1);
}
