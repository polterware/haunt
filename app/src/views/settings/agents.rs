//! App settings › Agents (`SettingsTab::Agents`): one page with five sections in Dispatch's
//! composition — Command line (`polterware` on PATH), Skill (`polter` across the agent skills
//! folders), Claude Code plugin (`polterware` in the local marketplace), MCP server (the local
//! helper, its process and database, per-client rows with agent avatars, and Copy command /
//! Cursor config), and Session hooks (per-agent SessionStart hooks and the plugin hook switches).

use std::rc::Rc;

use gpui::{
    AnyElement, App, AppContext as _, ClipboardItem, Context, Entity, IntoElement, SharedString,
    WeakEntity, Window, div, prelude::*, px,
};
use polterware_ui::bots::agent_avatar;
use polterware_ui::button::{ButtonKind, button};
use polterware_ui::chip::chip;
use polterware_ui::icon_tile::TileTone;
use polterware_ui::icons::Icon;
use polterware_ui::patterns::SETTINGS_SECTION_GAP;
use polterware_ui::skeleton::{SkeletonLayout, page_skeleton};
use polterware_ui::switch::Switch;
use polterware_ui::theme::{StatusTone, Theme};
use polterware_ui::toast::ToastTone;

use super::SettingsView;
use crate::contracts::{AgentSetup, ClaudePlugin, CliInstall, SessionHook, SkillFolder};
use crate::mcp::{McpClient, McpStatus};
use crate::state::{AppState, Load};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstallState {
    Current,
    Outdated,
    Missing,
}

impl InstallState {
    pub fn from_wire(value: &str) -> Self {
        match value {
            "current" => Self::Current,
            "outdated" => Self::Outdated,
            _ => Self::Missing,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Current => "Current",
            Self::Outdated => "Outdated",
            Self::Missing => "Not installed",
        }
    }

