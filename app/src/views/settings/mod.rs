//! Settings (`SettingsView` in `@polterware/feature-settings`): the one settings dialog over
//! the page, polterware-ui's [`settings_dialog`], titled by its scope. Project settings (the
//! sidebar's footer) has General and Danger zone under the Project
//! group; App settings (the sidebar footer, on every screen) has the Agents group (the
//! machine-wide Command line and MCP helper, since agent setup is the Agents page's) and the App
//! group (Shortcuts, Appearance, Local core, Danger zone). The panel's heading is `Group / Label`, the
//! App group's only its label. The rail's search finds the settings of the open scope, the
//! shortcuts, and the CLI's commands, and a result opens its page.
//!
//! It opens and closes on the dialog's motion ([`DialogPresence`]), drawing the page it showed
//! while it leaves. A press on the scrim, Close, or Escape closes it. Archive project and Reset
//! local store ask first, in a confirmation over it; the menus its selects open hang over the
//! whole dialog ([`SettingsDialog::overlay`]).

mod agents;
mod app_pages;
mod project;

use std::collections::BTreeMap;
use std::rc::Rc;

use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, FocusHandle, IntoElement, Render,
    SharedString, Subscription, Window, div, prelude::*, px,
};
use polterware_ui::patterns::{
    ConfirmDialog, DialogPresence, SettingsNavItem, SettingsSearchEntry, modal_layer,
    settings_dialog, settings_group_gap, window_layer,
};
use polterware_ui::switch::Switch;
use polterware_ui::text_input::{FieldSize, TextInput};
use polterware_ui::theme::Theme;

use super::picker::Picker;
use crate::shortcuts;
use crate::state::{AppState, SettingsScope, SettingsTab};

/// A question the dialog asks before a destructive action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ask {
    ArchiveProject,
    ResetStore,
}

pub struct SettingsView {
    state: Entity<AppState>,
    presence: DialogPresence,
    /// The tab drawn: the open one, or the last one while the dialog leaves.
    shown: SettingsTab,
    search: Entity<TextInput>,
    // General.
    name: Entity<TextInput>,
    description: Entity<TextInput>,
    /// The project and settings General's fields were filled from.
    general_for: Option<(String, String, String)>,
    agents_sync: Entity<Switch>,
    // Danger zones.
    ask: Option<Ask>,
    /// The confirmation's motion, and what it asked while it leaves.
    ask_presence: DialogPresence,
    ask_shown: Option<Ask>,
    ask_focus: FocusHandle,
    ask_focus_due: bool,
    // Agents.
    /// One switch per agent and knowledge switch, keyed `agent/name`.
    knowledge_switches: BTreeMap<String, Entity<Switch>>,
    agent_search: Entity<TextInput>,
    agent_open: std::collections::HashSet<String>,
    // App.
    transparency: Entity<Switch>,
    auto_start: Entity<Switch>,
    idle_picker: Picker,
    quit_picker: Picker,
    /// The shortcut being recorded, and the interceptor that hears its keys.
    recording: Option<(&'static str, Subscription)>,
}

impl SettingsView {
    pub fn new(state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let view = cx.entity().downgrade();
        let search = cx.new(|cx| {
            TextInput::new(cx)
                .placeholder("Search settings")
                .size(FieldSize::Sm)
                .pill()
        });
        cx.observe(&search, |_, _, cx| cx.notify()).detach();
        let agent_search = cx.new({
            let view = view.clone();
            move |cx| {
                TextInput::new(cx)
                    .placeholder("Search agents\u{2026}")
                    .pill()
                    .on_cancel({
                        let view = view.clone();
                        move |window, cx| {
                            let view = view.clone();
                            window.defer(cx, move |_, cx| {
                                if let Some(view) = view.upgrade() {
                                    view.update(cx, |this, cx| {
                                        this.agent_search
                                            .update(cx, |input, cx| input.set_text("", cx));
                                        cx.notify();
                                    });
                                }
                            });
                        }
                    })
            }
        });
        cx.observe(&agent_search, |_, _, cx| cx.notify()).detach();
        let name = cx.new(|cx| TextInput::new(cx).size(FieldSize::Md));
        let description = cx.new(|cx| TextInput::new(cx).multiline());
        cx.observe(&name, |_, _, cx| cx.notify()).detach();
        cx.observe(&description, |_, _, cx| cx.notify()).detach();
        let sync_view = view.clone();
        let agents_sync = cx.new(|cx| {
            Switch::new(false, cx).on_change(move |on, _, cx| {
                let _ = sync_view.update(cx, |this, cx| {
                    this.state
                        .update(cx, |state, cx| state.set_agents_sync(on, cx));
                });
            })
        });
        let app = state.read(cx);
        let (reduce, auto) = (app.reduce_transparency(), app.core_prefs().auto_start);
        let transparency_state = state.clone();
        let transparency = cx.new(|cx| {
            Switch::new(reduce, cx).on_change(move |on, _, cx| {
                transparency_state.update(cx, |state, cx| {
                    state.set_reduce_transparency(on);
                    cx.notify();
                });
            })
        });
        let start_state = state.clone();
        let auto_start = cx.new(|cx| {
            Switch::new(auto, cx).on_change(move |on, _, cx| {
                start_state.update(cx, |state, cx| {
                    state.set_core_auto_start(on);
                    cx.notify();
                });
            })
        });
        cx.observe(&state, |_, _, cx| cx.notify()).detach();
        let _ = window;
        Self {
            state,
            presence: DialogPresence::new(),
            shown: SettingsTab::General,
            search,
            name,
            description,
            general_for: None,
            agents_sync,
            ask: None,
            ask_presence: DialogPresence::new(),
            ask_shown: None,
            ask_focus: cx.focus_handle(),
            ask_focus_due: false,
            knowledge_switches: BTreeMap::new(),
            agent_search,
            agent_open: std::collections::HashSet::new(),
            transparency,
            auto_start,
            idle_picker: Picker::new(cx),
            quit_picker: Picker::new(cx),
            recording: None,
        }
    }

