//! Long and odd tool descriptions, servers too large to be listed in full,
//! and the last limits of single fields a receiver checks.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use galamay_protocol::text::{
    ParamSpec, SERVER_DESCRIPTION_CHARS, SERVER_LISTED_CHARS, SERVERS_LISTED_CHARS,
    ServerCatalogue, ToolSpec, instruction_block, instruction_block_with,
};
use galamay_protocol::wire::{
    Bytes32, CallPreview, MAX_COMMAND_NAME_CHARS, MAX_EXTERNAL_ARGUMENTS_CHARS, SiteEntry,
};
use serde_json::{Value, json};

fn tool(name: &str, description: &str) -> ToolSpec {
    ToolSpec {
        name: name.to_owned(),
        params: Vec::<ParamSpec>::new(),
        description: description.to_owned(),
    }
}

#[test]
fn a_tool_without_a_description_is_listed_by_its_signature_alone() {
    let block = instruction_block(&[tool("x.bare", "  ")], &[]);
    assert!(block.contains("- x.bare()\n"), "{block}");
}

#[test]
fn line_and_paragraph_separators_do_not_break_a_tool_line() {
    let block = instruction_block(&[tool("x.a", "one\u{2028}two\u{2029}three")], &[]);
    assert!(block.contains(": one two three\n"), "{block}");
}

fn server(name: &str, tools: usize, description: &str) -> ServerCatalogue {
    ServerCatalogue {
        name: name.to_owned(),
        tools: (0..tools)
            .map(|i| tool(&format!("{name}.t{i}"), description))
            .collect(),
    }
}

#[test]
fn a_long_server_description_is_cut() {
    let long = "d".repeat(SERVER_DESCRIPTION_CHARS + 50);
    let block = instruction_block_with(&[], &[], &[server("s", 1, &long)]);
    let cut = format!(": {}\u{2026}\n", "d".repeat(SERVER_DESCRIPTION_CHARS - 1));
    assert!(block.contains(&cut), "{block}");
}

#[test]
fn a_server_too_long_to_list_is_summed_up() {
    let description = "d".repeat(SERVER_DESCRIPTION_CHARS);
    // Fifteen tools are few enough, but their lines are too long together.
    let tools = 15;
    assert!(tools * (SERVER_DESCRIPTION_CHARS + 100) > SERVER_LISTED_CHARS);
    let long_name = "n".repeat(100);
    let mut big = server("big", tools, &description);
    for t in &mut big.tools {
        t.name = format!("{long_name}{}", t.name);
    }
    let block = instruction_block_with(&[], &[], &[big]);
    assert!(block.contains("Call tools.list"), "{block}");
}

#[test]
fn servers_past_the_room_for_all_of_them_are_summed_up() {
    let description = "d".repeat(150);
    let count = SERVERS_LISTED_CHARS / 1_500 + 2;
    let servers: Vec<ServerCatalogue> = (0..count)
        .map(|i| server(&format!("s{i}"), 10, &description))
        .collect();
    let block = instruction_block_with(&[], &[], &servers);
    assert!(block.contains("- s0.t0()"), "the first are listed");
    assert!(
        block.contains(&format!("\"server\": \"s{}\"", count - 1)),
        "the last is summed up"
    );
}

fn preview(more: Value) -> Result<(), String> {
    let mut v = json!({
        "call_id": "c1", "tool": "t", "summary": "s", "risk": "run",
        "reversible": false, "reason": "r", "effects": [],
        "preview": Bytes32::new([1; 32]).to_text(),
    });
    for (k, x) in more.as_object().unwrap() {
        v[k] = x.clone();
    }
    serde_json::from_value::<CallPreview>(v)
        .map_err(|e| e.to_string())?
        .check()
}

#[test]
fn long_external_arguments_and_terminal_names_are_refused() {
    let arguments = "a".repeat(MAX_EXTERNAL_ARGUMENTS_CHARS + 1);
    let why = preview(json!({"risk": "external", "external": {
        "server": "s", "tool": "t", "arguments": arguments, "complete": false,
        "read_only": false, "destructive": false}}))
    .unwrap_err();
    assert!(why.contains("external `arguments`"), "{why}");
    let why = preview(json!({"command": {
        "program": "p", "args": [], "line": "p", "background": false,
        "wait_secs": 1, "at_limit": "stop",
        "terminal": "a".repeat(MAX_COMMAND_NAME_CHARS + 1)}}))
    .unwrap_err();
    assert!(why.contains("`terminal`"), "{why}");
}

#[test]
fn a_site_host_may_hold_digits() {
    let site = SiteEntry {
        id: "my-site".into(),
        name: "A".into(),
        origins: vec!["https://chat2.example".into()],
        new_chat_url: "https://chat2.example/new".into(),
    };
    assert_eq!(site.check(), Ok(()));
}