    pub fn action_label(self) -> Option<&'static str> {
        match self {
            Self::Outdated => Some("Update"),
            Self::Missing => Some("Install"),
            Self::Current => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CliState {
    Linked,
    Other,
    Missing,
}

impl CliState {
    pub fn from_wire(value: &str) -> Self {
        match value {
            "linked" => Self::Linked,
            "other" => Self::Other,
            _ => Self::Missing,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Linked => "Linked",
            Self::Other => "Another copy",
            Self::Missing => "Not installed",
        }
    }

    pub fn action_label(self) -> Option<&'static str> {
        match self {
            Self::Other => Some("Replace"),
            Self::Missing => Some("Install"),
            Self::Linked => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PluginState {
    Current,
    Outdated,
    Disabled,
    NotInstalled,
    NoClaude,
}

impl PluginState {
    pub fn from_wire(value: &str) -> Self {
        match value {
            "current" => Self::Current,
            "outdated" => Self::Outdated,
            "disabled" => Self::Disabled,
            "no_claude" => Self::NoClaude,
            _ => Self::NotInstalled,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Current => "Current",
            Self::Outdated => "Outdated",
            Self::Disabled => "Disabled",
            Self::NotInstalled => "Not installed",
            Self::NoClaude => "Claude Code not found",
        }
    }

    pub fn action_label(self) -> Option<&'static str> {
        match self {
            Self::Outdated => Some("Update"),
            Self::Disabled => Some("Enable"),
            Self::NotInstalled => Some("Install"),
            Self::Current => Some("Remove"),
            Self::NoClaude => None,
        }
    }
}

pub fn agent_label(agent: &str) -> String {
    match agent {
        "claude" => "Claude Code".to_string(),
        "cursor" => "Cursor".to_string(),
        "codex" => "Codex".to_string(),
        "grok" => "Grok".to_string(),
        "antigravity" => "Antigravity".to_string(),
        "opencode" => "OpenCode".to_string(),
        "gemini" => "Gemini CLI".to_string(),
        "qwen" => "Qwen Code".to_string(),
        "pi" => "Pi".to_string(),
        "kimi" => "Kimi Code".to_string(),
        "copilot" => "Copilot".to_string(),
        other => other.to_string(),
    }
}

pub fn folder_agents_label(agents: &[String]) -> String {
    agents
        .iter()
        .map(|agent| agent_label(agent))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The agents of a skills folder to name: those on this machine, or every reader when none
/// of them is.
pub fn skill_readers<'a>(skill: &'a SkillFolder, present: &[String]) -> Vec<&'a String> {
    let here: Vec<&String> = skill
        .agents
        .iter()
        .filter(|agent| present.contains(agent))
        .collect();
    if here.is_empty() {
        skill.agents.iter().collect()
    } else {
        here
    }
}

/// Whether a folder Polterware installs into lacks the current skill.
pub fn skills_need_install(skills: &[SkillFolder]) -> bool {
    skills
        .iter()
        .any(|skill| !skill.extra && InstallState::from_wire(&skill.state) != InstallState::Current)
}

pub fn cli_description(cli: &CliInstall) -> String {
    if CliState::from_wire(&cli.state) == CliState::Other {
        format!("{} is another copy ({}).", cli.path, cli.target)
    } else {
        cli.path.clone()
    }
}

pub fn plugin_description(plugin: &ClaudePlugin) -> String {
    let dir = home_relative(&plugin.dir);
    let state = PluginState::from_wire(&plugin.state);
    if !plugin.problem.is_empty() {
        format!("{dir} · {}", plugin.problem)
    } else if state == PluginState::Outdated
        && !plugin.version.is_empty()
        && !plugin.embedded_version.is_empty()
    {
        format!(
            "{dir} · {} behind {}",
            plugin.version, plugin.embedded_version
        )
    } else if state == PluginState::Disabled && !plugin.version.is_empty() {
        format!("{dir} · {} disabled", plugin.version)
    } else if state == PluginState::Current && !plugin.version.is_empty() {
        format!("{dir} · {}", plugin.version)
    } else {
        dir
    }
}

pub fn hook_points_elsewhere(hook: &SessionHook) -> bool {
    hook.on && !hook.current
}

/// What an agent asks of its hook, said under the file it lives in.
pub fn hook_note(agent: &str) -> Option<&'static str> {
    match agent {
        "codex" => Some("Codex asks you to trust it once in /hooks."),
        "grok" => Some("Grok also runs Claude Code's and Cursor's hooks; it reads the line once."),
        _ => None,
    }
}

/// A path under the home folder as `~/…`.
pub fn home_relative(path: &str) -> String {
    match std::env::var("HOME") {
        Ok(home) if !home.is_empty() => match path.strip_prefix(&home) {
            Some(rest) if rest.is_empty() || rest.starts_with('/') => format!("~{rest}"),
            _ => path.to_string(),
        },
        _ => path.to_string(),
    }
}

/// `truncatePath`: the path's end, at most `max` characters.
pub fn truncate_path(path: &str, max: usize) -> String {
    if path.is_empty() {
        return "\u{2014}".into();
    }
    let count = path.chars().count();
    if count <= max {
        return path.to_string();
    }
    let tail: String = path.chars().skip(count - (max - 1)).collect();
    format!("\u{2026}{tail}")
}

fn install_tone(state: InstallState) -> StatusTone {
    match state {
        InstallState::Current => StatusTone::Ok,
        InstallState::Outdated => StatusTone::Warn,
        InstallState::Missing => StatusTone::Muted,
    }
}

fn plugin_tone(state: PluginState) -> StatusTone {
    match state {
        PluginState::Current => StatusTone::Ok,
        PluginState::Outdated | PluginState::Disabled => StatusTone::Warn,
        PluginState::NotInstalled | PluginState::NoClaude => StatusTone::Muted,
    }
}

fn cli_tone(state: CliState) -> StatusTone {
    match state {
        CliState::Linked => StatusTone::Ok,
        CliState::Other => StatusTone::Warn,
        CliState::Missing => StatusTone::Muted,
    }
}

fn client_tone(client: &McpClient) -> StatusTone {
    match client.status.as_str() {
        "configured" => StatusTone::Ok,
        "configured_other" => StatusTone::Warn,
        _ => StatusTone::Muted,
    }
}

/// A settings section as a card: its tile, title and description, an optional action, and
/// its rows (`polterware_ui::patterns::SettingsSection`), wrapped in a `settings_anchor`.
pub fn settings_section(
    icon: Icon,
    tone: TileTone,
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    action: Option<AnyElement>,
    body: impl IntoElement,
    _cx: &App,
) -> AnyElement {
    let title: SharedString = title.into();
    let mut section = polterware_ui::patterns::settings_section(title.clone())
        .description(description)
        .icon(icon, tone)
        .child(body);
    if let Some(action) = action {
        section = section.action(action);
    }
    polterware_ui::patterns::settings_anchor(title, section).into_any_element()
}

/// A settings row whose label is an arbitrary element (such as monospace text or agent avatars
/// beside a path), matching Dispatch's `ui::parts::settings::settings_row`.
pub fn settings_row(
    label: impl IntoElement,
    description: Option<SharedString>,
    trailing: impl IntoElement,
    cx: &App,
) -> AnyElement {
    let theme = Theme::global(cx);
    let mut text = div()
        .flex_1()
        .min_w(px(0.0))
        .flex()
        .flex_col()
        .justify_center()
        .gap(px(2.0))
        .child(
            div()
                .text_size(px(theme.font_size_sm))
                .text_color(theme.color_text_primary)
                .child(label),
        );
    if let Some(description) = description.filter(|text| !text.is_empty()) {
        text = text.child(
            div()
                .text_size(px(theme.font_size_xs))
                .text_color(theme.color_text_muted)
                .child(description),
        );
    }
    div()
        .min_h(px(theme.row_height))
        .w_full()
        .py(px(theme.space_2))
        .flex()
        .items_center()
        .gap(px(theme.space_3))
        .child(text)
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .flex_wrap()
                .justify_end()
                .items_center()
                .gap(px(theme.space_2))
                .child(trailing),
        )
        .into_any_element()
}

