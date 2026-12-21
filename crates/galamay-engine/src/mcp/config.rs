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

    /// Writes the file: a temporary file, then a rename.
    pub fn save(&self, dir: &Path) -> Result<(), String> {
        let path = dir.join(MCP_SERVERS_FILE);
        let tmp = dir.join(format!("{MCP_SERVERS_FILE}.tmp"));
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(&tmp, bytes)
            .and_then(|()| std::fs::rename(&tmp, &path))
            .map_err(|e| format!("the connected servers could not be saved ({e})"))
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
}
