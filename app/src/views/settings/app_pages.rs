//! App settings' own pages: Shortcuts (`ShortcutsPage`: each remappable command
//! by group, recorded from the next key press), Appearance (App icon, Reduce transparency), Local core
//! (`CoreCard`: its status and lifecycle, its idle timeout, start on open, and what quitting
//! does), and the app's Danger zone (Reset local store, after a confirmation).

use std::rc::Rc;

use gpui::{
    AnyElement, App, Context, FontWeight, IntoElement, SharedString, Window, div, prelude::*, px,
};
use polterware_ui::IconChoice;
use polterware_ui::button::{Button, ButtonKind, ButtonSize};
use polterware_ui::chip::chip_rounded;
use polterware_ui::icon_tile::IconTile;
use polterware_ui::icons::Icon;
use polterware_ui::kbd::kbd;
use polterware_ui::menu::MenuItem;
use polterware_ui::patterns::{settings_group, settings_row};
use polterware_ui::theme::{StatusTone, Theme, tw};

use super::project::CHIP_RADIUS;
use super::{Ask, SettingsView};
use crate::prefs::{AppIcon, Idle, QuitMode};
use crate::shortcuts::{self, OwnedChord};
use crate::state::CoreRun;

/// The selects' width on Local core.
const SELECT_WIDTH: f32 = 200.0;

/// `STATE_TONE`.
fn run_tone(run: CoreRun) -> StatusTone {
    match run {
        CoreRun::Running => StatusTone::Ok,
        CoreRun::Stopped => StatusTone::Muted,
        CoreRun::Starting | CoreRun::Stopping => StatusTone::Warn,
        CoreRun::Error => StatusTone::Danger,
    }
}

