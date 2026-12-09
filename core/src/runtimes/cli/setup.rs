//! The `setup` and `hooks` commands: installing the agent tooling and
//! switching its hooks.
use super::{
    core::dial,
    flags::{FlagError, FlagSet},
    output::{CliError, CliResult},
};
use super::{core::resolve_project, repo::cwd_repository};
use crate::platform::coreclient::CALL_TIMEOUT;
use crate::{local_v1, providers::agentsetup};
use std::path::Path;
use std::time::Duration;
const USAGE: &str = "usage: polterware setup [doctor] | claude [--uninstall | --enable | --disable | --skill-only] | codex [--uninstall] [--project <id>] | mcp [list] [--json] | add <client|all> | remove <client|all> | level [list] [--json] | <agent> off|context|spec | knowledge [list] [--json] | on|off <agent|all> <switch|all>";
const KNOWLEDGE_USAGE: &str =
    "usage: polterware setup knowledge [list] [--json] | on|off <agent|all> <switch|all>";
const SWITCHES: &str = "/polterware.local.v1.AgentRunService/SetHookSwitch";
const LIST: &str = "/polterware.local.v1.AgentRunService/ListHookSwitches";
const SETUP: &str = "/polterware.local.v1.AgentRunService/GetAgentSetup";
const SET_AGENT_SWITCH: &str = "/polterware.local.v1.AgentRunService/SetAgentKnowledgeSwitch";
fn p(e: FlagError) -> CliError {
    CliError::message(e.message())
}
pub fn run_setup(db: &str, args: &[String]) -> CliResult {
    if args.is_empty() || args[0] == "doctor" {
        return setup_doctor(db);
    }
    match args[0].as_str() {
        "mcp" => super::mcpsetup::setup_mcp(db, &args[1..]),
        "knowledge" => knowledge(db, &args[1..]),
        "level" => level(db, &args[1..]),
        "claude" => claude(db, &args[1..]),
        "codex" => codex(db, &args[1..]),
        _ => Err(CliError::message(USAGE)),
    }
}
fn level(db: &str, args: &[String]) -> CliResult {
    if args.is_empty() || args[0] == "list" || args[0] == "--json" {
        let rest = if args.first().is_some_and(|x| x == "list") {
            &args[1..]
        } else {
            args
        };
        let mut f = FlagSet::new("setup level list");
        f.bool_flag("json", false, "print JSON");
        f.parse(rest).map_err(p)?;
        let agents = agent_knowledge(db)?;
        if f.bool_value("json") {
            println!(
                "{}",
                serde_json::to_string(&agents).map_err(|e| CliError::message(e.to_string()))?
            );
        } else {
            for a in agents {
                println!("{}  {}  guard {}", a.agent, a.level, a.guard);
            }
        }
        return Ok(());
    }
    if args.len() != 2 {
        return Err(CliError::message(
            "usage: polterware setup level [list] [--json] | <agent> off|context|spec",
        ));
    }
    let c = dial(db)?;
    let _: local_v1::SetAgentLevelResponse = c.unary(
        "/polterware.local.v1.AgentRunService/SetAgentLevel",
        &local_v1::SetAgentLevelRequest {
            agent: args[0].clone(),
            level: args[1].clone(),
            project_id: String::new(),
        },
        Duration::from_secs(60),
    )?;
    println!("{} {}", args[0], args[1]);
    Ok(())
}

