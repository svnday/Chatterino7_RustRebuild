//! What clicks in the chat do (`ChannelView::handleLinkClick`) and the
//! right-click menu (`ChannelView::addContextMenuItems`).

use std::collections::HashMap;
use std::rc::Rc;

use chatterino_core::layout::SplitId;
use chatterino_core::{Channel, Message, threads};
use gpui::{
    ClipboardItem, Context, Focusable, MouseButton, Pixels, Point, SharedString, Window, div,
    prelude::*, px,
};

use chatterino_session::{commands, link_info};

use super::{ChatWindow, split_channel_name};
use crate::message::{ChatAction, OnAction, theme_color};

/// The open right-click menu.
pub(super) struct Menu {
    split: SplitId,
    at: Point<Pixels>,
    /// Label, what it does, and whether it can be picked.
    items: Vec<(&'static str, Item, bool)>,
}

#[derive(Clone)]
enum Item {
    OpenLink(String),
    Copy(String),
    Reply(String),
    /// Adds an emote to the favourites or removes it.
    Favourite(String),
}

/// "Copy message" (`CopyMode::OnlyTextAndEmotes`) or, with `full`,
/// "Copy full message": the time and the name too.
pub(super) fn copy_text(msg: &Message, full: bool) -> String {
    // What the row shows in the text's place.
    let text = if msg.deleted {
        "<message deleted>"
    } else {
        msg.text.trim()
    };
    if !full {
        return text.to_owned();
    }
    let time = msg.time.format("%-H:%M");
    let name = &msg.sender.display_name;
    if let Some(to) = &msg.rare.whisper_to {
        format!("{time} {name} -> {to}: {text}")
    } else if name.is_empty() {
        format!("{time} {text}")
    } else if msg.is_action {
        format!("{time} {name} {text}")
    } else {
        format!("{time} {name}: {text}")
    }
}

/// `formatUserMention` with `mentionUsersWithComma`: `@user` joins the
/// input's end, with a comma when it is the first word.
pub(super) fn add_mention(input: &str, user: &str) -> String {
    let mut text = input.to_owned();
    let first_word = text.trim().is_empty();
    if !text.is_empty() && !text.ends_with(' ') {
        text.push(' ');
    }
    text.push('@');
    text.push_str(user);
    if first_word {
        text.push(',');
    }
    text.push(' ');
    text
}

impl ChatWindow {
    /// Where the clicks in `split`'s messages go.
    pub(super) fn on_action(split: SplitId, cx: &mut Context<Self>) -> OnAction {
        let this = cx.weak_entity();
        Rc::new(move |action, window, cx| {
            if let Some(this) = this.upgrade() {
                this.update(cx, |this, cx| this.chat_action(split, action, window, cx));
            }
        })
    }

    /// Whether `channel` is live, for `hideMessageTimestampsWhenLive`.
    pub(super) fn channel_live(&self, channel: &str) -> bool {
        self.session
            .state
            .channel(channel)
            .is_some_and(|c| c.live.status.live)
    }

    /// Whether `split` is in moderation mode (`Split::moderationMode`).
    pub(super) fn split_moderation(&self, split: SplitId) -> bool {
        self.session
            .layout
            .windows
            .iter()
            .flat_map(|window| &window.tabs)
            .flat_map(|tab| tab.splits.splits())
            .any(|s| s.id == split && s.moderation_mode)
    }

    /// The channel `split` shows.
    pub(super) fn split_channel(&self, split: SplitId) -> Option<&Channel> {
        let name = self
            .session
            .layout
            .windows
            .iter()
            .flat_map(|window| &window.tabs)
            .flat_map(|tab| tab.splits.splits())
            .find(|s| s.id == split)
            .and_then(split_channel_name)?;
        self.session.state.channel(&name)
    }

    fn split_message(&self, split: SplitId, seq: u64) -> Option<std::sync::Arc<Message>> {
        let channel = self.split_channel(split)?;
        let view = self.splits.get(&split)?;
        view.index.message(channel, view.index.find(seq)?)
    }