impl SettingsView {
    pub(super) fn shortcuts_page(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = *Theme::global(cx);
        let overrides = self.state.read(cx).shortcut_overrides().clone();
        let recording = self.recording.as_ref().map(|(id, _)| *id);
        let view = cx.entity().downgrade();
        let mut group = settings_group("Shortcuts").description(
            "Shortcuts apply on this computer. Single-key shortcuts such as [ and N never fire while you type in a field. \u{2318}/ lists every shortcut, including the fixed G sequences. Escape cancels recording and stays reserved for dialogs.",
        );
        for shortcut_group in shortcuts::Group::ALL {
            let mut block = div().flex().flex_col().gap(px(tw(4.0))).child(
                div()
                    .text_size(px(12.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme.color_text_muted)
                    .child(shortcut_group.label()),
            );
            for command in shortcuts::in_group(shortcut_group) {
                let current = shortcuts::resolve(command, &overrides);
                let custom = overrides.contains_key(command.id);
                let is_recording = recording == Some(command.id);
                let id = command.id;
                let mut text = div().flex_1().min_w(px(0.0)).child(
                    div()
                        .text_size(px(12.5))
                        .text_color(theme.color_text_primary)
                        .child(command.label),
                );
                if custom {
                    text = text.child(
                        div()
                            .mt(px(tw(0.5)))
                            .text_size(px(11.0))
                            .text_color(theme.color_text_muted)
                            .child(SharedString::from(format!(
                                "Default {}",
                                OwnedChord::from(command.default).format()
                            ))),
                    );
                }
                let chord = if is_recording {
                    div()
                        .min_w(px(4.5 * tw(4.0)))
                        .text_center()
                        .text_size(px(11.0))
                        .text_color(theme.color_text_muted)
                        .child("Press keys\u{2026}")
                        .into_any_element()
                } else {
                    div()
                        .min_w(px(4.5 * tw(4.0)))
                        .flex()
                        .justify_center()
                        .child(kbd(current.format(), &theme))
                        .into_any_element()
                };
                let mut controls = div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(tw(2.0)))
                    .child(chord);
                if is_recording {
                    let cancel = view.clone();
                    controls = controls.child(
                        Button::new(
                            SharedString::from(format!("shortcut-cancel-{id}")),
                            ButtonKind::Ghost,
                        )
                        .size(ButtonSize::Sm)
                        .label("Cancel")
                        .on_click(move |_, cx| {
                            let _ = cancel.update(cx, |this, cx| {
                                this.recording = None;
                                cx.notify();
                            });
                        }),
                    );
                } else {
                    let edit = view.clone();
                    controls = controls.child(
                        Button::new(
                            SharedString::from(format!("shortcut-edit-{id}")),
                            ButtonKind::Ghost,
                        )
                        .size(ButtonSize::Sm)
                        .label("Edit")
                        .on_click(move |_, cx| {
                            let _ = edit.update(cx, |this, cx| this.record(id, cx));
                        }),
                    );
                    if custom {
                        let reset = self.state.clone();
                        controls = controls.child(
                            Button::new(
                                SharedString::from(format!("shortcut-reset-{id}")),
                                ButtonKind::Ghost,
                            )
                            .size(ButtonSize::Sm)
                            .label("Reset")
                            .on_click(move |_, cx| {
                                reset.update(cx, |state, cx| {
                                    state.reset_shortcut(id);
                                    cx.notify();
                                });
                            }),
                        );
                    }
                }
                block = block.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(tw(3.0)))
                        .child(
                            div()
                                .flex_none()
                                .child(IconTile::new(Icon::Zap).size(24.0, 14.0)),
                        )
                        .child(text)
                        .child(controls),
                );
            }
            group = group.child(block);
        }
        group.into_any_element()
    }

    /// `ShortcutRecorder`: the next key press, chord or Escape, goes to the recording.
    fn record(&mut self, id: &'static str, cx: &mut Context<Self>) {
        let view = cx.entity().downgrade();
        let subscription = cx.intercept_keystrokes(move |event, _, cx| {
            let keystroke = event.keystroke.clone();
            let handled = view
                .update(cx, |this, cx| {
                    let Some((recording, _)) = this.recording.as_ref() else {
                        return false;
                    };
                    let recording = *recording;
                    if keystroke.key == "escape" {
                        this.stop_recording(cx);
                        return true;
                    }
                    let Some(chord) = OwnedChord::from_keystroke(&keystroke) else {
                        return false;
                    };
                    this.stop_recording(cx);
                    this.state.update(cx, |state, cx| {
                        state.set_shortcut(recording, chord);
                        cx.notify();
                    });
                    true
                })
                .unwrap_or(false);
            if handled {
                cx.stop_propagation();
            }
        });
        self.recording = Some((id, subscription));
        cx.notify();
    }

    /// Ends the recording; its interceptor is dropped once the key it heard is done.
    fn stop_recording(&mut self, cx: &mut Context<Self>) {
        if let Some(recording) = self.recording.take() {
            cx.defer(move |_| drop(recording));
        }
        cx.notify();
    }

    pub(super) fn appearance_page(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (reduce, icon) = {
            let app = self.state.read(cx);
            (app.reduce_transparency(), app.app_icon())
        };
        self.transparency.update(cx, |switch, _| {
            if switch.is_on() != reduce {
                switch.set_on(reduce);
            }
        });
        let state = self.state.clone();
        let mut icon_choice = IconChoice::new("settings-app-icon")
            .selected(icon.wire())
            .on_change(move |key, _, cx| {
                let Some(next) = AppIcon::from_wire(key.as_str()) else {
                    return;
                };
                state.update(cx, |state, cx| {
                    state.set_app_icon(next);
                    cx.notify();
                });
            });
        for variant in AppIcon::ALL {
            icon_choice = icon_choice.option(variant.wire(), variant.label(), variant.png());
        }
        settings_group("Appearance")
            .description("Choose the app icon and macOS window chrome on this computer.")
            .child(
                settings_row("App icon")
                    .description("Choose the Polterware icon shown in the Dock and Finder on macOS.")
                    .child(icon_choice),
            )
            .child(
                settings_row("Reduce transparency")
                    .description(
                        "On macOS, the title bar and sidebar can show a frosted glass view of windows behind Polterware. This uses a solid fill instead.",
                    )
                    .child(self.transparency.clone()),
            )
            .into_any_element()
    }

    pub(super) fn core_page(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = *Theme::global(cx);
        let app = self.state.read(cx);
        let run = app.core_run();
        let error = app.core_error();
        let prefs = app.core_prefs();
        let applied = app.applied_idle();
        let quit = app.quit_mode();
        let busy = matches!(run, CoreRun::Starting | CoreRun::Stopping);
        self.auto_start.update(cx, |switch, _| {
            if switch.is_on() != prefs.auto_start {
                switch.set_on(prefs.auto_start);
            }
        });
        let state = self.state.clone();
        let action = |id: &'static str,
                      label: &'static str,
                      kind: ButtonKind,
                      disabled: bool,
                      act: fn(
            &mut crate::state::AppState,
            &mut Context<crate::state::AppState>,
        )| {
            let state = state.clone();
            Button::new(id, kind)
                .size(ButtonSize::Sm)
                .label(label)
                .disabled(disabled)
                .on_click(move |_, cx| {
                    state.update(cx, |state, cx| {
                        act(state, cx);
                        cx.notify();
                    });
                })
        };
        let mut status =
            settings_row("Status").child(chip_rounded(run.label(), run_tone(run), CHIP_RADIUS, cx));
        if run == CoreRun::Running {
            status = status
                .child(action(
                    "settings-core-restart",
                    "Restart",
                    ButtonKind::Secondary,
                    busy,
                    |state, cx| state.restart_core(cx),
                ))
                .child(action(
                    "settings-core-stop",
                    "Stop",
                    ButtonKind::Secondary,
                    busy,
                    |state, cx| state.stop_core(cx),
                ));
        } else {
            status = status.child(action(
                "settings-core-start",
                "Start",
                ButtonKind::Secondary,
                busy,
                |state, cx| state.start_core(cx),
            ));
        }
        let logs_state = self.state.clone();
        status = status.child(
            Button::new("settings-core-logs", ButtonKind::Ghost)
                .size(ButtonSize::Sm)
                .label("Show logs")
                .on_click(move |_, cx| logs_state.read(cx).reveal_core_logs(cx)),
        );
        let idle_items = Idle::ALL
            .into_iter()
            .map(|idle| {
                let state = self.state.clone();
                MenuItem::radio(
                    idle.label(),
                    idle == prefs.idle,
                    Rc::new(move |_, cx: &mut App| {
                        state.update(cx, |state, cx| {
                            state.set_core_idle(idle);
                            cx.notify();
                        });
                    }),
                )
            })
            .collect();
        let quit_items = QuitMode::ALL
            .into_iter()
            .map(|mode| {
                let state = self.state.clone();
                MenuItem::radio(
                    mode.label(),
                    mode == quit,
                    Rc::new(move |_, cx: &mut App| {
                        state.update(cx, |state, cx| {
                            state.set_quit_mode(mode);
                            cx.notify();
                        });
                    }),
                )
            })
            .collect();
        let idle_select = self.idle_picker.trigger(
            "settings-core-idle",
            prefs.idle.label(),
            SELECT_WIDTH,
            idle_items,
            false,
            cx,
        );
        let quit_select = self.quit_picker.trigger(
            "settings-core-quit",
            quit.label(),
            SELECT_WIDTH,
            quit_items,
            false,
            cx,
        );
        let mut group = settings_group("Local core")
            .description(
                "The local core serves the Desktop, CLI, and MCP clients. It keeps running after you quit until you stop it.",
            )
            .child(status);
        if let Some(error) = error {
            group = group.child(
                div()
                    .text_size(px(12.0))
                    .text_color(theme.color_danger)
                    .child(SharedString::from(error)),
            );
        }
        let idle_note = (run == CoreRun::Running && prefs.idle != applied)
            .then_some("Applies the next time the core starts. Restart it to apply now.");
        let mut idle_row = settings_row("Stop automatically when idle");
        if let Some(note) = idle_note {
            idle_row = idle_row.description(note);
        }
        group
            .child(idle_row.child(idle_select))
            .child(
                settings_row("Start the core when Polterware opens").child(self.auto_start.clone()),
            )
            .child(settings_row("When quitting Polterware").child(quit_select))
            .into_any_element()
    }

    pub(super) fn app_danger_page(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let view = cx.entity().downgrade();
        settings_group("Danger zone")
            .description(
                "Reset recreates the demonstration project in the local store. Architecture, resources, and knowledge are replaced.",
            )
            .child(
                settings_row("Reset local store")
                    .description("Delete local data and reseed the demonstration project.")
                    .child(
                        Button::new("settings-reset-store", ButtonKind::Ghost)
                            .size(ButtonSize::Sm)
                            .label("Reset local store")
                            .on_click(move |_, cx| {
                                let _ = view.update(cx, |this, cx| this.ask(Ask::ResetStore, cx));
                            }),
                    ),
            )
            .into_any_element()
    }
}