/// `setup knowledge`: what Haunt gives each agent, and one switch for one agent.
fn knowledge(db: &str, args: &[String]) -> CliResult {
    let mut action = "list";
    let mut rest = args;
    if let Some(first) = args.first()
        && !first.starts_with('-')
    {
        action = first;
        rest = &args[1..];
    }
    match action {
        "list" => {
            let mut f = FlagSet::new("setup knowledge list");
            f.bool_flag("json", false, "print JSON");
            f.parse(rest).map_err(p)?;
            let agents = agent_knowledge(db)?;
            if f.bool_value("json") {
                println!(
                    "{}",
                    serde_json::to_string(&agents).map_err(|e| CliError::message(e.to_string()))?
                );
            } else {
                print!("{}", knowledge_text(&agents));
            }
            Ok(())
        }
        "on" | "off" => {
            if rest.len() != 2 {
                return Err(CliError::message(KNOWLEDGE_USAGE));
            }
            let enabled = action == "on";
            let known = agent_knowledge(db)?;
            let targets: Vec<&local_v1::AgentKnowledge> = if rest[0] == "all" {
                known.iter().filter(|a| a.present).collect()
            } else {
                known.iter().filter(|a| a.agent == rest[0]).collect()
            };
            if targets.is_empty() {
                return Err(CliError::message(format!(
                    "unknown agent {:?}: use {}, or all",
                    rest[0],
                    agentsetup::HOOK_AGENTS.join(", ")
                )));
            }
            if rest[1] != "all" && !agentsetup::valid_hook(&rest[1]) {
                return Err(CliError::message(format!(
                    "unknown hook {:?}: use {}, or all",
                    rest[1],
                    agentsetup::HOOKS
                        .iter()
                        .map(|h| h.name)
                        .collect::<Vec<_>>()
                        .join(", ")
                )));
            }
            let c = dial(db)?;
            for agent in targets {
                for switch in agent
                    .switches
                    .iter()
                    .filter(|s| rest[1] == "all" && s.supported || s.name == rest[1])
                {
                    let _: local_v1::SetAgentKnowledgeSwitchResponse = c.unary(
                        SET_AGENT_SWITCH,
                        &local_v1::SetAgentKnowledgeSwitchRequest {
                            agent: agent.agent.clone(),
                            name: switch.name.clone(),
                            enabled,
                            project_id: String::new(),
                        },
                        CALL_TIMEOUT,
                    )?;
                    println!(
                        "{} {} {}",
                        agent.agent,
                        switch.name,
                        if enabled { "on" } else { "off" }
                    );
                }
            }
            Ok(())
        }
        _ => Err(CliError::message(KNOWLEDGE_USAGE)),
    }
}

fn agent_knowledge(db: &str) -> Result<Vec<local_v1::AgentKnowledge>, CliError> {
    let c = dial(db)?;
    let r: local_v1::GetAgentSetupResponse = c.unary(
        SETUP,
        &local_v1::GetAgentSetupRequest::default(),
        Duration::from_secs(30),
    )?;
    Ok(r.setup.map(|s| s.agent_knowledge).unwrap_or_default())
}

fn knowledge_text(agents: &[local_v1::AgentKnowledge]) -> String {
    let mut out = String::new();
    for a in agents {
        out.push_str(&format!(
            "{:<8} {:<14} skill {}, mcp {}\n",
            a.agent,
            if a.present {
                "installed"
            } else {
                "not installed"
            },
            if a.skill_state.is_empty() {
                "missing"
            } else {
                &a.skill_state
            },
            if a.mcp_state.is_empty() {
                "unsupported"
            } else {
                &a.mcp_state
            },
        ));
        for s in &a.switches {
            let state = if !s.supported {
                "n/a"
            } else if s.on {
                "on"
            } else {
                "off"
            };
            out.push_str(&format!(
                "  {:<8} {:<4} {}\n",
                s.name,
                state,
                if s.supported && s.installed {
                    "installed"
                } else {
                    ""
                }
            ));
        }
    }
    out
}

