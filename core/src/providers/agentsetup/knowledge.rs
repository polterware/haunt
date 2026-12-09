//! What Haunt gives each coding agent: the knowledge switches per agent, the
//! hook event each agent's CLI offers for them, and the report of both.
//!
//! A switch is on for an agent when the agent has its own value, else when the
//! global one is on (a switch with no value is on). Claude Code gets its hooks
//! from the embedded plugin; every other agent gets them in its own hook file.

use std::collections::HashMap;
use std::path::Path;

use super::hooks::HOOKS;
use super::setup::{
    CURRENT, HOOK_AGENTS, MISSING, OUTDATED, SessionHook, SetupReport, agent_hook_for, set_hook,
};
use super::{Error, Result};

/// The hook event of one agent that carries one switch: the event name in the
/// agent's hook file, its tool matcher, and the `polterware hook` subcommand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EventSpec {
    pub event: &'static str,
    pub matcher: Option<&'static str>,
    pub sub: &'static str,
}

const fn ev(event: &'static str, matcher: Option<&'static str>, sub: &'static str) -> EventSpec {
    EventSpec {
        event,
        matcher,
        sub,
    }
}

/// The agent's hook event for `switch`, or `None` when its CLI has none. The
/// `status` switch is the SessionStart hook, which every agent has. Claude
/// Code's other switches come from the plugin's `hooks.json`, not from here.
pub fn event(agent: &str, switch: &str) -> Option<EventSpec> {
    let camel = matches!(agent, "cursor" | "copilot");
    match switch {
        "status" if HOOK_AGENTS.contains(&agent) => Some(ev(
            if camel {
                "sessionStart"
            } else {
                "SessionStart"
            },
            None,
            "",
        )),
        "guard"
            if matches!(
                agent,
                "claude" | "codex" | "gemini" | "qwen" | "copilot" | "grok"
            ) =>
        {
            Some(ev(
                if agent == "copilot" {
                    "preToolUse"
                } else if agent == "gemini" {
                    "BeforeTool"
                } else {
                    "PreToolUse"
                },
                None,
                "guard",
            ))
        }
        "stop" => match agent {
            "codex" | "qwen" | "grok" => Some(ev("Stop", None, "stop")),
            "gemini" => Some(ev("AfterAgent", None, "stop")),
            _ => None,
        },
        "lint" => match agent {
            "codex" => Some(ev("PostToolUse", Some("apply_patch|Edit|Write"), "lint")),
            "cursor" => Some(ev("afterFileEdit", None, "lint")),
            "gemini" => Some(ev("AfterTool", Some("write_file|replace"), "lint")),
            "qwen" => Some(ev("PostToolUse", Some("write_file|edit"), "lint")),
            "grok" => Some(ev(
                "PostToolUse",
                Some("Edit|Write|MultiEdit|edit_file|write_file"),
                "lint",
            )),
            _ => None,
        },
        "context" => match agent {
            "codex" => Some(ev("PostToolUse", Some("apply_patch|Edit|Write"), "context")),
            "cursor" => Some(ev("postToolUse", Some("Read|Write"), "context")),
            "gemini" => Some(ev(
                "AfterTool",
                Some("read_file|read_many_files|write_file|replace"),
                "context",
            )),
            "qwen" => Some(ev(
                "PostToolUse",
                Some("read_file|write_file|edit"),
                "context",
            )),
            "grok" => Some(ev(
                "PostToolUse",
                Some("Read|Edit|Write|MultiEdit|read_file|edit_file|write_file"),
                "context",
            )),
            _ => None,
        },
        "session" => match agent {
            "cursor" | "copilot" => Some(ev("sessionEnd", None, "session-end")),
            "gemini" | "qwen" | "grok" => Some(ev("SessionEnd", None, "session-end")),
            _ => None,
        },
        _ => None,
    }
}

/// Reports whether `agent` can carry `switch`: its CLI has the event, or it is
/// Claude Code, whose plugin carries all of them.
pub fn supported(agent: &str, switch: &str) -> bool {
    agent == "claude" && HOOKS.iter().any(|h| h.name == switch) || event(agent, switch).is_some()
}

/// The event name `agent`'s hook output carries for `switch`.
pub fn output_event(agent: &str, switch: &str) -> &'static str {
    event(agent, switch).map_or_else(
        || match switch {
            "stop" => "Stop",
            "status" => "SessionStart",
            _ => "PostToolUse",
        },
        |e| e.event,
    )
}

/// The switch values: the global ones and each agent's own.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Policy {
    global: HashMap<String, bool>,
    agents: HashMap<(String, String), bool>,
}

impl Policy {
    pub fn new(global: HashMap<String, bool>, agents: HashMap<(String, String), bool>) -> Self {
        Self { global, agents }
    }

    /// The agent's own value, else the global one, else on. An empty agent is
    /// Claude Code.
    pub fn enabled(&self, agent: &str, switch: &str) -> bool {
        let agent = match agent.trim() {
            "" => "claude",
            agent => agent,
        };
        self.agents
            .get(&(agent.to_string(), switch.to_string()))
            .or_else(|| self.global.get(switch))
            .copied()
            .unwrap_or(true)
    }
}

