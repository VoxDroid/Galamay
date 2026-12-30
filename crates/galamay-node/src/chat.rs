//! Planning the tools that hand work to another chat (`docs/protocol.md`,
//! section 13). The node checks the arguments, shows the text and writes the
//! journal row; whether a chat may ask, whom, and what is sent is the
//! engine's.

use galamay_protocol::wire::{ExternalPreview, MAX_EXTERNAL_ARGUMENTS_CHARS};
use serde_json::{Map, Value};

use crate::extras::{EXTRA_SERVER, map_of, shown_text, text_arg, uint_arg};
use crate::node::Inner;
use crate::policy::{Action, PlanResult, blocked, effect, rough_summary};
use crate::text::{quote, thousands};
use crate::types::{Effect, Kind, Planned, Request, Verdict};

/// Longest text of one question, in characters.
pub(crate) const CHAT_TEXT_MAX: usize = 6_000;
/// Longest name of a chat or a question, in characters.
const NAME_MAX: usize = 32;
/// The most `wait_secs` of `chat.answer`; the engine cuts it to the user's
/// longest wait.
const WAIT_MAX: u64 = 3_600;

fn name_arg(m: Option<&Map<String, Value>>, tool: &str, key: &str) -> Result<String, String> {
    let name = text_arg(m, tool, key, true)?.unwrap_or_default();
    if name.is_empty() || name.chars().count() > NAME_MAX {
        return Err(format!(
            "Argument `{key}` of {tool} must have 1 to {NAME_MAX} characters."
        ));
    }
    Ok(name)
}

impl Inner {
    pub(crate) fn plan_chat(&self, req: &Request) -> PlanResult {
        match self.plan_chat_call(req) {
            Ok(r) => r,
            Err(why) => blocked(req, Some(Kind::Read), rough_summary(req), why),
        }
    }

    fn plan_chat_call(&self, req: &Request) -> Result<PlanResult, String> {
        let read = |summary: String| PlanResult {
            planned: Planned {
                call_id: req.id.clone(),
                tool: req.tool.clone(),
                verdict: Verdict::Allowed,
                reason: String::new(),
                kind: Some(Kind::Read),
                reversible: false,
                summary,
                effects: vec![effect("read", None, None)],
                contents: None,
                tainted: false,
                moves_folder: false,
                always_asks: false,
                critical: false,
                auto_allow: false,
                auto_run: None,
                run: None,
                content: None,
                command: None,
                external: None,
            },
            action: Some(Action::Extra {
                tool: req.tool.clone(),
                arguments: Value::Object(Map::new()),
                note: String::new(),
            }),
        };
        match req.tool.as_str() {
            "chat.list" => {
                map_of(req, &[])?;
                Ok(read("List the chats that take work".into()))
            }
            "chat.answer" => {
                let m = map_of(req, &["id", "wait_secs"])?;
                let id = name_arg(m, &req.tool, "id")?;
                uint_arg(m, &req.tool, "wait_secs", 0, 0, WAIT_MAX)?;
                Ok(read(format!(
                    "Read the answer to question {}",
                    quote(&id, NAME_MAX)
                )))
            }
            "chat.ask" => {
                let m = map_of(req, &["to", "text"])?;
                let to = name_arg(m, &req.tool, "to")?;
                let text = text_arg(m, &req.tool, "text", true)?.unwrap_or_default();
                let chars = text.chars().count();
                if text.trim().is_empty() || chars > CHAT_TEXT_MAX {
                    return Err(format!(
                        "Argument `text` of chat.ask must have 1 to {} characters.",
                        thousands(CHAT_TEXT_MAX as u64)
                    ));
                }
                let (shown, _) = shown_text(&text, CHAT_TEXT_MAX);
                if shown.chars().count() > MAX_EXTERNAL_ARGUMENTS_CHARS {
                    return Err(
                        "The text holds too many characters that cannot be shown to the user as they are."
                            .into(),
                    );
                }
                Ok(PlanResult {
                    planned: Planned {
                        call_id: req.id.clone(),
                        tool: req.tool.clone(),
                        verdict: Verdict::NeedsApproval,
                        reason: "This sends the text to the AI in another chat, on that chat's site. Galamay cannot take it back. It asks in every approval mode but Bypass and cannot be allowed for a task.".into(),
                        kind: Some(Kind::External),
                        reversible: false,
                        summary: format!(
                            "Ask {}: {} characters",
                            quote(&to, NAME_MAX),
                            thousands(chars as u64)
                        ),
                        effects: vec![Effect {
                            op: "call".into(),
                            from: Some(format!("{EXTRA_SERVER}/{}", req.tool)),
                            to: None,
                        }],
                        contents: None,
                        tainted: false,
                        moves_folder: false,
                        always_asks: true,
                        critical: false,
                        auto_allow: false,
                        auto_run: None,
                        run: None,
                        content: None,
                        command: None,
                        external: Some(ExternalPreview {
                            server: EXTRA_SERVER.to_owned(),
                            tool: req.tool.clone(),
                            arguments: shown,
                            complete: true,
                            read_only: false,
                            destructive: false,
                        }),
                    },
                    action: Some(Action::Extra {
                        tool: req.tool.clone(),
                        arguments: Value::Object(Map::new()),
                        note: format!("to {}", quote(&to, NAME_MAX)),
                    }),
                })
            }
            _ => Err(format!(
                "There is no tool named `{}`.",
                quote(&req.tool, 64)
            )),
        }
    }
}
