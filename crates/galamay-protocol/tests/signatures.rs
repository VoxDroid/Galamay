//! How a tool and its arguments are written out for the AI.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use galamay_protocol::text::{
    ParamKind, ParamSpec, ServerCatalogue, ToolSpec, instruction_block_with,
};

/// The long form, as `tools.list` gives it, names every kind of argument; the
/// short form names a kind only where the argument's name does not.
#[test]
fn every_kind_of_argument_has_a_long_and_a_short_name() {
    use ParamKind::*;
    for (kind, long, short) in [
        (Path, "path", ""),
        (String, "string", ""),
        (Number, "number", ""),
        (Boolean, "boolean", "bool"),
        (Edits, "[{old: string, new: string}]", "[{old, new}]"),
        (Strings, "string[]", "string[]"),
        (
            FileEdits,
            "[{path: path, edits: [{old: string, new: string}]}]",
            "[{path, edits}]",
        ),
        (Paths, "path[]", "path[]"),
        (
            Todos,
            "[{text: string, status: \"todo\"|\"doing\"|\"done\"}]",
            "[{text, status}]",
        ),
        (Object, "object", "object"),
        (Array, "array", "array"),
        (Any, "any", "any"),
    ] {
        assert_eq!((kind.as_str(), kind.compact()), (long, short), "{kind:?}");
    }
}

#[test]
fn a_servers_tool_without_a_description_is_listed_by_its_signature_alone() {
    let tool = ToolSpec {
        name: "mcp.notes.add".into(),
        params: vec![ParamSpec::optional("item", ParamKind::Any)],
        description: " \n ".into(),
    };
    let server = ServerCatalogue {
        name: "notes".into(),
        tools: vec![tool],
    };
    let block = instruction_block_with(&[], &[], &[server]);
    assert!(
        block.lines().any(|l| l == "- mcp.notes.add(item?: any)"),
        "{block}"
    );
}
