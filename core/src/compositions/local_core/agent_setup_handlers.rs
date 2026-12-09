//! The AgentSetupService handlers: the hook switches, the setup report, and
//! applying setup actions (`link_cli`, `install_skill`, `remove_skill`,
//! `install_plugin`, `remove_plugin`, `hook_on`, `hook_off`).

use std::collections::HashMap;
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
            "/polterware.local.v1.AgentRunService/SetAgentLevel",
            set_agent_level,
        ),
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
        Route::unary(
            "/polterware.local.v1.AgentRunService/SetAgentKnowledgeSwitch",
            set_agent_knowledge_switch,
        ),
    ]
}

fn policy(core: &Core) -> sqlite::Result<agentsetup::Policy> {
    let store = core.store();
    Ok(agentsetup::Policy::new(
        store.hook_switches()?,
        store.agent_hook_switches()?,
    ))
}

/// The hook switches: the global values, or `agent`'s effective ones.
fn hook_switches(core: &Core, agent: &str) -> sqlite::Result<Vec<local_v1::HookSwitch>> {
    let stored = core.store().hook_switches()?;
    let policy = policy(core)?;
    Ok(agentsetup::HOOKS
        .iter()
        .map(|hook| local_v1::HookSwitch {
            name: hook.name.to_string(),
            label: hook.label.to_string(),
            note: hook.note.to_string(),
            enabled: if agent.trim().is_empty() {
                stored.get(hook.name).copied().unwrap_or(true)
            } else {
                policy.enabled(agent, hook.name)
            },
        })
        .collect())
}

fn knowledge_mcp_state(
    agent: &str,
    present: bool,
    fallback: String,
    states: &HashMap<String, agentsetup::McpStatus>,
) -> String {
    if present {
        return match states.get(agent) {
            Some(status) => status.as_str().to_string(),
            None if agentsetup::find_mcp_client(agent).is_some() => {
                agentsetup::McpStatus::Unknown.as_str().to_string()
            }
            None => fallback,
        };
    }
    if agentsetup::find_mcp_client(agent).is_some() {
        return agentsetup::McpStatus::NotInstalled.as_str().to_string();
    }
    fallback
}

fn session_hook(h: agentsetup::SessionHook) -> local_v1::SessionHook {
    local_v1::SessionHook {
        agent: h.agent,
        on: h.on,
        settings: h.settings,
        command: h.command,
        current: h.current,
    }
}

fn setup_paths() -> Result<(PathBuf, String), ConnectError> {
    let home = PathBuf::from(agentsetup::home_dir().map_err(internal)?);
    let binary = agentsetup::command_binary()
        .map_err(internal)?
        .to_string_lossy()
        .into_owned();
    Ok((home, binary))
}

fn effective_level(stored: Option<&str>, installed: bool) -> &str {
    stored.unwrap_or(if installed { "context" } else { "off" })
}

