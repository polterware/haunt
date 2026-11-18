//! The AgentSetupService handlers: the hook switches, the setup report, and
//! applying setup actions (`link_cli`, `install_skill`, `remove_skill`,
//! `install_plugin`, `remove_plugin`, `hook_on`, `hook_off`).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::compositions::wedge;
use crate::local_v1;
use crate::providers::agentsetup;
use crate::providers::sqlite;

use super::connect::{ConnectError, ConnectRequest, Route};
use super::server::{Core, internal, invalid};

pub fn routes() -> Vec<Route> {
    vec![
        Route::unary(
            "/polterware.local.v1.AgentRunService/GetAgentSetup",
            get_agent_setup,
        ),
        Route::unary(
            "/polterware.local.v1.AgentRunService/ApplyAgentSetup",
            apply_agent_setup,
        ),
        Route::unary(
            "/polterware.local.v1.AgentRunService/ListHookSwitches",
            list_hook_switches,
        ),
        Route::unary(
            "/polterware.local.v1.AgentRunService/SetHookSwitch",
            set_hook_switch,
        ),
    ]
}

fn hook_switches(core: &Core) -> sqlite::Result<Vec<local_v1::HookSwitch>> {
    let stored = core.store().hook_switches()?;
    Ok(agentsetup::HOOKS
        .iter()
        .map(|hook| local_v1::HookSwitch {
            name: hook.name.to_string(),
            label: hook.label.to_string(),
            note: hook.note.to_string(),
            enabled: stored.get(hook.name).copied().unwrap_or(true),
        })
        .collect())
}

fn setup_paths() -> Result<(PathBuf, String), ConnectError> {
    let home = PathBuf::from(agentsetup::home_dir().map_err(internal)?);
    let binary = agentsetup::command_binary()
        .map_err(internal)?
        .to_string_lossy()
        .into_owned();
    Ok((home, binary))
}

fn build_setup(core: &Core, project_id: &str) -> Result<local_v1::AgentSetup, ConnectError> {
    let hooks = hook_switches(core).map_err(internal)?;
    let (home, binary) = setup_paths()?;
    let db_dir = core.db_dir();
    let setup = agentsetup::read_setup(&home, &binary, Path::new(&db_dir));
    let mut root = String::new();
    if !project_id.is_empty() {
        root = wedge::first_checkout(&core.store(), project_id);
    }
    let agents = agentsetup::inspect_agents(&root);
    Ok(local_v1::AgentSetup {
        hooks,
        polterware_path: setup.doctor.polterware_path,
        claude_path: setup.doctor.claude_path,
        plugin_installed: setup.doctor.plugin.installed,
        plugin_enabled: setup.doctor.plugin.enabled,
        plugin_version: setup.doctor.plugin.version,
        embedded_version: setup.doctor.embedded_ver,
        marketplace_dir: setup.doctor.marketplace,
        problem: setup.doctor.problem,
        skill_path: agents.skill_path,
        skill_ready: agents.skill_ready,
        agents_line_ready: agents.line_ready,
        cli: Some(local_v1::CliInstall {
            path: setup.cli.path,
            state: setup.cli.state,
            target: setup.cli.target,
            binary: setup.cli.binary,
        }),
        skills: setup
            .skills
            .into_iter()
            .map(|s| local_v1::SkillFolder {
                dir: s.dir,
                path: s.path,
                agents: s.agents,
                state: s.state,
                extra: s.extra,
            })
            .collect(),
        plugin: Some(local_v1::ClaudePlugin {
            dir: setup.plugin.dir,
            state: setup.plugin.state,
            version: setup.plugin.version,
            embedded_version: setup.plugin.embedded_version,
            enabled: setup.plugin.enabled,
            problem: setup.plugin.problem,
        }),
        session_hooks: setup
            .hooks
            .into_iter()
            .map(|h| local_v1::SessionHook {
                agent: h.agent,
                on: h.on,
                settings: h.settings,
                command: h.command,
                current: h.current,
            })
            .collect(),
        agents: setup.agents,
    })
}

/// Reports the hook switches and the agent setup.
pub fn get_agent_setup(
    core: Arc<Core>,
    request: ConnectRequest<local_v1::GetAgentSetupRequest>,
) -> Result<local_v1::GetAgentSetupResponse, ConnectError> {
    Ok(local_v1::GetAgentSetupResponse {
        setup: Some(build_setup(&core, &request.message.project_id)?),
    })
}

/// Links the CLI, installs or removes the skill or Claude Code plugin, or
/// switches an agent's session hook, and returns the updated setup.
pub fn apply_agent_setup(
    core: Arc<Core>,
    request: ConnectRequest<local_v1::ApplyAgentSetupRequest>,
) -> Result<local_v1::ApplyAgentSetupResponse, ConnectError> {
    let (home, binary) = setup_paths()?;
    let db_dir = core.db_dir();
    let state_dir = Path::new(&db_dir);
    let m = &request.message;
    let r = match m.action.as_str() {
        "link_cli" => agentsetup::link_cli(&home, &binary).map(|_| ()),
        "install_skill" => agentsetup::install_skill(&home, &m.agent).map(|_| ()),
        "remove_skill" => agentsetup::remove_skill(&home, &m.agent).map(|_| ()),
        "install_plugin" => agentsetup::install_plugin(&db_dir).map(|_| ()),
        "remove_plugin" => agentsetup::remove_plugin(&db_dir).map(|_| ()),
        "hook_on" | "hook_off" => {
            agentsetup::set_hook(&home, &binary, state_dir, &m.agent, m.action == "hook_on")
        }
        _ => return Err(invalid("unknown setup action")),
    };
    r.map_err(|e| invalid(e.to_string()))?;
    Ok(local_v1::ApplyAgentSetupResponse {
        setup: Some(build_setup(&core, &m.project_id)?),
    })
}

