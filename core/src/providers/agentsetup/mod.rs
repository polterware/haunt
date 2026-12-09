//! Installing the coding agent tooling: MCP, hooks, the skill, and setup.
//!
//! Installs Polterware into agents: the embedded Claude Code plugin (through
//! the `claude` CLI, never by editing Claude Code's files) and the skill file
//! for Codex and other agents. The plugin version is the binary's.

mod cache;
mod claude;
mod codex;
mod command;
mod hooks;
mod knowledge;
mod mcp;
mod plugin;
pub mod setup;

pub use claude::{
    PluginState, Report, doctor, install_claude, set_claude_enabled, uninstall_claude,
};
pub use codex::{AgentsState, inspect_agents, install_agents, skill_dir, uninstall_agents};
pub(crate) use command::home_dir;
pub use hooks::{HOOKS, Hook, switch_for, valid_hook};
pub use knowledge::{
    AgentKnowledge, EventSpec, MCP_UNSUPPORTED, Policy, SwitchState, apply as apply_knowledge,
    event as knowledge_event, output_event, read as read_knowledge,
    supported as knowledge_supported,
};
pub use mcp::{
    MCP_SERVER_NAME, McpClient, McpStatus, configure_mcp, find_mcp_client, mcp_args, mcp_clients,
    probe_mcp_states, status_cached,
};
pub use plugin::{
    MARKETPLACE_NAME, PLUGIN_ID, PLUGIN_NAME, embedded_version, marketplace_dir, skill_file,
    stale_notices, write_marketplace,
};
pub use setup::{
    AGENT_FLAG, CURRENT, ClaudePlugin, Cli, DEFAULT_TIMEOUT, DISABLED, Folder, HOOK_AGENTS,
    HOOK_SUFFIX, LINKED, MISSING, NO_CLAUDE, NOT_INSTALLED, OTHER, OUTDATED, SESSION_START,
    SHARED_READERS, SKILL_NAME, SessionHook, SetupReport, Skill, agent_hook, agent_hook_command,
    agent_hook_for, agent_sub_command, claude_settings_path, claude_skill_dir, cli_path,
    command_binary, enabled_path, folders, hook_command, install_plugin, install_skill,
    install_skill_dir, is_hook_command, is_session_hook_enabled, is_skill_installed, link_cli,
    present_agents, read as read_setup, remove_plugin, remove_skill, remove_skill_dir,
    resolve_skill, set_hook, set_session_hook_enabled,
};

/// A setup failure, printed as the message it carries.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct Error(pub String);

/// Forgets the cached setup probes: a setup action changed the machine.
pub fn forget_probes() {
    claude::forget_doctor();
    mcp::forget_statuses();
}

pub(crate) type Result<T> = std::result::Result<T, Error>;

#[cfg(test)]
pub(crate) mod test_support;
