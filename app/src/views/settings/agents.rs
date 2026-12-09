//! Machine-wide agent settings and the shared controls for the Agents page.
//! The settings dialog keeps the CLI and MCP helper; the page holds agent configuration.

use std::rc::Rc;

use gpui::{
    AnyElement, App, AppContext as _, ClipboardItem, Context, Entity, IntoElement, SharedString,
    WeakEntity, Window, div, prelude::*, px,
};
use polterware_ui::bots::agent_avatar;
use polterware_ui::button::{Button, ButtonKind, ButtonSize, button};
use polterware_ui::chip::chip;
use polterware_ui::icon_tile::TileTone;
use polterware_ui::icons::Icon;
use polterware_ui::patterns::SETTINGS_SECTION_GAP;
use polterware_ui::skeleton::{SkeletonLayout, page_skeleton};
use polterware_ui::switch::Switch;
use polterware_ui::theme::{StatusTone, Theme};
use polterware_ui::toast::ToastTone;

use super::SettingsView;
use crate::contracts::{
    AgentKnowledge, AgentSetup, ClaudePlugin, CliInstall, HookSwitch, KnowledgeSwitch, SessionHook,
    SkillFolder,
};
use crate::mcp::McpStatus;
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

/// An agent's MCP client as `GetAgentSetup` reports it (`AgentKnowledge.mcp_state`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum McpState {
    Configured,
    Elsewhere,
    NotConfigured,
    NotInstalled,
    Unsupported,
    Unknown,
}

impl McpState {
    pub fn from_wire(value: &str) -> Self {
        match value {
            "configured" => Self::Configured,
            "configured_other" => Self::Elsewhere,
            "not_configured" => Self::NotConfigured,
            "not_installed" => Self::NotInstalled,
            "unsupported" => Self::Unsupported,
            _ => Self::Unknown,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Configured => "Set up",
            Self::Elsewhere => "Points elsewhere",
            Self::NotConfigured => "Not set up",
            Self::NotInstalled => "Not installed",
            Self::Unsupported => "No MCP client",
            Self::Unknown => "Unknown",
        }
    }

    /// The action offered and whether it sets the client up (else it removes it).
    pub fn action(self) -> Option<(&'static str, bool)> {
        match self {
            Self::Configured => Some(("Remove", false)),
            Self::Elsewhere | Self::NotConfigured => Some(("Set up", true)),
            Self::NotInstalled | Self::Unsupported | Self::Unknown => None,
        }
    }

    fn tone(self) -> StatusTone {
        match self {
            Self::Configured => StatusTone::Ok,
            Self::Elsewhere => StatusTone::Warn,
            _ => StatusTone::Muted,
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

fn matches_agent_search(agent: &str, query: &str) -> bool {
    let query = query.trim().to_lowercase();
    agent.to_lowercase().contains(&query) || agent_label(agent).to_lowercase().contains(&query)
}

fn level_summary(level: &str) -> &'static str {
    match level {
        "spec" => "spec · card required",
        "context" => "context",
        _ => "off",
    }
}

/// The agents split into those on this machine and those that are not, each in the core's order.
pub fn order_agents(knowledge: &[AgentKnowledge]) -> (Vec<&AgentKnowledge>, Vec<&AgentKnowledge>) {
    knowledge.iter().partition(|agent| agent.present)
}

/// One knowledge switch as its row draws it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SwitchRow {
    pub name: String,
    pub label: String,
    pub note: String,
    pub on: bool,
    pub supported: bool,
}

/// A switch's row: an unsupported one is off and says so, a supported one carries the hook's
/// note from the global switch of the same name.
pub fn switch_row(agent: &str, switch: &KnowledgeSwitch, hooks: &[HookSwitch]) -> SwitchRow {
    let note = if switch.supported {
        hooks
            .iter()
            .find(|hook| hook.name == switch.name)
            .map(|hook| hook.note.clone())
            .unwrap_or_default()
    } else {
        format!("Not supported by {}", agent_label(agent))
    };
    SwitchRow {
        name: switch.name.clone(),
        label: if switch.label.is_empty() {
            switch.name.clone()
        } else {
            switch.label.clone()
        },
        note,
        on: switch.supported && switch.on,
        supported: switch.supported,
    }
}

/// The skills folder an agent reads: the one Polterware installs into, else a second copy.
pub fn skill_folder_for<'a>(agent: &str, skills: &'a [SkillFolder]) -> Option<&'a SkillFolder> {
    let reads = |skill: &&SkillFolder| skill.agents.iter().any(|reader| reader == agent);
    skills
        .iter()
        .filter(reads)
        .find(|skill| !skill.extra)
        .or_else(|| skills.iter().find(reads))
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
) -> polterware_ui::Handler {
    let f = Rc::new(f);
    Rc::new(move |_, app| {
        let view = view.clone();
        let f = f.clone();
        app.defer(move |app| {
            if let Some(view) = view.upgrade() {
                view.update(app, |this, cx| f(this, cx));
            }
        });
    })
}