pub fn set_hook_switch(
    core: Arc<Core>,
    request: ConnectRequest<local_v1::SetHookSwitchRequest>,
) -> Result<local_v1::SetHookSwitchResponse, ConnectError> {
    if !agentsetup::valid_hook(&request.message.name) {
        return Err(invalid(format!("unknown hook {}", request.message.name)));
    }
    core.store()
        .set_hook_switch(&request.message.name, request.message.enabled)
        .map_err(internal)?;
    let hooks = hook_switches(&core).map_err(internal)?;
    Ok(local_v1::SetHookSwitchResponse { hooks })
}

pub fn list_hook_switches(
    core: Arc<Core>,
    _request: ConnectRequest<local_v1::ListHookSwitchesRequest>,
) -> Result<local_v1::ListHookSwitchesResponse, ConnectError> {
    let hooks = hook_switches(&core).map_err(internal)?;
    Ok(local_v1::ListHookSwitchesResponse { hooks })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compositions::local_core::test_support::Harness;
    use crate::providers::agentsetup::test_support::{EnvGuard, lock_env};
    use axum::http::HeaderMap;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    fn request<T>(message: T) -> ConnectRequest<T> {
        ConnectRequest {
            headers: HeaderMap::new(),
            message,
        }
    }

    #[test]
    fn hook_switches_default_on_and_persist() {
        let harness = Harness::start();
        let listed = list_hook_switches(
            Arc::clone(&harness.core),
            request(local_v1::ListHookSwitchesRequest::default()),
        )
        .expect("list");
        assert_eq!(listed.hooks.len(), agentsetup::HOOKS.len());
        for hook in &listed.hooks {
            assert!(hook.enabled, "{} should default to on", hook.name);
        }

        set_hook_switch(
            Arc::clone(&harness.core),
            request(local_v1::SetHookSwitchRequest {
                name: "stop".to_string(),
                enabled: false,
            }),
        )
        .expect("switch off");
        let error = set_hook_switch(
            Arc::clone(&harness.core),
            request(local_v1::SetHookSwitchRequest {
                name: "nope".to_string(),
                enabled: false,
            }),
        )
        .expect_err("unknown hook accepted");
        assert_eq!(error.message, "unknown hook nope");

        let after = list_hook_switches(
            Arc::clone(&harness.core),
            request(local_v1::ListHookSwitchesRequest::default()),
        )
        .expect("list");
        for hook in &after.hooks {
            assert_eq!(
                hook.enabled,
                hook.name != "stop",
                "{} enabled={}",
                hook.name,
                hook.enabled
            );
        }
    }

    #[test]
    fn apply_agent_setup_links_cli_installs_skill_and_switches_hooks() {
        let _lock = lock_env();
        let home = tempfile::tempdir().expect("temp home");
        let bin = tempfile::tempdir().expect("temp bin");
        let binary = bin.path().join("polterware");
        fs::write(&binary, "#!/bin/sh\nexit 0\n").expect("write binary");
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o755)).expect("chmod binary");
        let _home_guard = EnvGuard::set("HOME", home.path());
        let _path_guard = EnvGuard::set("PATH", bin.path());
        let _bin_guard = EnvGuard::set("POLTERWARE_BIN", &binary);
        let _claude_guard = EnvGuard::set("CLAUDE_CONFIG_DIR", "");
        let _codex_guard = EnvGuard::set("CODEX_HOME", "");
        let _xdg_guard = EnvGuard::set("XDG_CONFIG_HOME", "");

        let harness = Harness::start();
        let initial = get_agent_setup(
            Arc::clone(&harness.core),
            request(local_v1::GetAgentSetupRequest::default()),
        )
        .expect("get setup")
        .setup
        .expect("setup");
        assert_eq!(initial.cli.expect("cli").state, "missing");
        assert_eq!(initial.skills.len(), 3);
        assert_eq!(initial.plugin.expect("plugin").state, "no_claude");

        let linked = apply_agent_setup(
            Arc::clone(&harness.core),
            request(local_v1::ApplyAgentSetupRequest {
                action: "link_cli".to_string(),
                ..Default::default()
            }),
        )
        .expect("link cli")
        .setup
        .expect("setup");
        assert_eq!(linked.cli.expect("cli").state, "linked");

        let skilled = apply_agent_setup(
            Arc::clone(&harness.core),
            request(local_v1::ApplyAgentSetupRequest {
                action: "install_skill".to_string(),
                agent: "codex".to_string(),
                ..Default::default()
            }),
        )
        .expect("install skill")
        .setup
        .expect("setup");
        assert_eq!(skilled.skills[0].state, "current");

        let hooked = apply_agent_setup(
            Arc::clone(&harness.core),
            request(local_v1::ApplyAgentSetupRequest {
                action: "hook_on".to_string(),
                agent: "codex".to_string(),
                ..Default::default()
            }),
        )
        .expect("hook on")
        .setup
        .expect("setup");
        assert!(
            hooked
                .session_hooks
                .iter()
                .any(|h| h.agent == "codex" && h.on && h.current)
        );
    }
}