fn note(text: &str, theme: Theme) -> AnyElement {
    div()
        .text_size(px(theme.font_size_sm))
        .text_color(theme.color_text_muted)
        .child(text.to_string())
        .into_any_element()
}

fn text_or_none(text: &str) -> Option<SharedString> {
    if text.is_empty() {
        None
    } else {
        Some(text.to_string().into())
    }
}

fn settings_skeleton(rows: usize) -> AnyElement {
    page_skeleton(SkeletonLayout::Table)
        .without_toolbar()
        .rows(rows)
        .into_any_element()
}

fn click(
    view: WeakEntity<SettingsView>,
    f: impl Fn(&mut SettingsView, &mut Context<SettingsView>) + 'static,
) -> Rc<dyn Fn(&mut Window, &mut App)> {
    let f = Rc::new(f);
    Rc::new(move |_, app| {
        let view = view.clone();
        let f = f.clone();
        app.defer(move |app| {
            if let Some(view) = view.upgrade() {
                let _ = view.update(app, |this, cx| f(this, cx));
            }
        });
    })
}

fn gated(
    enabled: bool,
    view: WeakEntity<SettingsView>,
    f: impl Fn(&mut SettingsView, &mut Context<SettingsView>) + 'static,
) -> Rc<dyn Fn(&mut Window, &mut App)> {
    click(view, move |this, cx| {
        if enabled {
            f(this, cx);
        }
    })
}

fn dim_button(
    id: impl Into<gpui::ElementId>,
    label: &str,
    kind: ButtonKind,
    enabled: bool,
    on_click: Rc<dyn Fn(&mut Window, &mut App)>,
    cx: &App,
) -> AnyElement {
    div()
        .when(!enabled, |row| row.opacity(0.45))
        .child(button(id, label.to_string(), kind, on_click, cx))
        .into_any_element()
}

/// Copies `text` and says what was copied.
fn copy(state: &Entity<AppState>, what: &str, text: String, cx: &mut App) {
    cx.write_to_clipboard(ClipboardItem::new_string(text));
    let message = format!("{what} copied.");
    state.update(cx, |state, cx| {
        state.push_toast(message, ToastTone::Success);
        cx.notify();
    });
}