    /// Whether a field, a menu, or a dialog of its own holds the keys: C and N stay its.
    pub fn is_open(&self) -> bool {
        self.presence.is_open()
    }

    /// Follows the state's open tab: opens, changes page, or leaves.
    fn sync_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let tab = self.state.read(cx).settings_tab();
        match tab {
            Some(tab) => {
                if !self.presence.is_open() {
                    self.presence.set_open(true);
                    self.search.update(cx, |field, cx| field.set_text("", cx));
                }
                if tab != self.shown {
                    self.leave_page(cx);
                    self.shown = tab;
                }
            }
            None => {
                if self.presence.is_open() {
                    self.presence.set_open(false);
                    self.leave_page(cx);
                    self.ask = None;
                    window.blur();
                }
            }
        }
    }

    /// What a page leaves behind when another one opens: its menus, its recording, its peek.
    fn leave_page(&mut self, cx: &mut Context<Self>) {
        for picker in [&self.idle_picker, &self.quit_picker] {
            picker.close(cx);
        }
        self.recording = None;
    }

    fn select(&mut self, tab: SettingsTab, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            state.open_settings(tab, cx);
            cx.notify();
        });
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            state.close_settings();
            cx.notify();
        });
    }

    fn ask(&mut self, ask: Ask, cx: &mut Context<Self>) {
        self.ask = Some(ask);
        self.ask_focus_due = true;
        cx.notify();
    }

    fn answer(&mut self, cx: &mut Context<Self>) {
        let Some(ask) = self.ask.take() else {
            return;
        };
        self.state.update(cx, |state, cx| {
            match ask {
                Ask::ArchiveProject => state.archive_open_project(cx),
                Ask::ResetStore => state.reset_local_store(cx),
            }
            cx.notify();
        });
    }

    /// The settings the rail's search finds in `scope` (`SETTINGS_SEARCH_ENTRIES` and
    /// `dynamicSettingsEntries`).
    fn search_entries(scope: SettingsScope) -> Vec<SettingsSearchEntry> {
        let entry = |tab: SettingsTab, section: &str, label: &str| {
            SettingsSearchEntry::new(tab.id(), label.to_string()).section(section.to_string())
        };
        let mut entries = vec![
            entry(SettingsTab::General, "Project", "Project")
                .keywords("name description project id"),
            entry(SettingsTab::General, "AGENTS.md", "AGENTS.md sync")
                .keywords("agents md sync generated block rules structure export"),
            entry(SettingsTab::ProjectDanger, "Danger zone", "Archive project")
                .description("Hide this project from the switcher. Local data stays in SQLite.")
                .keywords("project archive"),
            entry(SettingsTab::Agents, "Command line", "Command line")
                .description(
                    "Agents read and write project state by running polterware in their shell.",
                )
                .keywords("cli polterware path link install shell"),
            entry(SettingsTab::Agents, "MCP helper", "MCP helper")
                .description("Start or stop the local MCP helper agents connect to.")
                .keywords("agents mcp helper server process database copy command cursor config"),
            entry(SettingsTab::Appearance, "Appearance", "App icon")
                .description("Choose the Haunt icon shown in the Dock and Finder on macOS.")
                .keywords("appearance icon dock default ice fire"),
            entry(SettingsTab::Appearance, "Appearance", "Reduce transparency")
                .description("Use a solid fill instead of the macOS frosted title bar and sidebar.")
                .keywords("appearance glass vibrancy"),
            entry(SettingsTab::LocalCore, "Local core", "Local core")
                .description("Status, start on open, and quit behavior.")
                .keywords("server serve process quit start"),
            entry(SettingsTab::AppDanger, "Danger zone", "Reset local store")
                .description("Delete local data and reseed the demonstration project.")
                .keywords("database sqlite"),
        ];
        for group in shortcuts::Group::ALL {
            entries.extend(shortcuts::in_group(group).map(|command| {
                entry(SettingsTab::Shortcuts, "Shortcuts", command.label)
                    .keywords(format!("{} keyboard chord", group.label()))
            }));
        }
        entries
            .into_iter()
            .filter(|entry| {
                SettingsTab::from_id(&entry.item).is_some_and(|tab| tab.scope() == scope)
            })
            .collect()
    }

    /// The open page.
    fn page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        match self.shown {
            SettingsTab::General => self.general_page(window, cx),
            SettingsTab::ProjectDanger => self.project_danger_page(cx),
            SettingsTab::Agents => self.agents_page(cx),
            SettingsTab::Shortcuts => self.shortcuts_page(cx),
            SettingsTab::Appearance => self.appearance_page(window, cx),
            SettingsTab::LocalCore => self.core_page(window, cx),
            SettingsTab::AppDanger => self.app_danger_page(cx),
        }
    }

    /// The confirmation over the dialog, while one is asked.
    fn ask_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if let Some(ask) = self.ask {
            self.ask_shown = Some(ask);
        }
        self.ask_presence.set_open(self.ask.is_some());
        if !self.ask_presence.is_present() {
            self.ask_shown = None;
            return None;
        }
        let ask = self.ask_shown?;
        let pose = self.ask_presence.frame(window);
        if std::mem::take(&mut self.ask_focus_due) {
            self.ask_focus.focus(window);
        }
        let theme = *Theme::global(cx);
        let view = cx.entity().downgrade();
        let cancel: polterware_ui::Handler = {
            let view = view.clone();
            Rc::new(move |_, cx: &mut App| {
                let _ = view.update(cx, |this, cx| {
                    this.ask = None;
                    cx.notify();
                });
            })
        };
        let confirm: polterware_ui::Handler = Rc::new(move |_, cx: &mut App| {
            let _ = view.update(cx, |this, cx| this.answer(cx));
        });
        let dialog = match ask {
            Ask::ArchiveProject => ConfirmDialog::new(
                "settings-archive",
                "Archive project?",
                "The project will be hidden from the switcher. Local data stays in SQLite until you reset the store.",
            )
            .confirm_label("Archive"),
            Ask::ResetStore => ConfirmDialog::new(
                "settings-reset",
                "Reset local store?",
                "This deletes local project data and reseeds the demonstration project.",
            )
            .confirm_label("Reset store"),
        }
        .danger()
        .pose(pose)
        .focus(&self.ask_focus)
        .on_cancel(cancel.clone())
        .on_confirm(confirm);
        Some(window_layer(modal_layer(
            pose.opacity,
            self.ask.is_some(),
            cancel,
            dialog,
            &theme,
        )))
    }
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_open(window, cx);
        if !self.presence.is_present() {
            return div().into_any_element();
        }
        let theme = *Theme::global(cx);
        let pose = self.presence.frame(window);
        let tab = self.shown;
        let scope = tab.scope();
        let items = SettingsTab::of(scope)
            .map(|item| {
                SettingsNavItem::new(item.id(), item.label())
                    .icon(item.icon())
                    .group(item.group())
            })
            .collect();
        let view = cx.entity().downgrade();
        let select_view = view.clone();
        let close_view = view.clone();
        let open_view = view.clone();
        let query = self.search.read(cx).text().to_string();
        let page = self.page(window, cx);
        let mut dialog = settings_dialog(pose.opacity)
            .pose(pose)
            .items(items)
            .active(tab.id())
            .heading(tab.heading())
            .on_select(Rc::new(move |id: &SharedString, _, cx: &mut App| {
                let Some(tab) = SettingsTab::from_id(id) else {
                    return;
                };
                let _ = select_view.update(cx, |this, cx| this.select(tab, cx));
            }))
            .on_close(Rc::new(move |_, cx: &mut App| {
                let _ = close_view.update(cx, |this, cx| this.close(cx));
            }))
            .search(
                self.search.clone(),
                query,
                Self::search_entries(scope),
                Rc::new(move |entry: &SettingsSearchEntry, window, cx: &mut App| {
                    let Some(tab) = SettingsTab::from_id(&entry.item) else {
                        return;
                    };
                    let _ = open_view.update(cx, |this, cx| {
                        this.search.update(cx, |field, cx| field.set_text("", cx));
                        this.select(tab, cx);
                    });
                    if let Some(section) = &entry.section {
                        polterware_ui::patterns::scroll_to_settings_section(
                            section.clone(),
                            window,
                            cx,
                        );
                    }
                }),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(settings_group_gap()))
                    .text_size(px(12.5))
                    .child(polterware_ui::patterns::settings_anchor(tab.label(), page)),
            );
        for picker in [&self.idle_picker, &self.quit_picker] {
            if let Some(overlay) = picker.overlay(cx) {
                dialog = dialog.overlay(overlay);
            }
        }
        let scrim_view = view.clone();
        let interactive = self.presence.is_open();
        div()
            .child(modal_layer(
                pose.opacity,
                interactive,
                Rc::new(move |_, cx: &mut App| {
                    let _ = scrim_view.update(cx, |this, cx| this.close(cx));
                }),
                dialog,
                &theme,
            ))
            .children(self.ask_dialog(window, cx))
            .into_any_element()
    }
}

