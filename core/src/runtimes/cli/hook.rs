//! The `hook` command.
use super::{
    core::{dial, resolve_project_in},
    flags::{FlagError, FlagSet},
    output::{CliError, CliResult},
};
use crate::local_v1;
use crate::platform::coreclient::{CALL_TIMEOUT, Clients};
use crate::providers::agentsetup;
use serde::Serialize;
use serde_json::{Map, Value};
use std::io::Read;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct HookSpecificOutput<'a> {
    additional_context: &'a str,
    hook_event_name: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct HookOutput<'a> {
    hook_specific_output: HookSpecificOutput<'a>,
}

/// What a hook needs from the JSON an agent sends on stdin; every agent names
/// the same things its own way.
#[derive(Debug, Default, PartialEq, Eq)]
struct Input {
    session_id: String,
    cwd: String,
    /// The file the tool call touched, when it names one.
    file_path: String,
    /// The agent is already continuing because a Stop hook asked it to.
    stop_active: bool,
}

fn p(e: FlagError) -> CliError {
    CliError::message(e.message())
}

/// Splits `--agent <name>` (or `--agent=<name>`) off `args`; every hook takes it.
fn take_agent(args: &[String]) -> (String, Vec<String>) {
    let mut agent = String::new();
    let mut rest = Vec::new();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        if arg == "--agent" || arg == "-agent" {
            agent = it.next().cloned().unwrap_or_default();
        } else if let Some(value) = arg
            .strip_prefix("--agent=")
            .or_else(|| arg.strip_prefix("-agent="))
        {
            agent = value.to_string();
        } else {
            rest.push(arg.clone());
        }
    }
    (agent, rest)
}

fn first_str<'a>(object: &'a Map<String, Value>, keys: &[&str]) -> Option<&'a str> {
    keys.iter()
        .find_map(|k| object.get(*k).and_then(Value::as_str))
        .filter(|s| !s.is_empty())
}

/// The file path in a tool call: Claude Code, Gemini, Qwen, Grok, and Cursor
/// send `tool_input.file_path` (Gemini's read tool, `absolute_path`), Copilot a
/// JSON string `toolArgs.path`, Cursor's edit hook a top-level `file_path`, and
/// Codex's `apply_patch` the patch text, whose first file header names it.
fn tool_file(root: &Map<String, Value>) -> String {
    const KEYS: [&str; 5] = ["file_path", "absolute_path", "path", "filePath", "file"];
    let args = match root.get("tool_input").or_else(|| root.get("toolArgs")) {
        Some(Value::String(s)) => serde_json::from_str::<Value>(s).ok(),
        Some(other) => Some(other.clone()),
        None => None,
    };
    if let Some(Value::Object(args)) = &args {
        if let Some(path) = first_str(args, &KEYS) {
            return path.to_string();
        }
        if let Some(patch) = first_str(args, &["command", "input", "patch"]) {
            return patch
                .lines()
                .find_map(|line| {
                    line.strip_prefix("*** Update File: ")
                        .or_else(|| line.strip_prefix("*** Add File: "))
                })
                .unwrap_or("")
                .trim()
                .to_string();
        }
    }
    first_str(root, &KEYS).unwrap_or("").to_string()
}

fn parse_input(body: &str) -> Result<Input, CliError> {
    if body.trim().is_empty() {
        return Ok(Input::default());
    }
    let value: Value = serde_json::from_str(body)
        .map_err(|e| CliError::message(format!("hook input is not JSON: {e}")))?;
    let Some(root) = value.as_object() else {
        return Ok(Input::default());
    };
    let cwd = first_str(root, &["cwd", "workingDirectory"])
        .or_else(|| {
            root.get("workspace_roots")
                .and_then(Value::as_array)
                .and_then(|roots| roots.first())
                .and_then(Value::as_str)
        })
        .unwrap_or("")
        .to_string();
    let mut file_path = tool_file(root);
    if !file_path.is_empty() && !file_path.starts_with('/') && !cwd.is_empty() {
        file_path = format!("{}/{file_path}", cwd.trim_end_matches('/'));
    }
    Ok(Input {
        session_id: first_str(root, &["session_id", "sessionId", "conversation_id"])
            .unwrap_or("")
            .to_string(),
        cwd,
        file_path,
        stop_active: root
            .get("stop_hook_active")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    })
}