impl SettingsView {
    fn setup(&self, cx: &App) -> (Option<AgentSetup>, bool) {
        match self.state.read(cx).agent_setup() {
            Load::Ready(setup) => (Some(setup.clone()), true),
            Load::Failed(_) => (None, true),
            _ => (None, false),
        }
    }

    fn apply_setup(&mut self, action: &str, agent: &str, done: &str, cx: &mut Context<Self>) {
        let action = action.to_string();
        let agent = agent.to_string();
        let done = done.to_string();
        self.state.update(cx, |state, cx| {
            state.apply_agent_setup(action, agent, done, cx);
        });
    }

    fn on_session_hook(&mut self, agent: &str, on: bool, cx: &mut Context<Self>) {
        if self.state.read(cx).setup_busy() {
            if let Some(toggle) = self.session_hooks.get(agent) {
                toggle.update(cx, |switch, _| switch.set_on(!on));
            }
            cx.notify();
            return;
        }
        let name = agent_label(agent);
        let (action, done) = if on {
            ("hook_on", format!("{name} hook on."))
        } else {
            ("hook_off", format!("{name} hook off."))
        };
        self.apply_setup(action, agent, &done, cx);
    }

    fn session_hook_switch(
        &mut self,
        agent: &str,
        on: bool,
        cx: &mut Context<Self>,
    ) -> Entity<Switch> {
        if let Some(switch) = self.session_hooks.get(agent).cloned() {
            switch.update(cx, |switch, _| {
                if switch.is_on() != on {
                    switch.set_on(on);
                }
            });
            return switch;
        }
        let view = cx.entity().downgrade();
        let agent_key = agent.to_string();
        let switch = cx.new(move |cx| {
            Switch::new(on, cx).on_change(move |on, _, app| {
                let view = view.clone();
                let agent_key = agent_key.clone();
                app.defer(move |app| {
                    if let Some(view) = view.upgrade() {
                        let _ =
                            view.update(app, |this, cx| this.on_session_hook(&agent_key, on, cx));
                    }
                });
            })
        });
        self.session_hooks.insert(agent.to_string(), switch.clone());
        switch
    }

    /// A plugin hook's switch, made the first time the hook is listed and kept in step with it.
    fn hook_switch(&mut self, name: &str, enabled: bool, cx: &mut Context<Self>) -> Entity<Switch> {
        if let Some(switch) = self.hooks.get(name).cloned() {
            switch.update(cx, |switch, _| {
                if switch.is_on() != enabled {
                    switch.set_on(enabled);
                }
            });
            return switch;
        }
        let state = self.state.clone();
        let hook = name.to_string();
        let switch = cx.new(|cx| {
            Switch::new(enabled, cx).on_change(move |on, _, cx| {
                let hook = hook.clone();
                state.update(cx, |state, cx| state.set_hook(hook, on, cx));
            })
        });
        self.hooks.insert(name.to_string(), switch.clone());
        switch
    }

    pub(super) fn agents_page(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = *Theme::global(cx);
        let (setup, loaded) = self.setup(cx);
        let Some(setup) = setup else {
            if !loaded {
                return settings_skeleton(5);
            }
            return note("This core does not report the agent setup yet.", theme);
        };
        let (mcp_status, mcp_clients, mcp_busy, setup_busy) = {
            let app = self.state.read(cx);
            (
                app.mcp_status().cloned(),
                app.mcp_clients().map(<[McpClient]>::to_vec).unwrap_or_default(),
                app.mcp_busy(),
                app.setup_busy(),
            )
        };
        let enabled = !setup_busy;
        let view = cx.entity().downgrade();
        let mut column = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(SETTINGS_SECTION_GAP));

