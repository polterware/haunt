//! The "Made in Dispatch" row a record's header shows: one link chip per
//! Dispatch conversation whose runs touched the record, and nothing when the
//! work never went through Dispatch.

use gpui::{AnyElement, App, Entity, IntoElement, SharedString, div, prelude::*, px};

use polterware_ui::theme::Theme;

use crate::contracts::RecordConversation;
use crate::dispatch;
use crate::state::{AppState, Load};

/// Reads a record's conversations unless they already were.
pub(crate) fn ensure(state: &Entity<AppState>, kind: &str, id: &str, cx: &mut App) {
    if id.is_empty() || state.read(cx).record_conversations(kind, id).is_some() {
        return;
    }
    state.update(cx, |state, cx| {
        state.ensure_record_conversations(kind, id, cx);
    });
}

/// The row for a record, or none while it has no Dispatch conversation.
pub(crate) fn record_row(
    state: &Entity<AppState>,
    kind: &str,
    id: &str,
    cx: &App,
) -> Option<AnyElement> {
    let Some(Load::Ready(conversations)) = state.read(cx).record_conversations(kind, id) else {
        return None;
    };
    if conversations.is_empty() {
        return None;
    }
    let theme = Theme::global(cx);
    Some(
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.0))
            .child(
                div()
                    .flex_none()
                    .text_size(px(11.0))
                    .text_color(theme.color_text_muted)
                    .child("Made in Dispatch"),
            )
            .children(
                conversations
                    .iter()
                    .map(|conversation| chip(conversation, cx)),
            )
            .into_any_element(),
    )
}

/// One conversation link chip: its title, opening `dispatch://conversation/<id>`.
fn chip(conversation: &RecordConversation, cx: &App) -> AnyElement {
    let theme = Theme::global(cx);
    let title = if conversation.conversation_title.is_empty() {
        conversation.conversation_id.clone()
    } else {
        conversation.conversation_title.clone()
    };
    let url = dispatch::conversation_url(&conversation.conversation_id);
    div()
        .id(SharedString::from(format!(
            "dispatch-link-{}",
            conversation.conversation_id
        )))
        .max_w(px(220.0))
        .flex_none()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
        .px(px(7.0))
        .py(px(2.0))
        .rounded(px(theme.radius_field))
        .border_1()
        .border_color(theme.color_border_subtle)
        .text_size(px(11.0))
        .text_color(theme.color_text_secondary)
        .cursor_pointer()
        .hover(|style| {
            style
                .bg(theme.color_surface_hover)
                .text_color(theme.color_text_primary)
        })
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            dispatch::open_in_dispatch(&url, cx);
        })
        .child(SharedString::from(title))
        .into_any_element()
}