    /// The reply entries of `addMessageContextMenuItems`, where replying
    /// is possible (`ChannelView::canReplyToMessages`).
    fn reply_items(&self, split: SplitId, msg: &Message) -> Vec<(&'static str, Item, bool)> {
        let mut items = Vec::new();
        let Some(channel) = self.split_channel(split) else {
            return items;
        };
        if channel.is_special() && !channel.name.starts_with("/multi:") {
            return items;
        }
        let root = channel.thread_of(msg).map(|t| &*t.root);
        let status = threads::reply_status(msg, root);
        // Shown greyed out where the message can't be answered.
        let id = |msg: &Message| msg.id.as_ref().map(ToString::to_string);
        let target = id(msg);
        items.push((
            "Reply to message",
            Item::Reply(target.clone().unwrap_or_default()),
            status.can_reply() && target.is_some(),
        ));
        if status.has_thread()
            && let Some(root) = root.and_then(id)
        {
            let enabled = status != threads::ReplyStatus::NotReplyableDueToThread;
            items.push(("Reply to original thread", Item::Reply(root), enabled));
        }
        items
    }

    pub(super) fn chat_action(
        &mut self,
        split: SplitId,
        action: ChatAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The click that ends a drag selects and does nothing else.
        if self.has_selection() && !matches!(action, ChatAction::Menu { .. }) {
            return;
        }
        match action {
            // The unshortened address, when that is on and known.
            ChatAction::OpenLink(url) => open_url(&link_info::open_url(&url)),
            ChatAction::CopyText(text) => cx.write_to_clipboard(ClipboardItem::new_string(text)),
            ChatAction::AutoMod { allow, id } => {
                let Some(channel) = self.split_channel(split).map(|c| c.name.clone()) else {
                    return;
                };
                let Some(user_id) = self.session.account.as_ref().map(|a| a.user_id.clone()) else {
                    return;
                };
                let helix = self.session.helix.clone();
                self.session.services.spawn_command(channel, async move {
                    let action = if allow { "ALLOW" } else { "DENY" };
                    let error = helix
                        .manage_automod_messages(&user_id, &id, action)
                        .await
                        .err()?;
                    Some(chatterino_session::automod_error_message(allow, &error))
                });
            }
            // `ChannelView::handleLinkClick`, `Link::UserAction`: fill in
            // the message's variables, then run it like typed text.
            ChatAction::Moderate {
                action,
                login,
                message_id,
                text,
            } => {
                use chatterino_core::commands::{Command, MessageVars, exec_custom_command};
                let Some(channel) = self.split_channel(split).map(|c| c.name.clone()) else {
                    return;
                };
                let mut env = commands::command_env(&self.session, &channel);
                env.message = Some(MessageVars {
                    login_name: login,
                    id: message_id,
                    text,
                });
                let command = Command::new("(modaction)", &action);
                let value = exec_custom_command(&[], &command, &env, &HashMap::new());
                commands::run_input(self, &channel, split, &value, None);
                cx.notify();
            }
            ChatAction::JumpToChannel(name) => self.jump_to_channel(&name, cx),
            ChatAction::GoToMessage { message_id } => {
                if let Some(channel) = self.split_channel_name(split) {
                    self.go_to_message(split, &channel, &message_id, cx);
                }
            }
            ChatAction::Mention(user) => {
                if let Some(entry) = self.inputs.get(&split) {
                    entry.input.update(cx, |input, cx| {
                        let text = add_mention(input.text(), &user);
                        input.set_text_and_cursor(&text, usize::MAX, cx);
                    });
                    window.focus(&entry.input.read(cx).focus_handle(cx), cx);
                    self.update_popup(split, cx);
                }
            }
            ChatAction::Whisper(user) => {
                if let Some(entry) = self.inputs.get(&split) {
                    entry.input.update(cx, |input, cx| {
                        let text = format!("{}/w {user} ", input.text());
                        input.set_text_and_cursor(&text, usize::MAX, cx);
                    });
                    window.focus(&entry.input.read(cx).focus_handle(cx), cx);
                    self.update_popup(split, cx);
                }
            }
            ChatAction::Reply { message_id } => {
                self.set_input_reply(split, &message_id, window, cx);
            }
            ChatAction::UserCard { login } => {
                let channel = self.split_channel_name(split).unwrap_or_default();
                self.open_user_card(split, &login, &channel, cx);
            }
            ChatAction::ViewThread { root_id } => self.open_reply_thread(split, &root_id, cx),
            ChatAction::Menu { seq, link } => {
                let mut items = Vec::new();
                if let Some(link) = link {
                    items.push(("Open link", Item::OpenLink(link.clone()), true));
                    items.push(("Copy link", Item::Copy(link), true));
                }
                // "Copy selection", shown only with a selection.
                if let Some(text) = self.selected_text(cx) {
                    items.push(("Copy selection", Item::Copy(text), true));
                }
                if let Some(msg) = self.split_message(split, seq) {
                    items.push(("Copy message", Item::Copy(copy_text(&msg, false)), true));
                    items.push(("Copy full message", Item::Copy(copy_text(&msg, true)), true));
                    items.extend(self.reply_items(split, &msg));
                }
                if !items.is_empty() {
                    self.menu = Some(Menu {
                        split,
                        at: window.mouse_position(),
                        items,
                    });
                    cx.notify();
                }
            }
        }
    }