        // 1. Command line
        let cli = setup.cli.clone().unwrap_or_else(|| CliInstall {
            path: setup.polterware_path.clone(),
            state: if setup.polterware_path.is_empty() {
                "missing".into()
            } else {
                "linked".into()
            },
            ..Default::default()
        });
        let cli_state = CliState::from_wire(&cli.state);
        let mut cli_trailing = div()
            .flex()
            .items_center()
            .gap(px(theme.space_2))
            .child(chip(cli_state.label(), cli_tone(cli_state), cx));
        if let Some(label) = cli_state.action_label() {
            cli_trailing = cli_trailing.child(dim_button(
                "settings-link-cli",
                label,
                ButtonKind::Secondary,
                enabled,
                gated(enabled, view.clone(), |this, cx| {
                    this.apply_setup(
                        "link_cli",
                        "",
                        "polterware now runs this app's core.",
                        cx,
                    );
                }),
                cx,
            ));
        }
        column = column.child(settings_section(
            Icon::SquareTerminal,
            TileTone::Execution,
            "Command line",
            "Agents read and write project state by running polterware in their shell.",
            None,
            settings_row(
                div().font_family(theme.font_mono).child("polterware"),
                text_or_none(&cli_description(&cli)),
                cli_trailing,
                cx,
            ),
            cx,
        ));

        // 2. Skill
        let install_all = skills_need_install(&setup.skills).then(|| {
            dim_button(
                "settings-install-all",
                "Install for all",
                ButtonKind::Secondary,
                enabled,
                gated(enabled, view.clone(), |this, cx| {
                    this.apply_setup(
                        "install_skill",
                        "",
                        "Skill installed in every folder.",
                        cx,
                    );
                }),
                cx,
            )
        });
        let mut skills = div().flex().flex_col();
        for skill in &setup.skills {
            let dir = skill.dir.clone();
            let skill_state = InstallState::from_wire(&skill.state);
            let readers = skill_readers(skill, &setup.agents);
            let names: Vec<String> = readers.iter().map(|agent| (*agent).clone()).collect();
            let mut trailing = div()
                .flex()
                .items_center()
                .gap(px(theme.space_2))
                .child(chip(skill_state.label(), install_tone(skill_state), cx));
            if let Some(action) = skill_state.action_label().filter(|_| !skill.extra) {
                let key = skill.agents.first().cloned().unwrap_or_else(|| dir.clone());
                trailing = trailing.child(dim_button(
                    SharedString::from(format!("settings-skill-{dir}")),
                    action,
                    ButtonKind::Secondary,
                    enabled,
                    gated(enabled, view.clone(), move |this, cx| {
                        this.apply_setup("install_skill", &key, "Skill installed.", cx);
                    }),
                    cx,
                ));
            }
            if skill_state != InstallState::Missing {
                let dir = dir.clone();
                trailing = trailing.child(dim_button(
                    SharedString::from(format!("settings-skill-remove-{dir}")),
                    "Remove",
                    ButtonKind::Ghost,
                    enabled,
                    gated(enabled, view.clone(), move |this, cx| {
                        this.apply_setup("remove_skill", &dir, "Skill removed.", cx);
                    }),
                    cx,
                ));
            }
            let mut avatars = div().flex().items_center().gap(px(2.0));
            for agent in readers.iter().take(6) {
                avatars = avatars.child(agent_avatar(agent, "", 18.0));
            }
            let readers_line = folder_agents_label(&names);
            let shared_has_it = setup.skills.iter().any(|other| {
                !other.extra
                    && InstallState::from_wire(&other.state) != InstallState::Missing
                    && skill
                        .agents
                        .iter()
                        .any(|agent| other.agents.contains(agent))
            });
            let description = if skill.extra && shared_has_it {
                format!("A second copy: {readers_line} also reads ~/.agents/skills, which has it.")
            } else if skill.extra {
                format!(
                    "{readers_line}'s own folder: a copy in ~/.agents/skills serves it with the others."
                )
            } else {
                format!("Read by {readers_line}.")
            };
            skills = skills.child(settings_row(
                div()
                    .flex()
                    .items_center()
                    .gap(px(theme.space_2))
                    .child(avatars)
                    .child(
                        div()
                            .font_family(theme.font_mono)
                            .child(SharedString::from(home_relative(&skill.dir))),
                    ),
                Some(SharedString::from(description)),
                trailing,
                cx,
            ));
        }
        column = column.child(settings_section(
            Icon::BookOpen,
            TileTone::Knowledge,
            "Skill",
            "Teaches agents how to read the brief, Rules, and Work cards with polterware. Most of them read ~/.agents/skills, so one copy there serves them all; Claude Code and Antigravity read their own folders.",
            install_all,
            skills,
            cx,
        ));

