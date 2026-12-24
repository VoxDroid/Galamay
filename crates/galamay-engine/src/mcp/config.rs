//! The servers the user connected, kept in `mcp-servers.json` in the data
//! folder. Only the desktop app changes it, through the engine API; nothing
//! from the link or the AI can.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

/// The file in the data folder.
pub const MCP_SERVERS_FILE: &str = "mcp-servers.json";
/// Most servers.
pub const MAX_SERVERS: usize = 16;
/// Longest server name; see [`galamay_protocol::wire::MAX_SERVER_NAME_CHARS`].
pub const MAX_SERVER_NAME: usize = galamay_protocol::wire::MAX_SERVER_NAME_CHARS;
/// Default and longest wait for one tool call, in seconds.
pub const DEFAULT_CALL_SECS: u64 = 120;
/// Longest wait for one tool call that a setting can ask for, in seconds.
pub const MAX_CALL_SECS: u64 = 3_600;

/// How Galamay reaches a server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Transport {
    /// A program on this computer, spoken to over its standard input and
    /// output. It is started when the server is switched on and ends with
    /// Galamay.
    Stdio {
        /// The program: an absolute path.
        program: String,
        /// Its arguments.
        #[serde(default)]
        args: Vec<String>,
        /// The folder it starts in.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cwd: Option<String>,
        /// Variables added to its environment. These may hold tokens.
        #[serde(default)]
        env: BTreeMap<String, String>,
    },
    /// A server reached over streamable HTTP: `https`, or `http` to this
    /// computer only.
    Http {
        /// Its address.
        url: String,
        /// Headers sent with every request, such as `Authorization`. These
        /// may hold tokens.
        #[serde(default)]
        headers: BTreeMap<String, String>,
    },
    /// A server reached over a WebSocket with the sub-protocol `mcp`: `wss`,
    /// or `ws` to this computer only.
    #[serde(rename = "websocket")]
    WebSocket {
        /// Its address.
        url: String,
        /// Headers sent with the opening request, such as `Authorization`.
        /// These may hold tokens.
        #[serde(default)]
        headers: BTreeMap<String, String>,
    },
}

/// What the user set for one tool of a server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolSetting {
    /// Whether the AI is told about it and may call it.
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Whether a call runs without asking.
    #[serde(default)]
    pub allow: bool,
}

impl Default for ToolSetting {
    fn default() -> Self {
        Self {
            enabled: true,
            allow: false,
        }
    }
}

fn yes() -> bool {
    true
}

/// What the user decided for a whole server. Only the user sets it, in the
/// desktop app; nothing from the link, the AI or a tool result can.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServerRule {
    /// Its tools run without asking in Auto mode, and ask in every stricter
    /// mode. A tool the user switched off stays off.
    Allow,
    /// Every call of its tools asks, unless the user allowed that tool
    /// itself. The default for a new server.
    #[default]
    Ask,
    /// The server is not started, none of its tools are offered to the AI,
    /// and a call of one is refused.
    Block,
}

impl ServerRule {
    /// The rule as the desktop app writes it.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Allow => "allow",
            Self::Ask => "ask",
            Self::Block => "block",
        }
    }
}

/// One server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerConfig {
    /// Its name: 1 to 24 of `a-z 0-9 _ -`, starting with a letter. The AI
    /// calls its tools as `mcp.<name>.<tool>`.
    pub name: String,
    /// Whether it is switched on.
    #[serde(default = "yes")]
    pub enabled: bool,
    /// How to reach it.
    pub transport: Transport,
    /// Settings of its tools, by the tool's name. A tool not listed is
    /// enabled and asks before each call.
    #[serde(default)]
    pub tools: BTreeMap<String, ToolSetting>,
    /// How long one call may take, in seconds.
    #[serde(default = "default_call_secs")]
    pub call_secs: u64,
    /// Allow, ask or block the whole server.
    #[serde(default)]
    pub rule: ServerRule,
}

fn default_call_secs() -> u64 {
    DEFAULT_CALL_SECS
}

impl ServerConfig {
    /// The setting of tool `name`.
    pub fn tool(&self, name: &str) -> ToolSetting {
        self.tools.get(name).copied().unwrap_or_default()
    }
}

/// Every server.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpConfig {
    /// The servers, in the order the user added them.
    #[serde(default)]
    pub servers: Vec<ServerConfig>,
}

/// Whether `name` is a valid server name.
pub fn valid_name(name: &str) -> bool {
    let b = name.as_bytes();
    !b.is_empty()
        && b.len() <= MAX_SERVER_NAME
        && b[0].is_ascii_lowercase()
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'_' || *c == b'-')
}