fn gated(
    enabled: bool,
    view: WeakEntity<SettingsView>,
    f: impl Fn(&mut SettingsView, &mut Context<SettingsView>) + 'static,
) -> polterware_ui::Handler {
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
    on_click: polterware_ui::Handler,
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

/// A row's state chip and its actions, side by side.
fn trailing() -> gpui::Div {
    div().flex().items_center().gap(px(8.0))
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

    /// Puts a knowledge switch back where it was when its change is refused.
    fn revert_switch(&mut self, key: &str, on: bool, cx: &mut Context<Self>) {
        if let Some(toggle) = self.knowledge_switches.get(key) {
            toggle.update(cx, |switch, _| switch.set_on(!on));
        }
        cx.notify();
    }

    fn on_knowledge_switch(&mut self, agent: &str, name: &str, on: bool, cx: &mut Context<Self>) {
        let key = format!("{agent}/{name}");
        let supported = match self.state.read(cx).agent_setup() {
            Load::Ready(setup) => setup
                .agent_knowledge
                .iter()
                .find(|known| known.agent == agent)
                .and_then(|known| known.switches.iter().find(|switch| switch.name == name))
                .is_some_and(|switch| switch.supported),
            _ => false,
        };
        if !supported || self.state.read(cx).setup_busy() {
            self.revert_switch(&key, on, cx);
            return;
        }
        let (agent, name) = (agent.to_string(), name.to_string());
        self.state.update(cx, |state, cx| {
            state.set_agent_knowledge_switch(agent, name, on, cx);
        });
    }

    /// An agent's knowledge switch, made the first time it is listed and kept in step with the
    /// setup.
    fn knowledge_switch(
        &mut self,
        agent: &str,
        name: &str,
        on: bool,
        cx: &mut Context<Self>,
    ) -> Entity<Switch> {
        let key = format!("{agent}/{name}");
        if let Some(switch) = self.knowledge_switches.get(&key).cloned() {
            switch.update(cx, |switch, _| {
                if switch.is_on() != on {
                    switch.set_on(on);
                }
            });
            return switch;
        }
        let view = cx.entity().downgrade();
        let (agent_key, name_key) = (agent.to_string(), name.to_string());
        let switch = cx.new(move |cx| {
            Switch::new(on, cx).on_change(move |on, _, app| {
                let view = view.clone();
                let (agent_key, name_key) = (agent_key.clone(), name_key.clone());
                app.defer(move |app| {
                    if let Some(view) = view.upgrade() {
                        view.update(app, |this, cx| {
                            this.on_knowledge_switch(&agent_key, &name_key, on, cx)
                        });
                    }
                });
            })
        });
        self.knowledge_switches.insert(key, switch.clone());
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
        let (mcp_status, mcp_busy, setup_busy) = {
            let app = self.state.read(cx);
            (app.mcp_status().cloned(), app.mcp_busy(), app.setup_busy())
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
        let mut cli_trailing = trailing().child(chip(cli_state.label(), cli_tone(cli_state), cx));
        if let Some(label) = cli_state.action_label() {
            cli_trailing = cli_trailing.child(dim_button(
                "settings-link-cli",
                label,
                ButtonKind::Secondary,
                enabled,
                gated(enabled, view.clone(), |this, cx| {
                    this.apply_setup("link_cli", "", "polterware now runs this app's core.", cx);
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

        // 2. MCP helper
        column = column.child(self.mcp_section(mcp_status.as_ref(), mcp_busy, theme, cx));

        column.into_any_element()
    }

    pub(super) fn agent_route(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = *Theme::global(cx);
        let query = self.agent_search.read(cx).text().to_string();
        let (setup, loaded) = self.setup(cx);
        let content = if let Some(setup) = setup {
            let filtered: Vec<_> = setup
                .agent_knowledge
                .iter()
                .filter(|a| matches_agent_search(&a.agent, &query))
                .cloned()
                .collect();
            let (installed, missing) = order_agents(&filtered);
            let mut list = div()
                .w_full()
                .flex()
                .flex_col()
                .rounded(px(theme.radius_card))
                .border_1()
                .border_color(theme.color_border)
                .overflow_hidden();
            let count = installed.len();
            for (i, agent) in installed.iter().enumerate() {
                list = list.child(self.agent_card(
                    agent,
                    &setup,
                    i == 0,
                    i + 1 == count && missing.is_empty(),
                    cx,
                ));
            }
            if !missing.is_empty() {
                let mut avatars = div().flex().items_center().gap(px(2.0));
                for agent in missing.iter().take(8) {
                    avatars = avatars.child(agent_avatar(&agent.agent, "", 18.0));
                }
                let names = missing
                    .iter()
                    .map(|a| agent_label(&a.agent))
                    .collect::<Vec<_>>()
                    .join(", ");
                list = list.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(theme.space_2))
                        .px(px(16.0))
                        .py(px(theme.space_3))
                        .text_size(px(theme.font_size_xs))
                        .text_color(theme.color_text_muted)
                        .child(avatars)
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.0))
                                .truncate()
                                .child(format!("Not installed: {names}")),
                        ),
                );
            }
            if filtered.is_empty() {
                if setup.agent_knowledge.is_empty() {
                    note("This core does not report per-agent setup yet.", theme)
                } else {
                    note("No agents match", theme)
                }
            } else {
                list.into_any_element()
            }
        } else if !loaded {
            settings_skeleton(5)
        } else {
            note("Could not read agent setup.", theme)
        };
        polterware_ui::page_content(
            "agents-page",
            polterware_ui::patterns::toolbar(
                div(),
                div().w(px(200.0)).child(self.agent_search.clone()),
                cx,
            ),
            16.0,
            content,
            window,
            cx,
        )
    }

    /// One installed agent: its avatar and name, its level, and, opened, its knowledge switches
    /// and its skill, MCP client, session hook, and plugin (Claude Code's).
    fn agent_card(
        &mut self,
        known: &AgentKnowledge,
        setup: &AgentSetup,
        first: bool,
        last: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = *Theme::global(cx);
        let enabled = !self.state.read(cx).setup_busy();
        let mcp_busy = self.state.read(cx).mcp_busy();
        let view = cx.entity().downgrade();
        let agent = known.agent.clone();
        let name = agent_label(&agent);
        let mut rows = div().flex().flex_col();

        // Skill
        let skill_state = InstallState::from_wire(&known.skill_state);
        let folder = skill_folder_for(&agent, &setup.skills);
        let mut skill_trailing =
            trailing().child(chip(skill_state.label(), install_tone(skill_state), cx));
        if let Some(label) = skill_state.action_label() {
            let key = agent.clone();
            skill_trailing = skill_trailing.child(dim_button(
                SharedString::from(format!("settings-skill-{agent}")),
                label,
                ButtonKind::Secondary,
                enabled,
                gated(enabled, view.clone(), move |this, cx| {
                    this.apply_setup("install_skill", &key, "Skill installed.", cx);
                }),
                cx,
            ));
        }
        if let (Some(folder), true) = (folder, skill_state != InstallState::Missing) {
            let dir = folder.dir.clone();
            skill_trailing = skill_trailing.child(dim_button(
                SharedString::from(format!("settings-skill-remove-{agent}")),
                "Remove",
                ButtonKind::Ghost,
                enabled,
                gated(enabled, view.clone(), move |this, cx| {
                    this.apply_setup("remove_skill", &dir, "Skill removed.", cx);
                }),
                cx,
            ));
        }
        rows = rows.child(settings_row(
            "Skill",
            folder.map(|folder| SharedString::from(home_relative(&folder.dir))),
            skill_trailing,
            cx,
        ));

        // Claude Code's plugin
        if agent == "claude" {
            rows = rows.child(Self::plugin_row(view.clone(), setup, enabled, cx));
        }

        // MCP client
        let mcp_state = McpState::from_wire(&known.mcp_state);
        let mut mcp_trailing = trailing().child(chip(mcp_state.label(), mcp_state.tone(), cx));
        if let Some((label, configure)) = mcp_state.action() {
            let id = agent.clone();
            mcp_trailing = mcp_trailing.child(dim_button(
                SharedString::from(format!("settings-mcp-client-{agent}")),
                label,
                if configure {
                    ButtonKind::Secondary
                } else {
                    ButtonKind::Ghost
                },
                !mcp_busy,
                gated(!mcp_busy, view.clone(), move |this, cx| {
                    let id = id.clone();
                    this.state
                        .update(cx, |state, cx| state.set_mcp_client(id, configure, cx));
                }),
                cx,
            ));
        }
        rows = rows.child(settings_row("MCP client", None, mcp_trailing, cx));

        // Session hook
        if let Some(hook) = &known.session_hook {
            let (label, tone) = if hook_points_elsewhere(hook) {
                ("Points elsewhere", StatusTone::Warn)
            } else if hook.on {
                ("On", StatusTone::Ok)
            } else {
                ("Off", StatusTone::Muted)
            };
            let mut hook_trailing = trailing().child(chip(label, tone, cx));
            if hook_points_elsewhere(hook) {
                let key = agent.clone();
                hook_trailing = hook_trailing.child(dim_button(
                    SharedString::from(format!("settings-point-hook-{agent}")),
                    "Point to this app",
                    ButtonKind::Secondary,
                    enabled,
                    gated(enabled, view.clone(), move |this, cx| {
                        this.apply_setup("hook_on", &key, "The hook runs this app's core.", cx);
                    }),
                    cx,
                ));
            }
            rows = rows.child(settings_row(
                "Session hook",
                Some(SharedString::from(match hook_note(&agent) {
                    Some(note) => format!("{} · {note}", home_relative(&hook.settings)),
                    None => home_relative(&hook.settings),
                })),
                hook_trailing,
                cx,
            ));
        }

        let mut switches = div()
            .w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(theme.space_3));
        for switch in &known.switches {
            let row = switch_row(&agent, switch, &setup.hooks);
            let toggle = self.knowledge_switch(&agent, &row.name, row.on, cx);
            switches = switches.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(theme.space_1))
                    .when(!row.supported || !enabled, |d| d.opacity(0.45))
                    .child(
                        div()
                            .text_size(px(theme.font_size_xs))
                            .text_color(theme.color_text_secondary)
                            .child(row.name),
                    )
                    .child(toggle),
            );
        }
        let open = self.agent_open.contains(&agent);
        let mut levels = div()
            .flex()
            .items_center()
            .gap(px(2.0))
            .p(px(2.0))
            .rounded_full()
            .bg(theme.color_surface_subtle)
            .border_1()
            .border_color(theme.color_border);
        for (value, label) in [("off", "Off"), ("context", "Context"), ("spec", "Spec")] {
            let key = agent.clone();
            levels = levels.child(
                button(
                    SharedString::from(format!("agent-level-{agent}-{value}")),
                    label.to_string(),
                    if known.level == value {
                        ButtonKind::Secondary
                    } else {
                        ButtonKind::Ghost
                    },
                    gated(enabled, view.clone(), move |this, cx| {
                        if value == "off" {
                            this.agent_open.remove(&key);
                        }
                        this.state.update(cx, |state, cx| {
                            state.set_agent_level(key.clone(), value.to_string(), cx)
                        });
                    }),
                    cx,
                )
                .size(ButtonSize::Sm),
            );
        }
        let key = agent.clone();
        let toggle = Button::new(
            SharedString::from(format!("agent-toggle-{agent}")),
            ButtonKind::Ghost,
        )
        .size(ButtonSize::Icon)
        .icon(if open {
            Icon::ChevronDown
        } else {
            Icon::ChevronRight
        })
        .tooltip(if open { "Collapse" } else { "Expand" })
        .on_click(move |_, cx| {
            if let Some(view) = view.upgrade() {
                view.update(cx, |this, cx| {
                    if !this.agent_open.remove(&key) {
                        this.agent_open.insert(key.clone());
                    }
                    cx.notify();
                });
            }
        });
        let head = div()
            .id(SharedString::from(format!("agent-row-{agent}")))
            .w_full()
            .px(px(16.0))
            .py(px(theme.space_3))
            .flex()
            .items_center()
            .gap(px(theme.space_3))
            .when(first, |d| d.rounded_t(px(theme.radius_card)))
            .when(last && !open, |d| d.rounded_b(px(theme.radius_card)))
            .hover(|style| style.bg(theme.color_surface_hover))
            .child(div().flex_none().child(agent_avatar(&agent, "", 20.0)))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .whitespace_nowrap()
                            .truncate()
                            .text_size(px(theme.font_size_sm))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .child(name),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(theme.font_size_xs))
                            .text_color(theme.color_text_muted)
                            .child(level_summary(&known.level)),
                    ),
            )
            .child(div().flex_none().child(levels))
            .child(div().flex_none().child(toggle));
        let mut body = div()
            .w_full()
            .flex()
            .flex_col()
            .when(!last, |d| {
                d.border_b(px(1.0)).border_color(theme.color_border)
            })
            .child(head);
        if open && known.level != "off" {
            let title = |text: &'static str| {
                div()
                    .text_size(px(theme.font_size_xs))
                    .text_color(theme.color_text_muted)
                    .child(text)
            };
            let mut details = div()
                .w_full()
                .pl(px(48.0))
                .pr(px(16.0))
                .pb(px(theme.space_3))
                .flex()
                .flex_col()
                .gap(px(theme.space_2))
                .child(title("KNOWLEDGE"))
                .child(switches)
                .child(div().w_full().h(px(1.0)).bg(theme.color_border))
                .child(title("SETUP"))
                .child(rows);
            if known.level == "spec" {
                let message = if known.guard == "unsupported" {
                    "Guard unsupported for this agent"
                } else if known.guard == "installed" {
                    "Guard installed: edits without a claimed card task are blocked."
                } else {
                    "Guard not installed"
                };
                details = details.child(
                    div()
                        .text_size(px(theme.font_size_xs))
                        .text_color(theme.color_text_muted)
                        .child(message),
                );
            }
            body = body.child(details);
        }
        body.into_any_element()
    }

    /// Claude Code's plugin: its state and the action that installs, updates, enables, or
    /// removes it.
    fn plugin_row(
        view: WeakEntity<SettingsView>,
        setup: &AgentSetup,
        enabled: bool,
        cx: &App,
    ) -> AnyElement {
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
        let mut plugin_trailing =
            trailing().child(chip(plugin_state.label(), plugin_tone(plugin_state), cx));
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
                gated(enabled, view, move |this, cx| {
                    this.apply_setup("remove_plugin", "", "Claude Code plugin removed.", cx);
                }),
                cx,
            ));
        }
        settings_row(
            "Plugin",
            Some(SharedString::from(plugin_description(&plugin))),
            plugin_trailing,
            cx,
        )
    }

    fn mcp_section(
        &self,
        status: Option<&McpStatus>,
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
        let command = status
            .map(|status| status.command.clone())
            .unwrap_or_default();
        let config = status
            .map(|status| status.cursor_config.clone())
            .unwrap_or_default();
        let (command_state, config_state) = (state.clone(), state);
        let has_command = !command.is_empty();
        let has_config = !config.is_empty();
        let process = status
            .and_then(|status| status.pid)
            .map(|pid| format!("PID {pid}"))
            .unwrap_or_else(|| "\u{2014}".into());
        let database = truncate_path(
            &home_relative(
                status
                    .map(|status| status.db_path.as_str())
                    .unwrap_or_default(),
            ),
            56,
        );
        let rows = div()
            .flex()
            .flex_col()
            .child(settings_row(
                "Local MCP helper",
                None,
                trailing()
                    .child(mono(process))
                    .child(status_chip)
                    .child(lifecycle),
                cx,
            ))
            .child(settings_row(
                "Database",
                None,
                div()
                    .max_w(px(260.0))
                    .overflow_hidden()
                    .child(mono(database)),
                cx,
            ))
            .child(settings_row(
                "Connect a client",
                Some("Paste into your agent's MCP settings.".into()),
                trailing()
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
            "MCP helper",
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

    fn agent(name: &str, present: bool) -> AgentKnowledge {
        AgentKnowledge {
            agent: name.into(),
            present,
            ..Default::default()
        }
    }

    #[test]
    fn search_matches_agent_id_and_display_name() {
        assert!(matches_agent_search("claude", "CLAUDE"));
        assert!(matches_agent_search("gemini", " cli "));
        assert!(matches_agent_search("codex", ""));
        assert!(!matches_agent_search("codex", "claude"));
    }

    #[test]
    fn guidance_summary_names_card_requirement() {
        assert_eq!(level_summary("spec"), "spec · card required");
        assert_eq!(level_summary("context"), "context");
        assert_eq!(level_summary("off"), "off");
    }

    #[test]
    fn installed_agents_come_first_in_the_core_order() {
        let all = vec![
            agent("cursor", false),
            agent("claude", true),
            agent("gemini", false),
            agent("codex", true),
        ];
        let (installed, missing) = order_agents(&all);
        let names =
            |list: &[&AgentKnowledge]| list.iter().map(|a| a.agent.clone()).collect::<Vec<_>>();
        assert_eq!(names(&installed), ["claude", "codex"]);
        assert_eq!(names(&missing), ["cursor", "gemini"]);
    }

    #[test]
    fn a_switch_row_says_why_an_unsupported_switch_is_off() {
        let hooks = vec![HookSwitch {
            name: "lint".into(),
            label: "Lint".into(),
            note: "Runs after each edit.".into(),
            enabled: true,
        }];
        let supported = KnowledgeSwitch {
            name: "lint".into(),
            label: "Lint after edits".into(),
            supported: true,
            on: true,
            installed: true,
        };
        let row = switch_row("codex", &supported, &hooks);
        assert!(row.on && row.supported);
        assert_eq!(row.note, "Runs after each edit.");
        assert_eq!(row.label, "Lint after edits");

        let unsupported = KnowledgeSwitch {
            name: "stop".into(),
            label: String::new(),
            supported: false,
            on: true,
            installed: false,
        };
        let row = switch_row("cursor", &unsupported, &hooks);
        assert!(!row.on && !row.supported, "an unsupported switch shows off");
        assert_eq!(row.note, "Not supported by Cursor");
        assert_eq!(row.label, "stop", "the name stands in for a missing label");
    }

    #[test]
    fn the_mcp_state_picks_the_action() {
        assert_eq!(
            McpState::from_wire("configured").action(),
            Some(("Remove", false))
        );
        assert_eq!(
            McpState::from_wire("configured_other").action(),
            Some(("Set up", true))
        );
        assert_eq!(
            McpState::from_wire("not_configured").action(),
            Some(("Set up", true))
        );
        assert_eq!(McpState::from_wire("unsupported").action(), None);
        assert_eq!(McpState::from_wire("anything").label(), "Unknown");
    }

    #[test]
    fn an_agent_reads_the_installed_skills_folder_before_a_second_copy() {
        let folder = |dir: &str, agents: &[&str], extra: bool| SkillFolder {
            dir: dir.into(),
            path: format!("{dir}/polter/SKILL.md"),
            agents: agents.iter().map(|a| a.to_string()).collect(),
            state: "current".into(),
            extra,
        };
        let skills = vec![
            folder("/h/.cursor/skills", &["cursor"], true),
            folder("/h/.agents/skills", &["codex", "cursor"], false),
        ];
        assert_eq!(
            skill_folder_for("cursor", &skills).map(|s| s.dir.as_str()),
            Some("/h/.agents/skills")
        );
        assert_eq!(skill_folder_for("claude", &skills), None);
        let only_extra = vec![folder("/h/.cursor/skills", &["cursor"], true)];
        assert_eq!(
            skill_folder_for("cursor", &only_extra).map(|s| s.dir.as_str()),
            Some("/h/.cursor/skills")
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