        // 3. Claude Code plugin
        let plugin = setup.plugin.clone().unwrap_or_else(|| ClaudePlugin {
            dir: setup.marketplace_dir.clone(),
            state: if setup.claude_path.is_empty() {
                "no_claude".into()
            } else if !setup.plugin_installed {
                "not_installed".into()
            } else if setup.plugin_version != setup.embedded_version {
                "outdated".into()
            } else if !setup.plugin_enabled {
                "disabled".into()
            } else {
                "current".into()
            },
            version: setup.plugin_version.clone(),
            embedded_version: setup.embedded_version.clone(),
            enabled: setup.plugin_enabled,
            problem: setup.problem.clone(),
        });
        let plugin_state = PluginState::from_wire(&plugin.state);
        let mut plugin_trailing = div()
            .flex()
            .items_center()
            .gap(px(theme.space_2))
            .child(chip(plugin_state.label(), plugin_tone(plugin_state), cx));
        if let Some(label) = plugin_state.action_label() {
            let (action, done, kind) = if plugin_state == PluginState::Current {
                (
                    "remove_plugin",
                    "Claude Code plugin removed.",
                    ButtonKind::Ghost,
                )
            } else {
                (
                    "install_plugin",
                    "Claude Code plugin installed.",
                    ButtonKind::Secondary,
                )
            };
            plugin_trailing = plugin_trailing.child(dim_button(
                "settings-claude-plugin",
                label,
                kind,
                enabled,
                gated(enabled, view.clone(), move |this, cx| {
                    this.apply_setup(action, "", done, cx);
                }),
                cx,
            ));
        }
        if matches!(plugin_state, PluginState::Outdated | PluginState::Disabled) {
            plugin_trailing = plugin_trailing.child(dim_button(
                "settings-claude-plugin-remove",
                "Remove",
                ButtonKind::Ghost,
                enabled,
                gated(enabled, view.clone(), move |this, cx| {
                    this.apply_setup("remove_plugin", "", "Claude Code plugin removed.", cx);
                }),
                cx,
            ));
        }
        column = column.child(settings_section(
            Icon::Plug,
            TileTone::Integration,
            "Claude Code plugin",
            "Bundles the polter skill and session hooks for Claude Code, installed from this app's local marketplace.",
            None,
            settings_row(
                div()
                    .font_family(theme.font_mono)
                    .child(SharedString::from("polterware")),
                text_or_none(&plugin_description(&plugin)),
                plugin_trailing,
                cx,
            ),
            cx,
        ));

        // 4. MCP server
        column = column.child(self.mcp_section(
            mcp_status.as_ref(),
            &mcp_clients,
            mcp_busy,
            theme,
            cx,
        ));