/// One knowledge switch for one agent.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SwitchState {
    pub name: String,
    pub label: String,
    pub supported: bool,
    pub on: bool,
    pub installed: bool,
}

/// What Haunt gives one agent.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AgentKnowledge {
    pub agent: String,
    pub present: bool,
    pub skill_state: String,
    pub mcp_state: String,
    pub session_hook: Option<SessionHook>,
    pub switches: Vec<SwitchState>,
}

/// The MCP client state of an agent without a client Haunt can set up.
pub const MCP_UNSUPPORTED: &str = "unsupported";

/// Reads each hook agent's knowledge from `setup`, the report just read. The
/// MCP state is filled by the caller, which owns the MCP clients.
pub fn read(home: &Path, setup: &SetupReport, policy: &Policy) -> Vec<AgentKnowledge> {
    HOOK_AGENTS
        .iter()
        .map(|&agent| {
            let skill_state = setup
                .skills
                .iter()
                .filter(|s| s.agents.iter().any(|a| a == agent))
                .find(|s| s.state != MISSING)
                .map_or(MISSING, |s| s.state.as_str());
            let session_hook = setup.hooks.iter().find(|h| h.agent == agent).cloned();
            let plugin_hooks = agent == "claude"
                && (setup.plugin.state == CURRENT || setup.plugin.state == OUTDATED);
            let switches = HOOKS
                .iter()
                .map(|hook| {
                    let status = hook.name == "status";
                    let installed = plugin_hooks
                        || if status {
                            session_hook.as_ref().is_some_and(|h| !h.command.is_empty())
                        } else {
                            agent_hook_for(home, agent, hook.name)
                                .is_some_and(|h| !h.registered().is_empty())
                        };
                    SwitchState {
                        name: hook.name.to_string(),
                        label: hook.label.to_string(),
                        supported: supported(agent, hook.name),
                        on: policy.enabled(agent, hook.name),
                        installed,
                    }
                })
                .collect();
            AgentKnowledge {
                agent: agent.to_string(),
                present: setup.agents.iter().any(|a| a == agent),
                skill_state: skill_state.to_string(),
                mcp_state: MCP_UNSUPPORTED.to_string(),
                session_hook,
                switches,
            }
        })
        .collect()
}

/// Installs or removes `agent`'s hook for `switch` in its own hook file. The
/// value itself is stored by the caller. Claude Code's hooks are the plugin's,
/// so its switches change no file.
pub fn apply(
    home: &Path,
    binary: &str,
    state_dir: &Path,
    agent: &str,
    switch: &str,
    on: bool,
) -> Result<()> {
    if !HOOK_AGENTS.contains(&agent) {
        return Err(Error(format!(
            "unknown agent {agent:?}: use one of {}",
            HOOK_AGENTS.join(", ")
        )));
    }
    if !HOOKS.iter().any(|h| h.name == switch) {
        return Err(Error(format!("unknown hook {switch:?}")));
    }
    if !supported(agent, switch) {
        return Err(Error(format!("{agent} has no {switch} hook")));
    }
    if switch == "status" {
        return set_hook(home, binary, state_dir, agent, on);
    }
    let Some(hook) = agent_hook_for(home, agent, switch) else {
        return Ok(());
    };
    if on {
        hook.install(binary)
    } else {
        hook.uninstall()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_switch_follows_the_global_value_until_the_agent_sets_its_own() {
        let global = HashMap::from([("stop".to_string(), false), ("lint".to_string(), true)]);
        let agents = HashMap::from([
            (("codex".to_string(), "stop".to_string()), true),
            (("gemini".to_string(), "lint".to_string()), false),
        ]);
        let policy = Policy::new(global, agents);
        assert!(
            policy.enabled("codex", "stop"),
            "the agent's own value wins"
        );
        assert!(
            !policy.enabled("gemini", "stop"),
            "no entry: the global value"
        );
        assert!(!policy.enabled("claude", "stop"));
        assert!(!policy.enabled("", "stop"), "an empty agent is Claude Code");
        assert!(!policy.enabled("gemini", "lint"));
        assert!(policy.enabled("codex", "lint"));
        assert!(policy.enabled("codex", "context"), "no value at all is on");
    }

    #[test]
    fn every_agent_has_a_session_start_and_claude_supports_all_switches() {
        for agent in HOOK_AGENTS {
            assert!(
                event(agent, "status").is_some(),
                "{agent} has no SessionStart"
            );
        }
        for hook in HOOKS.iter() {
            assert!(supported("claude", hook.name));
        }
        assert!(
            event("claude", "stop").is_none(),
            "the plugin carries Claude's"
        );
        assert!(!supported("nope", "status"));
        assert!(!supported("codex", "session"), "Codex has no SessionEnd");
        assert!(
            !supported("cursor", "stop"),
            "Cursor's stop only re-prompts"
        );
    }

    #[test]
    fn apply_refuses_what_an_agent_cannot_carry() {
        let home = tempfile::tempdir().expect("temp home");
        let state = home.path().join("state");
        for (agent, switch) in [
            ("nope", "stop"),
            ("codex", "nope"),
            ("codex", "session"),
            ("copilot", "context"),
        ] {
            assert!(
                apply(home.path(), "/bin/polterware", &state, agent, switch, true).is_err(),
                "{agent} {switch}"
            );
        }
    }
}