impl McpConfig {
    /// Checks every rule of a configuration.
    pub fn check(&self) -> Result<(), String> {
        if self.servers.len() > MAX_SERVERS {
            return Err(format!("At most {MAX_SERVERS} servers can be connected."));
        }
        let mut seen = std::collections::HashSet::new();
        for s in &self.servers {
            if !valid_name(&s.name) {
                return Err(format!(
                    "The server name {:?} is not valid: use 1 to {MAX_SERVER_NAME} of a-z 0-9 _ -, starting with a letter.",
                    s.name
                ));
            }
            if !seen.insert(s.name.as_str()) {
                return Err(format!("Two servers are named {}.", s.name));
            }
            if !(1..=MAX_CALL_SECS).contains(&s.call_secs) {
                return Err(format!(
                    "The time for one call of {} must be 1 to {MAX_CALL_SECS} seconds.",
                    s.name
                ));
            }
            match &s.transport {
                Transport::Stdio {
                    program,
                    args,
                    cwd,
                    env,
                } => {
                    if !Path::new(program).is_absolute() {
                        return Err(format!(
                            "The program of {} must be given as a full path.",
                            s.name
                        ));
                    }
                    if args.len() > 64 || args.iter().any(|a| a.len() > 4_096) {
                        return Err(format!("The arguments of {} are too long.", s.name));
                    }
                    if let Some(d) = cwd {
                        if !Path::new(d).is_absolute() {
                            return Err(format!(
                                "The start folder of {} must be given as a full path.",
                                s.name
                            ));
                        }
                    }
                    if env.len() > 64
                        || env.iter().any(|(k, v)| {
                            k.is_empty() || k.contains('=') || k.contains('\0') || v.contains('\0')
                        })
                    {
                        return Err(format!(
                            "An environment variable of {} is not valid.",
                            s.name
                        ));
                    }
                }
                Transport::Http { url, headers } => {
                    super::client::check_url(url)
                        .map_err(|e| format!("The address of {}: {e}.", s.name))?;
                    if headers.len() > 32 {
                        return Err(format!("{} has too many headers.", s.name));
                    }
                }
                Transport::WebSocket { url, headers } => {
                    super::client::check_ws_url(url)
                        .map_err(|e| format!("The address of {}: {e}.", s.name))?;
                    if headers.len() > 32 {
                        return Err(format!("{} has too many headers.", s.name));
                    }
                    super::client::check_ws_headers(headers)
                        .map_err(|e| format!("The headers of {}: {e}.", s.name))?;
                }
            }
        }
        Ok(())
    }