fn claude(db: &str, args: &[String]) -> CliResult {
    let mut f = FlagSet::new("setup claude");
    f.bool_flag(
        "uninstall",
        false,
        "remove the plugin and the local marketplace",
    );
    f.bool_flag("enable", false, "enable the installed plugin");
    f.bool_flag("disable", false, "disable the installed plugin");
    f.bool_flag(
        "skill-only",
        false,
        "install the plugin with every hook switched off",
    );
    f.parse(args).map_err(p)?;
    let n = ["uninstall", "enable", "disable", "skill-only"]
        .iter()
        .filter(|x| f.bool_value(x))
        .count();
    if n > 1 {
        return Err(CliError::message(
            "choose one of --uninstall, --enable, --disable, --skill-only",
        ));
    }
    if f.bool_value("uninstall") {
        agentsetup::uninstall_claude().map_err(|e| CliError::message(e.to_string()))?;
        println!("polterware plugin removed from Claude Code");
        return Ok(());
    }
    if f.bool_value("enable") || f.bool_value("disable") {
        let on = f.bool_value("enable");
        agentsetup::set_claude_enabled(on).map_err(|e| CliError::message(e.to_string()))?;
        println!(
            "polterware plugin {}",
            if on { "enabled" } else { "disabled" }
        );
        return Ok(());
    }
    if f.bool_value("skill-only") {
        set_all_hooks(db, false)?;
    }
    agentsetup::install_claude(
        &Path::new(db)
            .parent()
            .unwrap_or(Path::new("."))
            .display()
            .to_string(),
    )
    .map_err(|e| CliError::message(e.to_string()))?;
    println!(
        "polterware plugin {} installed in Claude Code; restart Claude Code to load it",
        agentsetup::embedded_version()
    );
    if f.bool_value("skill-only") {
        println!(
            "all hooks are off: the skill only. Turn one on with: polterware hooks enable <name>"
        );
    }
    Ok(())
}
fn codex(db: &str, args: &[String]) -> CliResult {
    let mut f = FlagSet::new("setup codex");
    f.bool_flag(
        "uninstall",
        false,
        "remove the skill file and the AGENTS.md line",
    );
    f.string_flag(
        "project",
        "",
        "project id (defaults to the project of the current directory)",
    );
    f.parse(args).map_err(p)?;
    let root = if let Ok(c) = dial(db) {
        resolve_project(&c, f.string_value("project"))
            .ok()
            .flatten()
            .map(|project| cwd_repository(&c, &project.id))
            .unwrap_or_default()
    } else {
        String::new()
    };
    if f.bool_value("uninstall") {
        agentsetup::uninstall_agents(&root).map_err(|e| CliError::message(e.to_string()))?;
        println!("polterware skill and AGENTS.md line removed");
        return Ok(());
    }
    agentsetup::install_agents(&root).map_err(|e| CliError::message(e.to_string()))?;
    println!("polter skill written for Codex and other agents");
    if root.is_empty() {
        println!("no project found here: AGENTS.md line skipped");
    } else {
        println!("AGENTS.md line added in {root}");
    }
    Ok(())
}
pub fn run_hooks(db: &str, args: &[String]) -> CliResult {
    if args.is_empty() || args[0] == "list" {
        return print_hooks(db);
    }
    if args.len() != 2 || !["enable", "disable"].contains(&args[0].as_str()) {
        return Err(CliError::message(
            "usage: polterware hooks [list] | enable|disable <name|all>",
        ));
    }
    let enabled = args[0] == "enable";
    let name = &args[1];
    if name == "dispatch" {
        return super::moved::run_moved(if enabled { "on" } else { "off" }, &[]);
    }
    let names: Vec<String> = if name == "all" {
        agentsetup::HOOKS
            .iter()
            .map(|h| h.name.to_string())
            .collect()
    } else if agentsetup::valid_hook(name) {
        vec![name.clone()]
    } else {
        return Err(CliError::message(format!(
            "unknown hook {name:?}: use {}",
            agentsetup::HOOKS
                .iter()
                .map(|h| h.name)
                .collect::<Vec<_>>()
                .join(", ")
        )));
    };
    let c = dial(db)?;
    for n in names {
        let _: local_v1::SetHookSwitchResponse = c.unary(
            SWITCHES,
            &local_v1::SetHookSwitchRequest {
                name: n.clone(),
                enabled,
            },
            CALL_TIMEOUT,
        )?;
        if name != "all" {
            println!("hook {} {}", n, if enabled { "on" } else { "off" })
        }
    }
    Ok(())
}
fn print_hooks(db: &str) -> CliResult {
    let c = dial(db)?;
    let r: local_v1::ListHookSwitchesResponse = c.unary(
        LIST,
        &local_v1::ListHookSwitchesRequest::default(),
        Duration::from_secs(10),
    )?;
    for h in r.hooks {
        println!(
            "{:<3} {:<8} {}",
            if h.enabled { "on" } else { "off" },
            h.name,
            h.label
        )
    }
    Ok(())
}