        // 5. Session hooks
        let mut hook_body = div().flex().flex_col();
        if setup.session_hooks.is_empty() {
            hook_body = hook_body.child(settings_row(
                "No agent here has session hooks",
                None,
                div(),
                cx,
            ));
        }
        for hook in &setup.session_hooks {
            let toggle = self.session_hook_switch(&hook.agent, hook.on, cx);
            let mut trailing = div().flex().items_center().gap(px(theme.space_2));
            if hook_points_elsewhere(hook) {
                let agent = hook.agent.clone();
                trailing = trailing.child(dim_button(
                    SharedString::from(format!("settings-point-hook-{agent}")),
                    "Point to this app",
                    ButtonKind::Secondary,
                    enabled,
                    gated(enabled, view.clone(), move |this, cx| {
                        this.apply_setup(
                            "hook_on",
                            &agent,
                            "The hook runs this app's core.",
                            cx,
                        );
                    }),
                    cx,
                ));
            }
            let selector = format!("settings-hook-{}", hook.agent);
            trailing = trailing.child(
                div()
                    .debug_selector(move || selector)
                    .when(!enabled, |row| row.opacity(0.45))
                    .child(toggle),
            );
            hook_body = hook_body.child(settings_row(
                div()
                    .flex()
                    .items_center()
                    .gap(px(theme.space_2))
                    .child(agent_avatar(&hook.agent, "", 20.0))
                    .child(agent_label(&hook.agent)),
                Some(SharedString::from(match hook_note(&hook.agent) {
                    Some(note) => format!("{} · {note}", home_relative(&hook.settings)),
                    None => home_relative(&hook.settings),
                })),
                trailing,
                cx,
            ));
        }
        for hook in &setup.hooks {
            let switch = self.hook_switch(&hook.name, hook.enabled, cx);
            let selector = format!("settings-hook-switch-{}", hook.name);
            hook_body = hook_body.child(settings_row(
                hook.label.clone(),
                text_or_none(&hook.note),
                div()
                    .debug_selector(move || selector)
                    .when(!enabled, |row| row.opacity(0.45))
                    .child(switch),
                cx,
            ));
        }
        column = column.child(settings_section(
            Icon::Webhook,
            TileTone::Integration,
            "Session hooks",
            "At the start of each session the agent reads the project status from polterware. Each agent keeps its hooks in its own file, and the switches below control what the hooks emit.",
            None,
            hook_body,
            cx,
        ));

