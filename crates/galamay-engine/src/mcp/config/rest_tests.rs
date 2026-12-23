//! Too many environment variables, and a damaged file that cannot be kept
//! under another name.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeMap;

use super::*;

fn program(env: BTreeMap<String, String>) -> McpConfig {
    McpConfig {
        servers: vec![ServerConfig {
            name: "tool".into(),
            enabled: true,
            transport: Transport::Stdio {
                program: std::env::current_exe()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned(),
                args: Vec::new(),
                cwd: None,
                env,
            },
            tools: Default::default(),
            call_secs: 20,
            rule: ServerRule::Ask,
        }],
    }
}

#[test]
fn a_server_program_gets_only_so_many_environment_variables() {
    let env = |n: usize| (0..n).map(|i| (format!("V{i}"), "x".to_owned())).collect();
    assert!(program(env(64)).check().is_ok());
    let why = program(env(65)).check().unwrap_err();
    assert!(why.contains("environment variable"), "{why}");
}

/// Saving over a damaged file that another program holds open would lose
/// what is in it, so nothing is saved.
#[cfg(windows)]
#[test]
fn a_damaged_file_that_cannot_be_put_aside_is_not_written_over() {
    use std::os::windows::fs::OpenOptionsExt as _;

    let d = tempfile::tempdir().unwrap();
    let path = d.path().join(MCP_SERVERS_FILE);
    std::fs::write(&path, "{damaged").unwrap();
    let held = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&path)
        .unwrap();
    let why = McpConfig::default().save(d.path()).unwrap_err();
    assert!(why.contains("could not be put aside"), "{why}");
    drop(held);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "{damaged");
}