pub fn run_hook(db: &str, args: &[String]) -> CliResult {
    let (agent, args) = take_agent(args);
    let agent = if agent.is_empty() { "claude" } else { &agent };
    let (sub, rest) = if args.is_empty() || args[0].starts_with('-') {
        ("status", &args[..])
    } else {
        (args[0].as_str(), &args[1..])
    };
    let mut body = String::new();
    std::io::stdin().read_to_string(&mut body)?;
    let input = parse_input(&body)?;
    match sub {
        "session-start" => {
            let mut f = FlagSet::new("hook session-start");
            f.string_flag("label", "claude-code", "AgentRun label for the session");
            f.parse(rest).map_err(p)?;
            if let Ok(c) = dial(db)
                && !switch_enabled(&c, "session", agent)
            {
                return Ok(());
            }
            let path = std::env::var("CLAUDE_ENV_FILE").unwrap_or_default();
            if !path.is_empty() && !input.session_id.is_empty() {
                use std::io::Write;
                let mut file = std::fs::OpenOptions::new()
                    .append(true)
                    .create(true)
                    .open(path)?;
                writeln!(
                    file,
                    "export POLTERWARE_SESSION={}\nexport POLTERWARE_AGENT_LABEL={}",
                    shell_quote(&input.session_id),
                    shell_quote(f.string_value("label"))
                )?;
            }
            Ok(())
        }
        "session-end" => {
            if input.session_id.is_empty() {
                return Ok(());
            }
            let c = dial(db)?;
            if !switch_enabled(&c, "session", agent) {
                return Ok(());
            }
            let _: local_v1::EndSessionResponse = c.unary(
                "/polterware.local.v1.WorkService/EndSession",
                &local_v1::EndSessionRequest {
                    session_id: input.session_id,
                },
                CALL_TIMEOUT,
            )?;
            Ok(())
        }
        "context" => {
            if input.file_path.is_empty() {
                return Ok(());
            }
            let c = dial(db)?;
            if !switch_enabled(&c, "context", agent) {
                return Ok(());
            }
            let dir = if input.cwd.is_empty() {
                std::env::current_dir()?.to_string_lossy().to_string()
            } else {
                input.cwd
            };
            let Some(project) = resolve_project_in(&c, "", &dir)? else {
                return Ok(());
            };
            let r: local_v1::FileContextResponse = c.unary(
                "/polterware.local.v1.WorkService/FileContext",
                &local_v1::FileContextRequest {
                    project_id: project.id,
                    session_id: input.session_id,
                    file: input.file_path,
                },
                CALL_TIMEOUT,
            )?;
            if !r.text.trim().is_empty() {
                emit_context(agent, &r.text)
            }
            Ok(())
        }
        "status" | "stop" => {
            if sub == "stop" && input.stop_active {
                return Ok(());
            }
            FlagSet::new("hook status").parse(rest).map_err(p)?;
            let c = dial(db)?;
            if !switch_enabled(&c, sub, agent) {
                return Ok(());
            }
            let dir = if input.cwd.is_empty() {
                std::env::current_dir()?.to_string_lossy().to_string()
            } else {
                input.cwd
            };
            if let Some(project) = resolve_project_in(&c, "", &dir)? {
                let r: local_v1::QueryPolterResponse = c.unary(
                    "/polterware.local.v1.WorkService/QueryPolter",
                    &local_v1::QueryPolterRequest {
                        project_id: project.id,
                        query: "status".into(),
                        ..Default::default()
                    },
                    CALL_TIMEOUT,
                )?;
                if sub == "status" && !r.text.trim().is_empty() {
                    emit_session_start(agent, &r.text);
                } else if sub == "stop" {
                    emit_stop(agent, STOP_REMINDER)
                }
            }
            Ok(())
        }
        "lint" => Ok(()),
        _ => Err(CliError::message(format!(
            "unknown hook {sub:?}: use session-start, session-end, lint, context, status, or stop"
        ))),
    }
}

const STOP_REMINDER: &str = "Write a handoff before ending: polterware handoff --note \"Goal: … Done: … In progress: … Next: … Touched: …\"";

/// Whether `name` is on for `agent`: the agent's own switch, else the global one.
/// A core that cannot be asked leaves it on.
fn switch_enabled(c: &Clients, name: &str, agent: &str) -> bool {
    let switch = agentsetup::switch_for(name);
    let Ok(r) = c.unary::<_, local_v1::ListHookSwitchesResponse>(
        "/polterware.local.v1.AgentRunService/ListHookSwitches",
        &local_v1::ListHookSwitchesRequest {
            agent: agent.to_string(),
        },
        CALL_TIMEOUT,
    ) else {
        return true;
    };
    r.hooks
        .iter()
        .find(|h| h.name == switch)
        .map(|h| h.enabled)
        .unwrap_or(true)
}

fn emit_session_start(agent: &str, text: &str) {
    print!("{}", encode_session_start(agent, text));
}

/// What a SessionStart hook prints, newline included.
fn encode_session_start(agent: &str, text: &str) -> String {
    match agent {
        "cursor" => single_field("additional_context", text) + "\n",
        "copilot" => single_field("additionalContext", text) + "\n",
        "codex" => {
            if text.ends_with('\n') {
                text.to_string()
            } else {
                format!("{text}\n")
            }
        }
        _ => encode_hook_output("SessionStart", text) + "\n",
    }
}

/// The file context a read or edit adds, in the agent's own output shape.
fn emit_context(agent: &str, text: &str) {
    println!("{}", encode_context(agent, text));
}