/// The global Agents page reuses the settings controls and their callbacks.
pub struct AgentsView {
    settings: Entity<SettingsView>,
}
impl AgentsView {
    pub fn new(settings: Entity<SettingsView>, cx: &mut Context<Self>) -> Self {
        cx.observe(&settings, |_, _, cx| cx.notify()).detach();
        Self { settings }
    }
}
impl Render for AgentsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.settings
            .update(cx, |view, cx| view.agent_route(window, cx))
    }
}

#[cfg(test)]
mod tests {
    use polterware_ui::patterns::search_settings;

    use super::*;

    #[test]
    fn app_icon_appears_in_app_settings_search() {
        let app_entries = SettingsView::search_entries(SettingsScope::App);
        let hits = search_settings(&app_entries, "app icon");
        assert!(hits.iter().any(|entry| {
            entry.item == SettingsTab::Appearance.id()
                && entry
                    .section
                    .as_ref()
                    .is_some_and(|s| s.as_ref() == "Appearance")
                && entry.label == "App icon"
        }));
        assert!(
            search_settings(&app_entries, "ice")
                .iter()
                .any(|e| e.label == "App icon")
        );
        assert!(
            search_settings(&app_entries, "fire")
                .iter()
                .any(|e| e.label == "App icon")
        );

        let project_entries = SettingsView::search_entries(SettingsScope::Project);
        assert!(search_settings(&project_entries, "app icon").is_empty());
    }

    #[test]
    fn agents_sections_appear_in_app_settings_search() {
        let app_entries = SettingsView::search_entries(SettingsScope::App);
        for (query, section) in [
            ("command line", "Command line"),
            ("mcp helper", "MCP helper"),
        ] {
            let hits = search_settings(&app_entries, query);
            assert!(
                hits.iter().any(|entry| {
                    entry.item == SettingsTab::Agents.id()
                        && entry
                            .section
                            .as_ref()
                            .is_some_and(|s| s.as_ref() == section)
                }),
                "missing search entry for {query} -> {section}"
            );
        }
    }
}