    /// The emote picker's right-click menu (`EmotePopup`'s "Favourite").
    pub(super) fn open_favourite_menu(
        &mut self,
        split: SplitId,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let label = if self.is_favourite_emote(name) {
            "Remove from favourites"
        } else {
            "Add to favourites"
        };
        self.menu = Some(Menu {
            split,
            at: window.mouse_position(),
            items: vec![(label, Item::Favourite(name.to_owned()), true)],
        });
        cx.notify();
    }

    /// The open menu over everything else; a click anywhere closes it.
    pub(super) fn menu_overlay(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let menu = self.menu.as_ref()?;
        let split = Some(menu.split);
        let splits = &self.theme.splits;
        let hover = theme_color(splits.input.background);
        let size = window.viewport_size();
        let height = px(menu.items.len() as f32 * 24.0 + 10.0);
        let width = px(170.0);
        // Kept inside the window.
        let x = menu.at.x.min(size.width - width).max(px(0.0));
        let y = menu.at.y.min(size.height - height).max(px(0.0));
        let mut panel = div()
            .absolute()
            .left(x)
            .top(y)
            .w(width)
            .py(px(4.0))
            .rounded(px(3.0))
            .border_1()
            .border_color(theme_color(splits.header.border))
            .bg(theme_color(splits.header.background))
            .text_size(px(12.0))
            .text_color(theme_color(splits.header.text));
        for (i, (label, item, enabled)) in menu.items.iter().enumerate() {
            let item = item.clone();
            let enabled = *enabled;
            panel = panel.child(
                div()
                    .id(("menu-item", i))
                    .h(px(24.0))
                    .px(px(10.0))
                    .flex()
                    .items_center()
                    .when(enabled, |item| {
                        item.cursor_pointer().hover(move |style| style.bg(hover))
                    })
                    .when(!enabled, |item| item.opacity(0.5))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            // A greyed out entry keeps the menu open.
                            if !enabled {
                                cx.stop_propagation();
                                return;
                            }
                            match &item {
                                Item::OpenLink(url) => open_url(&link_info::open_url(url)),
                                Item::Copy(text) => {
                                    cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                                }
                                Item::Favourite(name) => {
                                    if let Some(split) = split {
                                        this.toggle_favourite_emote(split, name, cx);
                                    }
                                }
                                Item::Reply(id) => {
                                    if let Some(split) = split {
                                        this.set_input_reply(split, id, window, cx);
                                    }
                                }
                            }
                            this.menu = None;
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    )
                    .child(SharedString::from(*label)),
            );
        }
        let close = cx.listener(|this, _: &gpui::MouseDownEvent, _, cx| {
            this.menu = None;
            cx.notify();
        });
        Some(
            div()
                .id("menu-backdrop")
                .absolute()
                .inset_0()
                .occlude()
                .on_any_mouse_down(close)
                .child(panel),
        )
    }
}

fn open_url(url: &str) {
    if let Err(err) = webbrowser::open(url) {
        tracing::warn!("could not open {url}: {err}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mention_joins_the_end_of_the_input() {
        assert_eq!(add_mention("", "forsen"), "@forsen, ");
        assert_eq!(add_mention("hi", "forsen"), "hi @forsen ");
        assert_eq!(add_mention("hi ", "forsen"), "hi @forsen ");
    }

    #[test]
    fn full_copy_has_time_and_name() {
        let mut msg = Message::system("hello there");
        assert_eq!(copy_text(&msg, false), "hello there");
        let full = copy_text(&msg, true);
        assert!(full.ends_with(" hello there"), "{full}");
        msg.set_display_name("Forsen");
        assert!(copy_text(&msg, true).ends_with(" Forsen: hello there"));
    }
}