fn encode_context(agent: &str, text: &str) -> String {
    match agent {
        "cursor" => single_field("additional_context", text),
        _ => encode_hook_output(agentsetup::output_event(agent, "context"), text),
    }
}

/// The reminder at a stop. Claude Code gets it as context; the other agents'
/// Stop hooks only reach the model by asking it to continue, once (`stop_active`
/// keeps it from asking again).
fn emit_stop(agent: &str, text: &str) {
    println!("{}", encode_stop(agent, text));
}

fn encode_stop(agent: &str, text: &str) -> String {
    let mut body = Map::new();
    match agent {
        "claude" => return encode_hook_output("Stop", text),
        "gemini" => {
            body.insert("decision".into(), Value::String("deny".into()));
        }
        _ => {
            body.insert("decision".into(), Value::String("block".into()));
        }
    }
    body.insert("reason".into(), Value::String(text.into()));
    Value::Object(body).to_string()
}

fn single_field(key: &str, text: &str) -> String {
    let mut body = Map::new();
    body.insert(key.into(), Value::String(text.into()));
    Value::Object(body).to_string()
}

fn encode_hook_output(event: &str, text: &str) -> String {
    let payload = HookOutput {
        hook_specific_output: HookSpecificOutput {
            additional_context: text,
            hook_event_name: event,
        },
    };
    serde_json::to_string(&payload).unwrap_or_default()
}
fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hook_output_preserves_go_json_field_order() {
        assert_eq!(
            encode_hook_output("SessionStart", "context\n"),
            r#"{"hookSpecificOutput":{"additionalContext":"context\n","hookEventName":"SessionStart"}}"#
        );
    }

    #[test]
    fn agent_flag_comes_off_in_any_position() {
        let args = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            take_agent(&args(&["stop", "--agent", "codex"])),
            ("codex".to_string(), args(&["stop"]))
        );
        assert_eq!(
            take_agent(&args(&["--agent=gemini", "context"])),
            ("gemini".to_string(), args(&["context"]))
        );
        assert_eq!(take_agent(&args(&["lint"])), (String::new(), args(&["lint"])));
    }

    #[test]
    fn each_agent_names_the_tool_file_its_own_way() {
        let file = |body: &str| parse_input(body).expect("input").file_path;
        assert_eq!(
            file(r#"{"cwd":"/w","tool_input":{"file_path":"/w/a.rs"}}"#),
            "/w/a.rs"
        );
        assert_eq!(
            file(r#"{"cwd":"/w","tool_input":{"absolute_path":"/w/b.rs"}}"#),
            "/w/b.rs"
        );
        assert_eq!(
            file(r#"{"cwd":"/w","toolName":"edit","toolArgs":"{\"path\":\"src/c.rs\"}"}"#),
            "/w/src/c.rs",
            "Copilot sends a JSON string, relative to its cwd"
        );
        assert_eq!(
            file(r#"{"workspace_roots":["/w"],"file_path":"/w/d.rs"}"#),
            "/w/d.rs"
        );
        assert_eq!(
            file(
                r#"{"cwd":"/w","tool_name":"apply_patch","tool_input":{"command":"*** Begin Patch\n*** Update File: src/e.rs\n@@\n-a\n+b\n*** End Patch"}}"#
            ),
            "/w/src/e.rs"
        );
        assert_eq!(file(r#"{"tool_input":{"command":"ls"}}"#), "");
        assert_eq!(file(""), "");
        assert!(parse_input("nope").is_err());
        let input = parse_input(
            r#"{"conversationId":"x","sessionId":"s1","workspace_roots":["/w"],"stop_hook_active":true}"#,
        )
        .expect("input");
        assert_eq!(
            input,
            Input {
                session_id: "s1".into(),
                cwd: "/w".into(),
                file_path: String::new(),
                stop_active: true,
            }
        );
    }

    #[test]
    fn each_agent_gets_the_output_shape_it_reads() {
        assert_eq!(
            encode_context("claude", "c"),
            r#"{"hookSpecificOutput":{"additionalContext":"c","hookEventName":"PostToolUse"}}"#
        );
        assert_eq!(
            encode_context("gemini", "c"),
            r#"{"hookSpecificOutput":{"additionalContext":"c","hookEventName":"AfterTool"}}"#
        );
        assert_eq!(encode_context("cursor", "c"), r#"{"additional_context":"c"}"#);
        assert_eq!(
            encode_stop("claude", "r"),
            r#"{"hookSpecificOutput":{"additionalContext":"r","hookEventName":"Stop"}}"#
        );
        assert_eq!(
            encode_stop("codex", "r"),
            r#"{"decision":"block","reason":"r"}"#
        );
        assert_eq!(
            encode_stop("gemini", "r"),
            r#"{"decision":"deny","reason":"r"}"#
        );
        assert_eq!(encode_session_start("codex", "t"), "t\n");
        assert_eq!(
            encode_session_start("copilot", "t"),
            "{\"additionalContext\":\"t\"}\n"
        );
    }
}