        column.into_any_element()
    }

    fn mcp_section(
        &self,
        status: Option<&McpStatus>,
        clients: &[McpClient],
        busy: bool,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let running = status.is_some_and(|status| status.running);
        let state = self.state.clone();
        let view = cx.entity().downgrade();
        let mono = |text: String| {
            div()
                .font_family(theme.font_mono)
                .text_size(px(theme.font_size_xs))
                .text_color(theme.color_text_secondary)
                .child(SharedString::from(text))
        };
        let status_chip = match status {
            None => chip("Checking", StatusTone::Muted, cx),
            Some(_) if running => chip("Running", StatusTone::Ok, cx),
            Some(_) => chip("Stopped", StatusTone::Muted, cx),
        };
        let can_toggle = !busy && (running || status.is_some());
        let lifecycle = dim_button(
            if running {
                "settings-mcp-stop"
            } else {
                "settings-mcp-start"
            },
            if running { "Stop" } else { "Start" },
            ButtonKind::Secondary,
            can_toggle,
            gated(can_toggle, view.clone(), move |this, cx| {
                this.state.update(cx, |state, cx| {
                    if running {
                        state.stop_mcp(cx);
                    } else {
                        state.start_mcp(cx);
                    }
                });
            }),
            cx,
        );
        let mut rows = div()
            .flex()
            .flex_col()
            .child(settings_row(
                "Local MCP helper",
                None,
                div()
                    .flex()
                    .items_center()
                    .gap(px(theme.space_2))
                    .child(status_chip)
                    .child(lifecycle),
                cx,
            ))
            .child(settings_row(
                "Process",
                None,
                mono(
                    status
                        .and_then(|status| status.pid)
                        .map(|pid| format!("PID {pid}"))
                        .unwrap_or_else(|| "\u{2014}".into()),
                ),
                cx,
            ))
            .child(settings_row(
                "Database",
                None,
                div().max_w(px(260.0)).overflow_hidden().child(mono(truncate_path(
                    &home_relative(status.map(|status| status.db_path.as_str()).unwrap_or_default()),
                    56,
                ))),
                cx,
            ));
        for client in clients {
            let id = client.id.clone();
            let mut trailing = div()
                .flex()
                .items_center()
                .gap(px(theme.space_2))
                .child(chip(client.label(), client_tone(client), cx));
            if client.status != "not_installed" {
                let configured = client.status == "configured";
                trailing = trailing.child(dim_button(
                    SharedString::from(format!("settings-mcp-client-{}", client.id)),
                    if configured { "Remove" } else { "Set up" },
                    if configured {
                        ButtonKind::Ghost
                    } else {
                        ButtonKind::Secondary
                    },
                    !busy,
                    gated(!busy, view.clone(), move |this, cx| {
                        let id = id.clone();
                        this.state
                            .update(cx, |state, cx| state.set_mcp_client(id, !configured, cx));
                    }),
                    cx,
                ));
            }
            rows = rows.child(settings_row(
                div()
                    .flex()
                    .items_center()
                    .gap(px(theme.space_2))
                    .child(agent_avatar(&client.id, "", 20.0))
                    .child(client.name.clone()),
                text_or_none(&client.error),
                trailing,
                cx,
            ));
        }
        let command = status.map(|status| status.command.clone()).unwrap_or_default();
        let config = status
            .map(|status| status.cursor_config.clone())
            .unwrap_or_default();
        let (command_state, config_state) = (state.clone(), state);
        let has_command = !command.is_empty();
        let has_config = !config.is_empty();
        rows = rows.child(settings_row(
            "Connect a client",
            Some("Paste into your agent's MCP settings.".into()),
            div()
                .flex()
                .items_center()
                .gap(px(theme.space_2))
                .child(dim_button(
                    "settings-mcp-copy-command",
                    "Copy command",
                    ButtonKind::Ghost,
                    has_command,
                    Rc::new(move |_, cx| {
                        if has_command {
                            copy(&command_state, "Command", command.clone(), cx);
                        }
                    }),
                    cx,
                ))
                .child(dim_button(
                    "settings-mcp-copy-config",
                    "Copy Cursor config",
                    ButtonKind::Ghost,
                    has_config,
                    Rc::new(move |_, cx| {
                        if has_config {
                            copy(&config_state, "Cursor config", config.clone(), cx);
                        }
                    }),
                    cx,
                )),
            cx,
        ));
        settings_section(
            Icon::Plug,
            TileTone::Integration,
            "MCP server",
            "A local helper that lets MCP clients read and write this project through the core.",
            None,
            rows,
            cx,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_skills_folder_names_the_agents_here_that_read_it() {
        let shared = SkillFolder {
            dir: "/h/.agents/skills".into(),
            path: "/h/.agents/skills/polter/SKILL.md".into(),
            agents: vec!["codex".into(), "cursor".into(), "grok".into()],
            state: "current".into(),
            extra: false,
        };
        let extra = SkillFolder {
            dir: "/h/.cursor/skills".into(),
            path: "/h/.cursor/skills/polter/SKILL.md".into(),
            agents: vec!["cursor".into()],
            state: "outdated".into(),
            extra: true,
        };
        let present = vec!["codex".to_string(), "grok".to_string()];
        let names = |skill: &SkillFolder| {
            let readers: Vec<String> = skill_readers(skill, &present)
                .into_iter()
                .cloned()
                .collect();
            folder_agents_label(&readers)
        };
        assert_eq!(names(&shared), "Codex, Grok", "only the agents here");
        assert_eq!(names(&extra), "Cursor", "every reader when none is here");
        assert!(
            !skills_need_install(&[shared, extra]),
            "a second copy never asks to be installed"
        );
    }

    #[test]
    fn plugin_description_and_actions_follow_the_state() {
        let outdated = ClaudePlugin {
            dir: "/tmp/marketplace".into(),
            state: "outdated".into(),
            version: "0.9.0".into(),
            embedded_version: "1.0.0".into(),
            enabled: true,
            problem: String::new(),
        };
        assert_eq!(
            plugin_description(&outdated),
            "/tmp/marketplace · 0.9.0 behind 1.0.0"
        );
        assert_eq!(
            PluginState::from_wire(&outdated.state).action_label(),
            Some("Update")
        );
        assert_eq!(
            PluginState::from_wire("current").action_label(),
            Some("Remove")
        );
        assert_eq!(PluginState::from_wire("no_claude").action_label(), None);
    }

    #[test]
    fn a_long_path_keeps_its_end() {
        assert_eq!(truncate_path("", 56), "\u{2014}");
        assert_eq!(truncate_path("/a/b", 56), "/a/b");
        let long = format!("/{}", "x".repeat(80));
        let short = truncate_path(&long, 56);
        assert_eq!(short.chars().count(), 56);
        assert!(short.starts_with('\u{2026}'));
    }
}