    /// Loads the file, or an empty configuration when there is none. A file
    /// that cannot be read or does not hold a valid configuration gives an
    /// empty one and a warning; the file is left as it is.
    pub fn load(dir: &Path) -> (McpConfig, Option<String>) {
        let path = dir.join(MCP_SERVERS_FILE);
        let bytes = match std::fs::read(&path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return (McpConfig::default(), None);
            }
            Err(e) => {
                return (
                    McpConfig::default(),
                    Some(format!(
                        "The connected servers could not be read from {} ({e}); none are connected.",
                        path.display()
                    )),
                );
            }
        };
        let parsed: Result<McpConfig, String> =
            serde_json::from_slice(&bytes).map_err(|e| e.to_string());
        match parsed.and_then(|c| c.check().map(|()| c)) {
            Ok(c) => (c, None),
            Err(e) => (
                McpConfig::default(),
                Some(format!(
                    "The connected servers in {} are not valid ({e}); none are connected.",
                    path.display()
                )),
            ),
        }
    }

    /// Writes the file: a temporary file, then a rename. A file that is not
    /// a valid configuration is kept under another name.
    pub fn save(&self, dir: &Path) -> Result<(), String> {
        if McpConfig::load(dir).1.is_some() {
            McpConfig::put_aside(dir)?;
        }
        let path = dir.join(MCP_SERVERS_FILE);
        let tmp = dir.join(format!("{MCP_SERVERS_FILE}.tmp"));
        serde_json::to_vec_pretty(self)
            .map_err(std::io::Error::from)
            .and_then(|bytes| std::fs::write(&tmp, bytes))
            .and_then(|()| std::fs::rename(&tmp, &path))
            .map_err(|e| format!("the connected servers could not be saved ({e})"))
    }

    /// Keeps the file under another name, so that a new one does not lose
    /// the servers in it.
    pub(crate) fn put_aside(dir: &Path) -> Result<(), String> {
        galamay_node::fault::at("mcp.put_aside", &dir.join(MCP_SERVERS_FILE))
            .and_then(|()| {
                crate::liststore::put_aside(dir, MCP_SERVERS_FILE, "mcp-servers.damaged.json")
            })
            .map_err(|e| {
                format!("the damaged file of the connected servers could not be put aside ({e})")
            })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn names_and_addresses_are_checked() {
        assert!(valid_name("github"));
        assert!(valid_name("my-files_2"));
        assert!(!valid_name("GitHub"));
        assert!(!valid_name("2fast"));
        assert!(!valid_name("a.b"));
        assert!(!valid_name(""));
        assert!(!valid_name(&"a".repeat(25)));
        let server = |name: &str, url: &str| ServerConfig {
            name: name.into(),
            enabled: true,
            transport: Transport::Http {
                url: url.into(),
                headers: BTreeMap::new(),
            },
            tools: BTreeMap::new(),
            call_secs: DEFAULT_CALL_SECS,
            rule: ServerRule::Ask,
        };
        let ok = McpConfig {
            servers: vec![server("a", "https://example.com/mcp")],
        };
        assert!(ok.check().is_ok());
        let plain = McpConfig {
            servers: vec![server("a", "http://example.com/mcp")],
        };
        assert!(plain.check().is_err());
        let twice = McpConfig {
            servers: vec![
                server("a", "https://example.com/mcp"),
                server("a", "https://example.org/mcp"),
            ],
        };
        assert!(twice.check().is_err());
    }

    #[test]
    fn a_websocket_address_is_checked_like_an_http_one() {
        let server = |url: &str, headers: &[(&str, &str)]| McpConfig {
            servers: vec![ServerConfig {
                name: "w".into(),
                enabled: true,
                transport: Transport::WebSocket {
                    url: url.into(),
                    headers: headers
                        .iter()
                        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                        .collect(),
                },
                tools: BTreeMap::new(),
                call_secs: DEFAULT_CALL_SECS,
                rule: ServerRule::Ask,
            }],
        };
        assert!(server("wss://example.com/mcp", &[]).check().is_ok());
        assert!(server("ws://127.0.0.1:9/mcp", &[]).check().is_ok());
        assert!(
            server("wss://example.com/mcp", &[("Authorization", "Bearer t")])
                .check()
                .is_ok()
        );
        assert!(server("ws://example.com/mcp", &[]).check().is_err());
        assert!(server("https://example.com/mcp", &[]).check().is_err());
        assert!(
            server("wss://example.com/mcp", &[("Sec-WebSocket-Key", "x")])
                .check()
                .is_err()
        );
        // It is kept in the file as `websocket`.
        let text = serde_json::to_string(&server("wss://example.com/mcp", &[])).unwrap();
        assert!(text.contains(r#""kind":"websocket""#), "{text}");
        let back: McpConfig = serde_json::from_str(&text).unwrap();
        assert_eq!(back, server("wss://example.com/mcp", &[]));
    }

    #[test]
    fn a_tool_not_listed_is_on_and_asks() {
        let s: ServerConfig = serde_json::from_str(
            r#"{"name":"x","transport":{"kind":"stdio","program":"C:/x.exe"},"tools":{"t":{"allow":true}}}"#,
        )
        .unwrap();
        assert!(s.enabled);
        assert_eq!(s.call_secs, DEFAULT_CALL_SECS);
        assert_eq!(
            s.tool("other"),
            ToolSetting {
                enabled: true,
                allow: false
            }
        );
        assert_eq!(
            s.tool("t"),
            ToolSetting {
                enabled: true,
                allow: true
            }
        );
    }

    fn one(transport: Transport) -> McpConfig {
        McpConfig {
            servers: vec![ServerConfig {
                name: "s".into(),
                enabled: true,
                transport,
                tools: BTreeMap::new(),
                call_secs: DEFAULT_CALL_SECS,
                rule: ServerRule::Ask,
            }],
        }
    }

    fn full(rest: &str) -> String {
        if cfg!(windows) {
            format!("C:/{rest}")
        } else {
            format!("/{rest}")
        }
    }

    fn stdio(
        program: &str,
        args: Vec<String>,
        cwd: Option<&str>,
        env: &[(&str, &str)],
    ) -> McpConfig {
        one(Transport::Stdio {
            program: program.into(),
            args,
            cwd: cwd.map(str::to_owned),
            env: env
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
        })
    }

    #[test]
    fn a_configuration_past_a_limit_is_refused_with_the_reason() {
        let program = full("tools/server");
        let refused = |c: McpConfig, why: &str| {
            let e = c.check().unwrap_err();
            assert!(e.contains(why), "{e}");
        };
        assert!(
            stdio(&program, Vec::new(), Some(&full("tools")), &[("A", "1")])
                .check()
                .is_ok()
        );

        let mut many = stdio(&program, Vec::new(), None, &[]);
        many.servers = (0..=MAX_SERVERS)
            .map(|n| {
                let mut s = many.servers[0].clone();
                s.name = format!("s{n}");
                s
            })
            .collect();
        refused(many.clone(), "At most 16 servers");
        many.servers.pop();
        assert!(many.check().is_ok());

        let mut c = stdio(&program, Vec::new(), None, &[]);
        c.servers[0].name = "Not A Name".into();
        refused(c, "is not valid");
        for secs in [0, MAX_CALL_SECS + 1] {
            let mut c = stdio(&program, Vec::new(), None, &[]);
            c.servers[0].call_secs = secs;
            refused(c, "must be 1 to 3600 seconds");
        }
        // A bare program name would be looked up on PATH.
        refused(stdio("server", Vec::new(), None, &[]), "full path");
        refused(
            stdio(&program, vec![String::new(); 65], None, &[]),
            "arguments",
        );
        refused(
            stdio(&program, vec!["x".repeat(4_097)], None, &[]),
            "arguments",
        );
        refused(
            stdio(&program, Vec::new(), Some("tools"), &[]),
            "start folder",
        );
        for bad in [("", "v"), ("A=B", "v"), ("A\0", "v"), ("A", "v\0")] {
            refused(
                stdio(&program, Vec::new(), None, &[bad]),
                "environment variable",
            );
        }
        let headers: BTreeMap<String, String> = (0..33)
            .map(|n| (format!("x-{n}"), "v".to_owned()))
            .collect();
        refused(
            one(Transport::Http {
                url: "https://example.com/".into(),
                headers: headers.clone(),
            }),
            "too many headers",
        );
        refused(
            one(Transport::WebSocket {
                url: "wss://example.com/".into(),
                headers,
            }),
            "too many headers",
        );
        assert_eq!(
            [ServerRule::Allow, ServerRule::Ask, ServerRule::Block].map(ServerRule::as_str),
            ["allow", "ask", "block"]
        );
    }

    #[test]
    fn a_file_that_cannot_be_used_connects_nothing_says_why_and_stays() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(McpConfig::load(dir.path()), (McpConfig::default(), None));
        let file = dir.path().join(MCP_SERVERS_FILE);
        for bad in [
            "{ not json",
            r#"{"servers":[{"name":"s","transport":{"kind":"stdio","program":"relative"}}]}"#,
        ] {
            std::fs::write(&file, bad).unwrap();
            let (c, warning) = McpConfig::load(dir.path());
            assert!(c.servers.is_empty());
            let warning = warning.unwrap();
            assert!(
                warning.contains("are not valid") && warning.contains("none are connected"),
                "{warning}"
            );
            assert_eq!(std::fs::read_to_string(&file).unwrap(), bad);
        }
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir(&file).unwrap();
        let (c, warning) = McpConfig::load(dir.path());
        assert!(c.servers.is_empty());
        assert!(warning.unwrap().contains("could not be read"));
        // What stands at its place is put aside, whatever it is.
        McpConfig::default().save(dir.path()).unwrap();
        assert!(file.is_file() && dir.path().join("mcp-servers.damaged.json").is_dir());
        std::fs::create_dir(dir.path().join(format!("{MCP_SERVERS_FILE}.tmp"))).unwrap();
        let e = McpConfig::default().save(dir.path()).unwrap_err();
        assert!(e.contains("could not be saved"), "{e}");

        let other = tempfile::tempdir().unwrap();
        let kept = one(Transport::Http {
            url: "https://example.com/mcp".into(),
            headers: BTreeMap::new(),
        });
        kept.save(other.path()).unwrap();
        assert_eq!(McpConfig::load(other.path()), (kept, None));
    }

    #[test]
    fn a_damaged_list_of_servers_is_kept_when_a_new_one_is_saved() {
        let dir = tempfile::tempdir().unwrap();
        // One typing mistake in a file with a server and its token.
        let old = r#"{"servers":[{"name":"mine","transport":{"kind":"http","url":"https://example.com/mcp","headers":{"Authorization":"Bearer kept-token"}}},]}"#;
        std::fs::write(dir.path().join(MCP_SERVERS_FILE), old).unwrap();
        let (mut config, warning) = McpConfig::load(dir.path());
        assert!(warning.is_some());
        // The user adds a server in the app, which saves the whole list.
        config.servers.push(
            one(Transport::Http {
                url: "https://example.org/mcp".into(),
                headers: BTreeMap::new(),
            })
            .servers
            .remove(0),
        );
        config.save(dir.path()).unwrap();
        let kept = std::fs::read_dir(dir.path())
            .unwrap()
            .any(|e| std::fs::read_to_string(e.unwrap().path()).is_ok_and(|t| t == old));
        assert!(kept, "the old list is gone");
    }
}

#[cfg(test)]
mod rest_tests;