fn build_setup(core: &Core, project_id: &str) -> Result<local_v1::AgentSetup, ConnectError> {
    let hooks = hook_switches(core, "").map_err(internal)?;
    let policy = policy(core).map_err(internal)?;
    let (home, binary) = setup_paths()?;
    let db_dir = core.db_dir();
    let db_path = Path::new(&db_dir)
        .join("local.db")
        .to_string_lossy()
        .into_owned();
    let clients = agentsetup::mcp_clients();
    let agents: Vec<&str> = clients.iter().map(|client| client.id).collect();
    // Each client probe runs on its own thread, so one slow CLI never holds the
    // report.
    let mcp_states = agentsetup::probe_mcp_states(&agents, &binary, &db_path)
        .into_iter()
        .collect::<HashMap<String, agentsetup::McpStatus>>();
    let setup = agentsetup::read_setup(&home, &binary, Path::new(&db_dir));
    let levels = core.store().agent_levels().map_err(internal)?;
    let agent_knowledge = agentsetup::read_knowledge(&home, &setup, &policy)
        .into_iter()
        .map(|k| {
            let mcp_state =
                knowledge_mcp_state(&k.agent, k.present, k.mcp_state.clone(), &mcp_states);
            let installed = k.switches.iter().any(|s| s.installed);
            let level =
                effective_level(levels.get(&k.agent).map(String::as_str), installed).to_string();
            let guard = match agentsetup::agent_hook_for(&home, &k.agent, "guard") {
                None => "unsupported",
                Some(h) if !h.registered().is_empty() => "installed",
                Some(_) => "not_installed",
            }
            .to_string();
            local_v1::AgentKnowledge {
                level,
                guard,
                agent: k.agent,
                present: k.present,
                skill_state: k.skill_state,
                mcp_state,
                session_hook: k.session_hook.map(session_hook),
                switches: k
                    .switches
                    .into_iter()
                    .map(|s| local_v1::KnowledgeSwitch {
                        name: s.name,
                        label: s.label,
                        supported: s.supported,
                        on: s.on,
                        installed: s.installed,
                    })
                    .collect(),
            }
        })
        .collect();
    let mut root = String::new();
    if !project_id.is_empty() {
        root = wedge::first_checkout(&core.store(), project_id);
    }
    let agents = agentsetup::inspect_agents(&root);
    Ok(local_v1::AgentSetup {
        hooks,
        polterware_path: setup.doctor.haunt_path,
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
        session_hooks: setup.hooks.into_iter().map(session_hook).collect(),
        agents: setup.agents,
        agent_knowledge,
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
/// switches an agent's session hook, and returns the updated setup. `refresh`
/// changes nothing and only forgets the cached probes, for a client another
/// process set up.
pub fn apply_agent_setup(
    core: Arc<Core>,
    request: ConnectRequest<local_v1::ApplyAgentSetupRequest>,
) -> Result<local_v1::ApplyAgentSetupResponse, ConnectError> {
    let (home, binary) = setup_paths()?;
    let db_dir = core.db_dir();
    let state_dir = Path::new(&db_dir);
    let m = &request.message;
    agentsetup::forget_probes();
    let r = match m.action.as_str() {
        "link_cli" => agentsetup::link_cli(&home, &binary).map(|_| ()),
        "install_skill" => agentsetup::install_skill(&home, &m.agent).map(|_| ()),
        "remove_skill" => agentsetup::remove_skill(&home, &m.agent).map(|_| ()),
        "install_plugin" => agentsetup::install_plugin(&db_dir).map(|_| ()),
        "remove_plugin" => agentsetup::remove_plugin(&db_dir).map(|_| ()),
        "hook_on" | "hook_off" => {
            agentsetup::set_hook(&home, &binary, state_dir, &m.agent, m.action == "hook_on")
        }
        "refresh" => Ok(()),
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
    let hooks = hook_switches(&core, "").map_err(internal)?;
    Ok(local_v1::SetHookSwitchResponse { hooks })
}

/// Sets one knowledge switch for one agent and installs or removes the hook in
/// the agent's own file, then returns the updated setup.
pub fn set_agent_knowledge_switch(
    core: Arc<Core>,
    request: ConnectRequest<local_v1::SetAgentKnowledgeSwitchRequest>,
) -> Result<local_v1::SetAgentKnowledgeSwitchResponse, ConnectError> {
    let m = &request.message;
    let (home, binary) = setup_paths()?;
    let db_dir = core.db_dir();
    let level = core.store().agent_levels().map_err(internal)?;
    agentsetup::forget_probes();
    let enabled = m.enabled && level.get(&m.agent).is_none_or(|value| value != "off");
    agentsetup::apply_knowledge(
        &home,
        &binary,
        Path::new(&db_dir),
        &m.agent,
        &m.name,
        enabled,
    )
    .map_err(|e| invalid(e.to_string()))?;
    core.store()
        .set_agent_hook_switch(&m.agent, &m.name, m.enabled)
        .map_err(internal)?;
    Ok(local_v1::SetAgentKnowledgeSwitchResponse {
        setup: Some(build_setup(&core, &m.project_id)?),
    })
}

/// Applies one guidance level and records it after the installation succeeds.
pub fn set_agent_level(
    core: Arc<Core>,
    request: ConnectRequest<local_v1::SetAgentLevelRequest>,
) -> Result<local_v1::SetAgentLevelResponse, ConnectError> {
    let m = &request.message;
    if !agentsetup::HOOK_AGENTS.contains(&m.agent.as_str())
        || !["off", "context", "spec"].contains(&m.level.as_str())
    {
        return Err(invalid("unknown agent or level"));
    }
    let (home, binary) = setup_paths()?;
    let db_dir = core.db_dir();
    let state_dir = Path::new(&db_dir);
    let on = m.level != "off";
    agentsetup::forget_probes();
    let policy = policy(&core).map_err(internal)?;
    if m.agent == "claude" {
        let report = agentsetup::read_setup(&home, &binary, state_dir);
        if on && report.plugin.state != agentsetup::CURRENT {
            agentsetup::install_plugin(&db_dir).map_err(internal)?;
        } else if !on
            && report.plugin.state != agentsetup::NO_CLAUDE
            && report.plugin.state != agentsetup::MISSING
        {
            agentsetup::remove_plugin(&db_dir).map_err(internal)?;
        }
    }
    for hook in agentsetup::HOOKS {
        if agentsetup::knowledge_supported(&m.agent, hook.name) {
            agentsetup::apply_knowledge(
                &home,
                &binary,
                state_dir,
                &m.agent,
                hook.name,
                on && policy.enabled(&m.agent, hook.name),
            )
            .map_err(internal)?;
        }
    }
    if let Some(hook) = agentsetup::agent_hook_for(&home, &m.agent, "guard") {
        if m.level == "spec" {
            hook.install(&binary)
        } else {
            hook.uninstall()
        }
        .map_err(internal)?;
    }
    // The legacy shared skill is visible to every agent. Move its existing
    // readers to their own folders before removing it for one agent.
    let folders = agentsetup::folders(&home);
    if m.agent != "claude" {
        let shared = folders
            .iter()
            .find(|f| !f.extra && f.agents.iter().any(|a| a == &m.agent));
        if !on {
            if let Some(shared) = shared.filter(|f| agentsetup::is_skill_installed(&f.dir)) {
                for other in &shared.agents {
                    if other == &m.agent {
                        continue;
                    }
                    if let Some(folder) = folders
                        .iter()
                        .find(|f| f.extra && f.agents.iter().any(|a| a == other))
                    {
                        if !agentsetup::is_skill_installed(&folder.dir) {
                            agentsetup::install_skill_dir(&folder.dir, false).map_err(internal)?;
                        }
                    }
                }
                agentsetup::remove_skill_dir(&shared.dir).map_err(internal)?;
            }
        }
        if let Some(folder) = folders
            .iter()
            .find(|f| f.extra && f.agents.iter().any(|a| a == &m.agent))
        {
            if on {
                agentsetup::install_skill_dir(&folder.dir, true).map_err(internal)?;
            } else {
                agentsetup::remove_skill_dir(&folder.dir).map_err(internal)?;
            }
        }
    } else if !on {
        agentsetup::remove_skill(&home, "claude").map_err(internal)?;
    }
    if let Some(client) = agentsetup::find_mcp_client(&m.agent) {
        let db = state_dir.join("local.db");
        let db = db.to_string_lossy();
        let status = agentsetup::status_cached(&client, &binary, &db).map_err(internal)?;
        if on && status != agentsetup::McpStatus::NotInstalled {
            agentsetup::configure_mcp(&client, &binary, &db).map_err(internal)?;
        } else if !on && status == agentsetup::McpStatus::Configured {
            client.remove().map_err(internal)?;
        }
    }
    core.store()
        .set_agent_level(&m.agent, &m.level)
        .map_err(internal)?;
    Ok(local_v1::SetAgentLevelResponse {
        setup: Some(build_setup(&core, &m.project_id)?),
    })
}

pub fn list_hook_switches(
    core: Arc<Core>,
    request: ConnectRequest<local_v1::ListHookSwitchesRequest>,
) -> Result<local_v1::ListHookSwitchesResponse, ConnectError> {
    let hooks = hook_switches(&core, &request.message.agent).map_err(internal)?;
    let levels = core.store().agent_levels().map_err(internal)?;
    let level = levels
        .get(&request.message.agent)
        .cloned()
        .unwrap_or_else(|| "context".into());
    Ok(local_v1::ListHookSwitchesResponse { hooks, level })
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
    fn levels_default_from_installed_hooks() {
        assert_eq!(effective_level(None, true), "context");
        assert_eq!(effective_level(None, false), "off");
        assert_eq!(effective_level(Some("spec"), false), "spec");
        assert_eq!(effective_level(Some("off"), true), "off");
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

    fn listed(harness: &Harness, agent: &str) -> Vec<(String, bool)> {
        list_hook_switches(
            Arc::clone(&harness.core),
            request(local_v1::ListHookSwitchesRequest {
                agent: agent.to_string(),
            }),
        )
        .expect("list")
        .hooks
        .into_iter()
        .map(|h| (h.name, h.enabled))
        .collect()
    }

    fn enabled(switches: &[(String, bool)], name: &str) -> bool {
        switches
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, on)| *on)
            .expect("switch")
    }

    #[test]
    fn an_agents_switch_overrides_the_global_one_and_moves_its_hook() {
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
        let set = |agent: &str, name: &str, on: bool| {
            set_agent_knowledge_switch(
                Arc::clone(&harness.core),
                request(local_v1::SetAgentKnowledgeSwitchRequest {
                    agent: agent.to_string(),
                    name: name.to_string(),
                    enabled: on,
                    project_id: String::new(),
                }),
            )
        };

        for agent in ["", "claude", "codex", "gemini"] {
            assert!(
                listed(&harness, agent).iter().all(|(_, on)| *on),
                "{agent:?} starts on"
            );
        }

        // No entry for an agent: it follows the global value.
        set_hook_switch(
            Arc::clone(&harness.core),
            request(local_v1::SetHookSwitchRequest {
                name: "stop".to_string(),
                enabled: false,
            }),
        )
        .expect("global off");
        assert!(!enabled(&listed(&harness, "codex"), "stop"));
        assert!(!enabled(&listed(&harness, ""), "stop"));

        // The agent's own entry wins, for that agent alone.
        let setup = set("codex", "stop", true)
            .expect("codex stop on")
            .setup
            .expect("setup");
        assert!(enabled(&listed(&harness, "codex"), "stop"));
        assert!(!enabled(&listed(&harness, "gemini"), "stop"));
        assert!(!enabled(&listed(&harness, "claude"), "stop"));
        assert!(!enabled(&listed(&harness, ""), "stop"));
        assert!(
            home.path().join(".codex/hooks.json").exists(),
            "its hook is in Codex's own file"
        );

        // The report: every hook agent, each switch with its three flags.
        assert_eq!(setup.agent_knowledge.len(), agentsetup::HOOK_AGENTS.len());
        let agents: Vec<&str> = setup
            .agent_knowledge
            .iter()
            .map(|a| a.agent.as_str())
            .collect();
        assert_eq!(agents, agentsetup::HOOK_AGENTS);
        let codex = setup
            .agent_knowledge
            .iter()
            .find(|a| a.agent == "codex")
            .expect("codex");
        assert!(codex.present, "its folder exists now: {codex:?}");
        assert_eq!(codex.skill_state, "missing");
        let names: Vec<&str> = codex.switches.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["status", "stop", "lint", "context", "session"]);
        let switch = |name: &str| {
            codex
                .switches
                .iter()
                .find(|s| s.name == name)
                .expect("switch")
        };
        assert!(switch("stop").supported && switch("stop").on && switch("stop").installed);
        assert!(switch("lint").supported && switch("lint").on && !switch("lint").installed);
        assert!(!switch("session").supported, "Codex has no SessionEnd");
        let gemini = setup
            .agent_knowledge
            .iter()
            .find(|a| a.agent == "gemini")
            .expect("gemini");
        assert!(!gemini.present && !gemini.switches[1].on, "{gemini:?}");
        assert_eq!(gemini.mcp_state, "unsupported");

        // Off for the agent removes its hook entry.
        let setup = set("codex", "stop", false)
            .expect("codex stop off")
            .setup
            .expect("setup");
        let stop = setup
            .agent_knowledge
            .iter()
            .find(|a| a.agent == "codex")
            .and_then(|a| a.switches.iter().find(|s| s.name == "stop"))
            .expect("stop");
        assert!(!stop.on && !stop.installed, "{stop:?}");
        assert!(!enabled(&listed(&harness, "codex"), "stop"));

        for (agent, name) in [("nope", "stop"), ("codex", "nope"), ("codex", "session")] {
            assert!(set(agent, name, true).is_err(), "{agent} {name}");
        }
    }

    #[test]
    fn a_setup_report_reuses_its_probes_until_a_change() {
        let _lock = lock_env();
        let home = tempfile::tempdir().expect("temp home");
        let bin = tempfile::tempdir().expect("temp bin");
        let binary = bin.path().join("polterware");
        fs::write(&binary, "#!/bin/sh\nexit 0\n").expect("write binary");
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o755)).expect("chmod binary");
        let log = bin.path().join("calls.log");
        let claude = bin.path().join("claude");
        fs::write(
            &claude,
            format!(
                "#!/bin/sh\necho claude >> \"{}\"\ncase \"$1 $2 $3\" in\n  \"plugin list --json\") echo '[]' ;;\nesac\nexit 0\n",
                log.display()
            ),
        )
        .expect("write fake claude");
        fs::set_permissions(&claude, fs::Permissions::from_mode(0o755)).expect("chmod claude");
        let codex = bin.path().join("codex");
        fs::write(
            &codex,
            format!("#!/bin/sh\necho codex >> \"{}\"\nexit 1\n", log.display()),
        )
        .expect("write fake codex");
        fs::set_permissions(&codex, fs::Permissions::from_mode(0o755)).expect("chmod codex");
        let _home_guard = EnvGuard::set("HOME", home.path());
        let _path_guard = EnvGuard::set("PATH", bin.path());
        let _bin_guard = EnvGuard::set("POLTERWARE_BIN", &binary);
        let _claude_guard = EnvGuard::set("CLAUDE_CONFIG_DIR", "");
        let _codex_guard = EnvGuard::set("CODEX_HOME", "");
        let _xdg_guard = EnvGuard::set("XDG_CONFIG_HOME", "");
        fs::create_dir_all(home.path().join(".codex")).expect("codex home");

        let harness = Harness::start();
        let calls = || {
            fs::read_to_string(&log)
                .map(|body| body.lines().count())
                .unwrap_or(0)
        };
        get_agent_setup(
            Arc::clone(&harness.core),
            request(local_v1::GetAgentSetupRequest::default()),
        )
        .expect("get setup")
        .setup
        .expect("setup");
        let first = calls();
        let body = fs::read_to_string(&log).unwrap_or_default();
        assert!(
            body.lines().any(|line| line.starts_with("claude")),
            "claude was not probed: {body:?}"
        );
        assert!(
            body.lines().any(|line| line.starts_with("codex")),
            "codex was not probed: {body:?}"
        );
        assert!(first >= 2, "the report probes the client CLIs: {body:?}");

        get_agent_setup(
            Arc::clone(&harness.core),
            request(local_v1::GetAgentSetupRequest::default()),
        )
        .expect("get setup again")
        .setup
        .expect("setup");
        assert_eq!(first, calls(), "a second report reused the cached probes");

        apply_agent_setup(
            Arc::clone(&harness.core),
            request(local_v1::ApplyAgentSetupRequest {
                action: "link_cli".to_string(),
                ..Default::default()
            }),
        )
        .expect("link cli")
        .setup
        .expect("setup");
        assert!(
            calls() > first,
            "a setup action must forget the cached probes"
        );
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
