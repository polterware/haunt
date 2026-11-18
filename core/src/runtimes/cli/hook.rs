//! The `hook` command.
use super::{
    core::{dial, resolve_project_in},
    flags::{FlagError, FlagSet},
    output::{CliError, CliResult},
};
use crate::local_v1;
use crate::platform::coreclient::{CALL_TIMEOUT, Clients};
use crate::providers::agentsetup;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::io::Read;
const USAGE: &str = "usage: polterware hook [--agent name] | session-start [--label name] | session-end | lint | context | status [--agent name] | stop";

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

#[derive(Default, Deserialize)]
struct Input {
    #[serde(rename = "session_id")]
    session_id: String,
    cwd: String,
    #[serde(default)]
    tool_input: ToolInput,
}
#[derive(Default, Deserialize)]
struct ToolInput {
    file_path: String,
}
fn p(e: FlagError) -> CliError {
    CliError::message(e.message())
}
pub fn run_hook(db: &str, args: &[String]) -> CliResult {
    let (sub, rest) = if args.is_empty() || args[0].starts_with('-') {
        ("status", args)
    } else {
        (args[0].as_str(), &args[1..])
    };
    let mut body = String::new();
    std::io::stdin().read_to_string(&mut body)?;
    let input: Input = if body.trim().is_empty() {
        Input::default()
    } else {
        serde_json::from_str(&body)
            .map_err(|e| CliError::message(format!("hook input is not JSON: {e}")))?
    };
    match sub {
        "session-start" => {
            let mut f = FlagSet::new("hook session-start");
            f.string_flag("label", "claude-code", "AgentRun label for the session");
            f.parse(rest).map_err(p)?;
            if let Ok(c) = dial(db)
                && !switch_enabled(&c, "session")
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
            if !switch_enabled(&c, "session") {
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
            if input.tool_input.file_path.is_empty() {
                return Ok(());
            }
            let c = dial(db)?;
            if !switch_enabled(&c, "context") {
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
                    file: input.tool_input.file_path,
                },
                CALL_TIMEOUT,
            )?;
            if !r.text.trim().is_empty() {
                emit("PostToolUse", &r.text)
            }
            Ok(())
        }
        "status" | "stop" => {
            let mut agent = String::new();
            if sub == "status" {
                let mut f = FlagSet::new("hook status");
                f.string_flag("agent", "", "agent running the hook");
                f.parse(rest).map_err(p)?;
                agent = f.string_value("agent").to_string();
            }
            let c = dial(db)?;
            if !switch_enabled(&c, sub) {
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
                    emit_session_start(&agent, &r.text);
                } else if sub == "stop" {
                    emit(
                        "Stop",
                        "Write a handoff before ending: polterware handoff --note \"Goal: … Done: … In progress: … Next: … Touched: …\"",
                    )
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

fn switch_enabled(c: &Clients, name: &str) -> bool {
    let switch = agentsetup::switch_for(name);
    let Ok(r) = c.unary::<_, local_v1::ListHookSwitchesResponse>(
        "/polterware.local.v1.AgentRunService/ListHookSwitches",
        &local_v1::ListHookSwitchesRequest {},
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
    match agent {
        "cursor" => {
            let mut body = Map::new();
            body.insert("additional_context".into(), Value::String(text.into()));
            println!("{}", Value::Object(body));
        }
        "copilot" => {
            let mut body = Map::new();
            body.insert("additionalContext".into(), Value::String(text.into()));
            println!("{}", Value::Object(body));
        }
        "codex" => {
            print!("{text}");
            if !text.ends_with('\n') {
                println!();
            }
        }
        _ => emit("SessionStart", text),
    }
}

fn emit(event: &str, text: &str) {
    println!("{}", encode_hook_output(event, text));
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
}
