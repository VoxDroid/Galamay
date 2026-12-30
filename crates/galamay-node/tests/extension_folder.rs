//! The folder a browser loads Galamay's extension from lies in the data
//! folder. No file tool reaches it, also through a grant of a folder above:
//! whoever writes there changes what runs in the browser.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;

use common::*;
use galamay_node::{Access, Status};
use serde_json::json;

#[test]
fn the_file_tools_cannot_touch_the_extension_in_the_data_folder() {
    let e = Env::new();
    let folder = e.data.join("browser-extension");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("background.js"), "ours").unwrap();
    let file = fwd(&folder.join("background.js"));
    // The folder above the data folder is granted whole.
    let above = e.data.parent().unwrap();
    let _ = e.node.add_scope(&fwd(above), Access::ReadWrite);

    for (tool, args) in [
        ("fs.write", json!({"path": file, "content": "theirs"})),
        (
            "fs.write",
            json!({"path": fwd(&folder.join("new.js")), "content": "theirs"}),
        ),
        ("fs.read", json!({"path": file})),
        ("fs.delete", json!({"path": file})),
        ("fs.delete", json!({"path": fwd(&folder)})),
        (
            "fs.move",
            json!({"from": fwd(&folder), "to": fwd(&above.join("taken"))}),
        ),
    ] {
        let got = e.run1("t1", tool, args.clone());
        assert_ne!(got.status, Status::Ok, "{tool} {args}: {}", got.body);
    }
    assert!(e.node.add_scope(&fwd(&folder), Access::ReadWrite).is_err());
    assert_eq!(
        fs::read_to_string(folder.join("background.js")).unwrap(),
        "ours"
    );
    assert!(!folder.join("new.js").exists());
}