fn setup_doctor(db: &str) -> CliResult {
    let c = dial(db)?;
    let r: local_v1::ListHookSwitchesResponse = c.unary(
        LIST,
        &local_v1::ListHookSwitchesRequest::default(),
        Duration::from_secs(10),
    )?;
    print!(
        "{}",
        setup_doctor_text(
            &std::path::Path::new(db)
                .parent()
                .unwrap_or(std::path::Path::new("."))
                .display()
                .to_string(),
            &r.hooks
        )
    );
    Ok(())
}

fn setup_doctor_text(db_dir: &str, hooks: &[local_v1::HookSwitch]) -> String {
    let report = agentsetup::doctor(db_dir);
    let mut lines = Vec::new();
    let mut line = |ok: bool, text: String| {
        lines.push(format!("{}  {text}\n", if ok { "ok" } else { "!!" }));
    };
    line(
        !report.haunt_path.is_empty(),
        format!(
            "polterware on PATH{}",
            suffix(&report.haunt_path, "hooks skip themselves without it")
        ),
    );
    line(
        !report.claude_path.is_empty(),
        format!(
            "claude detected{}",
            suffix(&report.claude_path, "install Claude Code to use the plugin")
        ),
    );
    if !report.claude_path.is_empty() {
        if !report.problem.is_empty() {
            line(
                false,
                format!("plugin state unreadable: {}", report.problem),
            );
        } else if !report.plugin.installed {
            line(
                false,
                "plugin not installed: polterware setup claude".to_string(),
            );
        } else if !report.current() {
            line(
                false,
                format!(
                    "plugin {} is behind this binary ({}): polterware setup claude",
                    report.plugin.version, report.embedded_ver
                ),
            );
        } else {
            let state = if report.plugin.enabled {
                "enabled"
            } else {
                "disabled"
            };
            line(
                report.plugin.enabled,
                format!("plugin {} {state}", report.plugin.version),
            );
        }
    }
    let agents = agentsetup::inspect_agents("");
    line(
        agents.skill_ready,
        format!("Codex skill file{}", suffix(&agents.skill_path, "")),
    );
    for hook in hooks {
        lines.push(format!(
            "{:<3} {:<8} {}\n",
            if hook.enabled { "on" } else { "off" },
            hook.name,
            hook.label
        ));
    }
    lines.concat()
}

fn suffix(value: &str, hint: &str) -> String {
    if !value.is_empty() {
        format!(" ({value})")
    } else if !hint.is_empty() {
        format!(": {hint}")
    } else {
        String::new()
    }
}

fn set_all_hooks(db: &str, enabled: bool) -> CliResult {
    let c = dial(db)?;
    for h in agentsetup::HOOKS {
        let _: local_v1::SetHookSwitchResponse = c.unary(
            SWITCHES,
            &local_v1::SetHookSwitchRequest {
                name: h.name.to_string(),
                enabled,
            },
            CALL_TIMEOUT,
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::agentsetup::test_support::{EnvGuard, lock_env};
    use std::fs;

    #[cfg(unix)]
    fn executable(path: &std::path::Path) {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).expect("chmod fake client");
    }

    #[test]
    fn doctor_text_reports_path_clients_plugin_skill_and_hooks() {
        let _lock = lock_env();
        let home = tempfile::tempdir().expect("fake home");
        let bin = tempfile::tempdir().expect("fake PATH");
        let claude = bin.path().join("claude");
        fs::write(&claude, "#!/bin/sh\nprintf '[]'\n").expect("fake claude");
        #[cfg(unix)]
        executable(&claude);
        let polterware = bin.path().join("polterware");
        fs::write(&polterware, "#!/bin/sh\nexit 0\n").expect("fake polterware");
        #[cfg(unix)]
        executable(&polterware);
        let _home = EnvGuard::set("HOME", home.path());
        let _path = EnvGuard::set("PATH", bin.path());
        let hooks = vec![local_v1::HookSwitch {
            name: "status".to_string(),
            label: "Session-start status".to_string(),
            enabled: true,
            note: String::new(),
        }];
        let text = setup_doctor_text("/tmp/data", &hooks);
        assert_eq!(
            text,
            format!(
                "ok  polterware on PATH ({})\nok  claude detected ({})\n!!  plugin not installed: polterware setup claude\n!!  Codex skill file ({}/.agents/skills/polter/SKILL.md)\non  status   Session-start status\n",
                polterware.display(),
                claude.display(),
                home.path().display()
            )
        );
    }
}
