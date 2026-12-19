//! The Highlights page: the highlight list with its configure dialog,
//! and the blacklisted users.
//!
//! Ported from `widgets/settingspages/HighlightingPage.cpp`,
//! `controllers/highlights/ConfigureDialog.cpp` and
//! `HighlightBlacklistModel.cpp`, like the egui page; the model, texts and
//! load/store are shared through
//! `chatterino_session::settings_pages::highlights`.

use std::rc::Rc;

use chatterino_core::highlights::{
    Background, DEFAULT_SOUNDS, Highlight, Kind, Rgba, TWITCH_BADGES,
};
use chatterino_session::settings_pages::highlights::{
    self as model, BLACKLIST_COLUMNS, TIPS, load, store_highlights,
};
use chatterino_session::settings_pages::ignores::REGEX_HELP_URL;
use chatterino_session::settings_pages::tabs::Tab;
use chatterino_settings::keys;
use gpui::{
    AnyElement, Context, Div, Entity, Focusable, PathPromptOptions, SharedString, Subscription,
    Window, div, prelude::*, px, rgba,
};

use super::SettingsWindow;
use super::lists::SubTab;
use super::table::{TableId, TableOptions};
use super::widgets::{color, *};
use crate::input::{Cancelled, ChatInput, InputColors, InputEvent, Submit};

/// `ConfigureCloseBehaviour`: what closing the dialog without Ok does.
#[derive(Clone, Copy, PartialEq, Eq)]
enum CloseBehaviour {
    Cancel,
    /// A highlight added from the Add menu is dropped again.
    Remove,
}

/// `highlights::ConfigureDialog`: edits a copy of one highlight.
pub(super) struct Dialog {
    data: Highlight,
    close: CloseBehaviour,
    name: Entity<ChatInput>,
    /// The pattern, username or filter.
    text: Entity<ChatInput>,
    /// The background color as `#aarrggbb`.
    color: Entity<ChatInput>,
    _events: Vec<Subscription>,
}

/// The page's state that outlives a frame.
pub(super) struct HighlightsState {
    selected: Option<usize>,
    tip: &'static str,
    dialog: Option<Dialog>,
}

impl Default for HighlightsState {
    fn default() -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos() as usize);
        Self {
            selected: None,
            tip: TIPS[nanos % TIPS.len()],
            dialog: None,
        }
    }
}

/// The glyph standing in for the type's icon.
fn type_glyph(kind: &Kind) -> &'static str {
    match kind {
        Kind::Message { .. } => "Aa",
        Kind::User { .. } => "👤",
        Kind::Badge { .. } => "🛡",
        Kind::Filter { .. } => "⚗",
        _ => "⚙",
    }
}

fn gpui_color(c: Rgba) -> gpui::Rgba {
    rgba(u32::from_be_bytes([c.r, c.g, c.b, c.a]))
}

/// The text of the kind's one text field, if it has one.
fn kind_text(kind: &Kind) -> Option<(&'static str, &str)> {
    match kind {
        Kind::Message { pattern, .. } => Some(("Pattern", pattern)),
        Kind::User { username } => Some(("Username", username)),
        Kind::Filter { filter_text } => Some(("Filter", filter_text)),
        _ => None,
    }
}

fn set_kind_text(kind: &mut Kind, value: String) {
    match kind {
        Kind::Message { pattern, .. } => *pattern = value,
        Kind::User { username } => *username = value,
        Kind::Filter { filter_text } => *filter_text = value,
        _ => {}
    }
}

type SetFlag = fn(&mut Highlight, Option<bool>);

fn set_enabled(h: &mut Highlight, v: Option<bool>) {
    h.enabled = v;
}
fn set_mentions(h: &mut Highlight, v: Option<bool>) {
    h.outcome.show_in_mentions = v;
}
fn set_alert(h: &mut Highlight, v: Option<bool>) {
    h.outcome.alert = v;
}
fn set_regex(h: &mut Highlight, v: Option<bool>) {
    if let Kind::Message { regex, .. } = &mut h.kind {
        *regex = v;
    }
}
fn set_case(h: &mut Highlight, v: Option<bool>) {
    if let Kind::Message { case_sensitive, .. } = &mut h.kind {
        *case_sensitive = v;
    }
}
fn set_override(h: &mut Highlight, v: Option<bool>) {
    if let Kind::Announcements {
        override_colored_announcements,
    } = &mut h.kind
    {
        *override_colored_announcements = v;
    }
}

/// Preset colors for the minimal color picker.
const SWATCHES: [Rgba; 8] = [
    Rgba::new(102, 148, 255, 100),
    Rgba::new(96, 255, 96, 100),
    Rgba::new(233, 210, 0, 100),
    Rgba::new(255, 102, 237, 100),
    Rgba::new(255, 0, 0, 100),
    Rgba::new(0, 200, 255, 100),
    Rgba::new(127, 63, 191, 100),
    Rgba::new(255, 255, 255, 100),
];

impl SettingsWindow {
    /// The Blacklisted Users table's rows are read in `table_rows`.
    pub(super) fn highlights_page(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let current = self.sub_tab(Tab::Highlights);
        let tabs = self.sub_tabs(
            Tab::Highlights,
            current,
            &["Highlights", "Blacklisted Users"],
            cx,
        );
        let content = match current {
            SubTab::First => self.highlight_list(cx),
            SubTab::Second | SubTab::Third => {
                let regex_link = div()
                    .id("hl-regex")
                    .text_color(color(0x9999ff))
                    .cursor_pointer()
                    .hover(|s| s.underline())
                    .on_click(|_, _, cx| cx.open_url(REGEX_HELP_URL))
                    .child("regex info")
                    .into_any_element();
                let table = self.table(
                    TableId::HighlightBlacklist,
                    TableOptions::new(&BLACKLIST_COLUMNS, &[]),
                    vec![regex_link],
                    cx,
                );
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(div().flex_none().child(model::BLACKLIST_NOTE))
                    .child(div().flex_1().min_h_0().child(table))
                    .into_any_element()
            }
        };
        let flag =
            |this: &Self, key: &'static chatterino_settings::Setting<bool>, cx: &Context<Self>| {
                this.settings(cx).is_some_and(|s| s.get(key))
            };
        let always = flag(self, &keys::HIGHLIGHT_ALWAYS_PLAY_SOUND, cx);
        let long = flag(self, &keys::LONG_ALERTS, cx);
        let misc = div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(px(4.0))
            .child(
                checkbox(
                    "hl-always-sound",
                    model::ALWAYS_PLAY_SOUND_LABEL,
                    always,
                    true,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.update_settings(cx, |s| {
                        s.set(&keys::HIGHLIGHT_ALWAYS_PLAY_SOUND, !always);
                    });
                })),
            )
            .child(
                checkbox("hl-long-alerts", model::LONG_ALERTS_LABEL, long, true).on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.update_settings(cx, |s| s.set(&keys::LONG_ALERTS, !long));
                    }),
                ),
            );
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(tabs)
            .child(div().flex_1().min_h_0().child(content))
            .child(misc)
            .into_any_element()
    }

    /// Changes the highlight list and stores it; `change` says whether
    /// it did.
    fn edit_highlights(
        &mut self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Vec<Highlight>, &mut HighlightsState) -> bool,
    ) {
        let Some(settings) = self.settings(cx) else {
            return;
        };
        let mut all = load(settings);
        if change(&mut all.highlights, &mut self.highlights) {
            self.update_settings(cx, |s| store_highlights(s, &all));
        }
        cx.notify();
    }

    fn highlight_list(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(settings) = self.settings(cx) else {
            return div().into_any_element();
        };
        let all = load(settings).highlights;
        let len = all.len();
        if self.highlights.selected.is_some_and(|s| s >= len) {
            self.highlights.selected = None;
        }
        let selected = self.highlights.selected;

        let add_items: Vec<SharedString> = model::add_menu()
            .iter()
            .map(|(label, _)| SharedString::from(*label))
            .collect();
        let add = self.choice(
            "hl-add",
            "Add",
            add_items,
            None,
            true,
            Rc::new(|this, i, window, cx| {
                let Some((_, kind)) = model::add_menu().into_iter().nth(i) else {
                    return;
                };
                if this.highlights.dialog.is_some() {
                    return;
                }
                let h = Highlight::user_defined(kind);
                this.edit_highlights(cx, |all, state| {
                    all.push(h.clone());
                    state.selected = Some(all.len() - 1);
                    true
                });
                this.open_highlight_dialog(h, CloseBehaviour::Remove, window, cx);
            }),
            cx,
        );
        let removable = selected
            .and_then(|i| all.get(i))
            .is_some_and(|h| h.kind.is_user_defined());
        let buttons = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(6.0))
            .child(add)
            .child(
                button("hl-edit", "Edit...", selected.is_some()).on_click(cx.listener(
                    |this, _, window, cx| {
                        let h = this
                            .highlights
                            .selected
                            .and_then(|i| this.highlight_at(i, cx));
                        if let Some(h) = h {
                            this.open_highlight_dialog(h, CloseBehaviour::Cancel, window, cx);
                        }
                    },
                )),
            )
            .child(
                button("hl-up", "Move up", selected.is_some_and(|s| s > 0)).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.edit_highlights(cx, |all, state| {
                            let Some(i) = state.selected.filter(|i| *i > 0 && *i < all.len())
                            else {
                                return false;
                            };
                            all.swap(i, i - 1);
                            state.selected = Some(i - 1);
                            true
                        });
                    },
                )),
            )
            .child(
                button(
                    "hl-down",
                    "Move down",
                    selected.is_some_and(|s| s + 1 < len),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.edit_highlights(cx, |all, state| {
                        let Some(i) = state.selected.filter(|i| i + 1 < all.len()) else {
                            return false;
                        };
                        all.swap(i, i + 1);
                        state.selected = Some(i + 1);
                        true
                    });
                })),
            )
            // Only user-defined highlights are removable.
            .child(
                button("hl-remove", "Remove", removable).on_click(cx.listener(|this, _, _, cx| {
                    this.edit_highlights(cx, |all, state| {
                        let Some(i) = state.selected else {
                            return false;
                        };
                        if !all.get(i).is_some_and(|h| h.kind.is_user_defined()) {
                            return false;
                        }
                        all.remove(i);
                        state.selected = None;
                        true
                    });
                })),
            );

        let mut body = div()
            .id("hl-rows")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col();
        for (i, h) in all.iter().enumerate() {
            let enabled = h.is_enabled();
            let name_color = if enabled { TEXT } else { DESCRIPTION };
            let swatch = div()
                .flex_none()
                .w(px(32.0))
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .when_some(h.background_color(), |d, c| d.bg(gpui_color(c)))
                .child(if h.sound().is_some() { "♪" } else { "🔇" });
            body = body.child(
                div()
                    .id(("hl-row", i))
                    .flex()
                    .flex_none()
                    .items_center()
                    .h(px(28.0))
                    .when(i % 2 == 1, |r| r.bg(color(0x262626)))
                    .when(selected == Some(i), |r| r.bg(color(0x1e5a75)))
                    .on_click(
                        cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                            this.highlights.selected = Some(i);
                            if event.click_count() >= 2
                                && let Some(h) = this.highlight_at(i, cx)
                            {
                                this.open_highlight_dialog(h, CloseBehaviour::Cancel, window, cx);
                            }
                            cx.notify();
                        }),
                    )
                    .child(
                        div().flex_none().w(px(100.0)).px(px(4.0)).child(
                            checkbox(
                                ("hl-enabled", i),
                                if enabled { "Enabled" } else { "Disabled" },
                                enabled,
                                true,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.edit_highlights(cx, |all, state| {
                                        state.selected = Some(i);
                                        let Some(h) = all.get_mut(i) else {
                                            return false;
                                        };
                                        h.enabled = Some(!h.is_enabled());
                                        true
                                    });
                                },
                            )),
                        ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_color(color(name_color))
                            .when(!h.name.is_empty(), |d| d.italic())
                            .child(div().flex_none().child(type_glyph(&h.kind)))
                            .child(h.display_name()),
                    )
                    .child(swatch),
            );
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(div().flex_none().child(format!(
                "Highlights are evaluated from top to bottom. {}",
                self.highlights.tip
            )))
            .child(buttons)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .border_1()
                    .border_color(color(BORDER))
                    .bg(color(PAGE_BG))
                    .child(body),
            )
            .into_any_element()
    }

    fn highlight_at(&self, i: usize, cx: &gpui::App) -> Option<Highlight> {
        load(self.settings(cx)?).highlights.into_iter().nth(i)
    }

    /// `Dialog` field edits.
    fn dialog_mut(&mut self) -> Option<&mut Dialog> {
        self.highlights.dialog.as_mut()
    }

    fn highlight_input(
        &self,
        text: &str,
        events: &mut Vec<Subscription>,
        cx: &mut Context<Self>,
    ) -> Entity<ChatInput> {
        let colors = InputColors {
            text: color(TEXT),
            selection: rgba(0x4fc3f766),
            cursor: color(TEXT),
        };
        let input = cx.new(|cx| {
            let mut input = ChatInput::new(colors, cx);
            input.set_text(text);
            input
        });
        // Enter keeps the text (the input clears itself).
        events.push(cx.subscribe(&input, |_, input, Submit(text), cx| {
            input.update(cx, |input, cx| {
                input.set_text_and_cursor(text, usize::MAX, cx)
            });
        }));
        // The input takes Escape: close the open list, else the dialog.
        events.push(cx.subscribe(&input, |this, _, _: &Cancelled, cx| {
            if !this.close_choice(cx) {
                this.finish_highlight_dialog(false, cx);
            }
        }));
        input
    }

    /// `ConfigureDialog`: only one at a time.
    fn open_highlight_dialog(
        &mut self,
        data: Highlight,
        close: CloseBehaviour,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.highlights.dialog.is_some() {
            return;
        }
        let mut events = Vec::new();
        let name = self.highlight_input(&data.name, &mut events, cx);
        let text = self.highlight_input(
            kind_text(&data.kind).map_or("", |(_, t)| t),
            &mut events,
            cx,
        );
        let color_text = data
            .background_color()
            .map(Rgba::to_hex_argb)
            .unwrap_or_default();
        let color_input = self.highlight_input(&color_text, &mut events, cx);
        events.push(
            cx.subscribe(&color_input, |this, input, event: &InputEvent, cx| {
                if *event != InputEvent::Edited {
                    return;
                }
                let parsed = Rgba::parse(input.read(cx).text().trim());
                if let (Some(c), Some(d)) = (parsed, this.dialog_mut())
                    && d.data.background_color() != Some(c)
                {
                    d.data.outcome.background_color = Some(Background::Color(c));
                    cx.notify();
                }
            }),
        );
        window.focus(&name.focus_handle(cx), cx);
        self.highlights.dialog = Some(Dialog {
            data,
            close,
            name,
            text,
            color: color_input,
            _events: events,
        });
        cx.notify();
    }

    /// Ok keeps the edited copy; anything else drops it (and a highlight
    /// that was just added).
    pub(super) fn finish_highlight_dialog(&mut self, ok: bool, cx: &mut Context<Self>) {
        let Some(mut dialog) = self.highlights.dialog.take() else {
            return;
        };
        dialog.data.name = dialog.name.read(cx).text().to_owned();
        if kind_text(&dialog.data.kind).is_some() {
            set_kind_text(
                &mut dialog.data.kind,
                dialog.text.read(cx).text().to_owned(),
            );
        }
        let id = dialog.data.id.clone();
        self.edit_highlights(cx, |all, _| {
            let index = all.iter().position(|h| h.id == id);
            match (ok, index) {
                (true, Some(i)) => {
                    all[i] = dialog.data;
                    true
                }
                (true, None) => {
                    tracing::warn!("Attempted to edit {id} but it is missing. Was it removed?");
                    false
                }
                (false, Some(i)) if dialog.close == CloseBehaviour::Remove => {
                    all.remove(i);
                    true
                }
                (false, _) => false,
            }
        });
    }

    /// Escape: closes the dialog; whether one was open.
    pub(super) fn close_highlight_dialog(&mut self, cx: &mut Context<Self>) -> bool {
        if self.highlights.dialog.is_none() {
            return false;
        }
        self.finish_highlight_dialog(false, cx);
        true
    }

    /// A checkbox row whose value may be the type's default: a reset
    /// button shows once it is overridden (`addSettingMenu`).
    #[allow(clippy::too_many_arguments)]
    fn flag_row(
        &self,
        id: &'static str,
        label: &str,
        value: bool,
        overridden: bool,
        set: SetFlag,
        hover: Option<&'static str>,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut row = div().flex().items_center().gap(px(8.0)).child(
            checkbox(id, label.to_owned(), value, true).on_click(cx.listener(
                move |this, _, _, cx| {
                    if let Some(d) = this.dialog_mut() {
                        set(&mut d.data, Some(!value));
                    }
                    cx.notify();
                },
            )),
        );
        if let Some(text) = hover {
            row = row.child(hint(SharedString::from(format!("{id}-hint")), text));
        }
        row.child(self.reset_button(id, overridden, move |h| set(h, None), cx))
    }

    fn reset_button(
        &self,
        id: &'static str,
        overridden: bool,
        reset: impl Fn(&mut Highlight) + 'static,
        cx: &mut Context<Self>,
    ) -> Div {
        if !overridden {
            return div();
        }
        div().child(
            div()
                .id(SharedString::from(format!("{id}-reset")))
                .px(px(6.0))
                .cursor_pointer()
                .text_color(color(NAV))
                .hover(|s| s.underline())
                .tooltip(tip("Reset to default"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(d) = this.dialog_mut() {
                        reset(&mut d.data);
                    }
                    cx.notify();
                }))
                .child("↺"),
        )
    }

    fn form_row(label: &str, control: impl IntoElement) -> Div {
        div()
            .flex()
            .items_center()
            .gap(px(12.0))
            .child(div().flex_none().w(px(170.0)).child(label.to_owned()))
            .child(control)
    }

    /// The configure dialog, over the settings.
    pub(super) fn highlight_dialog_overlay(&mut self, cx: &mut Context<Self>) -> Option<Div> {
        let dialog = self.highlights.dialog.as_ref()?;
        let h = dialog.data.clone();
        let (name_in, text_in, color_in) = (
            dialog.name.clone(),
            dialog.text.clone(),
            dialog.color.clone(),
        );
        let info = h.kind.info();
        let type_name = format!("{} highlight", info.type_name);

        let mut form = div().flex().flex_col().gap(px(6.0));
        form = form.child(
            div()
                .text_size(px(15.0))
                .text_color(color(TITLE))
                .child(format!("Editing {type_name}")),
        );
        if let Some(d) = model::description(&h.kind) {
            form = form.child(div().text_color(color(DESCRIPTION)).child(d));
        }
        form = form.child(self.flag_row(
            "hl-d-enabled",
            "Enabled",
            h.is_enabled(),
            h.enabled.is_some(),
            set_enabled,
            None,
            cx,
        ));
        let placeholder = {
            let mut unnamed = h.clone();
            unnamed.name.clear();
            unnamed.display_name()
        };
        form = form.child(Self::form_row(
            "Name",
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(field_frame("hl-d-name", true).w(px(220.0)).child(name_in))
                .child(
                    div()
                        .text_color(color(DESCRIPTION))
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .child(format!("Default: {placeholder}")),
                ),
        ));
        if let Some((label, _)) = kind_text(&h.kind) {
            form = form.child(Self::form_row(
                label,
                field_frame("hl-d-text", true).w(px(300.0)).child(text_in),
            ));
        }
        match &h.kind {
            Kind::Badge { badge_name } => {
                let selected = TWITCH_BADGES.iter().position(|(_, id)| id == badge_name);
                let current = selected.map_or("", |i| TWITCH_BADGES[i].0);
                let choice = self.choice(
                    "hl-d-badge",
                    current,
                    TWITCH_BADGES
                        .iter()
                        .map(|(n, _)| SharedString::from(*n))
                        .collect(),
                    selected,
                    true,
                    Rc::new(|this, i, _, _| {
                        if let Some(d) = this.dialog_mut() {
                            d.data.kind = Kind::Badge {
                                badge_name: TWITCH_BADGES[i].1.to_owned(),
                            };
                        }
                    }),
                    cx,
                );
                form = form.child(Self::form_row("Badge", choice));
            }
            Kind::Message {
                regex,
                case_sensitive,
                ..
            } => {
                form = form
                    .child(self.flag_row(
                        "hl-d-regex",
                        "Regex",
                        regex.unwrap_or(false),
                        regex.is_some(),
                        set_regex,
                        None,
                        cx,
                    ))
                    .child(
                        div()
                            .id("hl-d-regex-help")
                            .text_color(color(0x9999ff))
                            .cursor_pointer()
                            .hover(|s| s.underline())
                            .on_click(|_, _, cx| cx.open_url("https://wiki.chatterino.com/Regex/"))
                            .child("Regex help"),
                    )
                    .child(self.flag_row(
                        "hl-d-case",
                        "Case sensitive",
                        case_sensitive.unwrap_or(false),
                        case_sensitive.is_some(),
                        set_case,
                        None,
                        cx,
                    ));
            }
            Kind::Announcements {
                override_colored_announcements,
            } => {
                form = form.child(self.flag_row(
                    "hl-d-override",
                    "Override colored announcements",
                    override_colored_announcements.unwrap_or(false),
                    override_colored_announcements.is_some(),
                    set_override,
                    Some(
                        "If enabled, colored announcements will show up with your \
                         selected Announcements highlight color.",
                    ),
                    cx,
                ));
            }
            _ => {}
        }

        // The outcome group.
        let mut outcome = div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .p(px(8.0))
            .border_1()
            .border_color(color(BORDER))
            .rounded(px(3.0))
            .child("When highlight matches:")
            .child(self.flag_row(
                "hl-d-mentions",
                "Show message in mentions",
                h.show_in_mentions(),
                h.outcome.show_in_mentions.is_some(),
                set_mentions,
                None,
                cx,
            ))
            .child(self.flag_row(
                "hl-d-alert",
                "Flash taskbar",
                h.alert(),
                h.outcome.alert.is_some(),
                set_alert,
                None,
                cx,
            ));

        // Background color: a hex field, presets and "disable".
        let current = h.background_color();
        let mut swatches = div().flex().items_center().gap(px(4.0));
        for (i, c) in SWATCHES.iter().copied().enumerate() {
            swatches = swatches.child(
                div()
                    .id(("hl-swatch", i))
                    .size(px(18.0))
                    .border_1()
                    .border_color(color(BORDER))
                    .cursor_pointer()
                    .bg(gpui_color(c))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let input = this.dialog_mut().map(|d| {
                            d.data.outcome.background_color = Some(Background::Color(c));
                            d.color.clone()
                        });
                        if let Some(input) = input {
                            input.update(cx, |i, cx| {
                                i.set_text_and_cursor(&c.to_hex_argb(), usize::MAX, cx)
                            });
                        }
                        cx.notify();
                    })),
            );
        }
        let color_row = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                div()
                    .flex_none()
                    .size(px(22.0))
                    .border_1()
                    .border_color(color(BORDER))
                    .when_some(current, |d, c| d.bg(gpui_color(c))),
            )
            .child(field_frame("hl-d-color", true).w(px(110.0)).child(color_in))
            .child(swatches)
            .child(
                button("hl-d-color-off", "Disable", current.is_some()).on_click(cx.listener(
                    |this, _, _, cx| {
                        let input = this.dialog_mut().map(|d| {
                            d.data.outcome.background_color = Some(Background::None);
                            d.color.clone()
                        });
                        if let Some(input) = input {
                            input.update(cx, |i, cx| i.set_text_and_cursor("", 0, cx));
                        }
                        cx.notify();
                    },
                )),
            )
            .when(h.outcome.background_color.is_some(), |d| {
                d.child(
                    div()
                        .id("hl-d-color-reset")
                        .px(px(6.0))
                        .cursor_pointer()
                        .text_color(color(NAV))
                        .hover(|s| s.underline())
                        .tooltip(tip("Reset to default"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            let input = this.dialog_mut().map(|d| {
                                d.data.outcome.background_color = None;
                                (d.color.clone(), d.data.background_color())
                            });
                            if let Some((input, default)) = input {
                                let hex = default.map(Rgba::to_hex_argb).unwrap_or_default();
                                input.update(cx, |i, cx| {
                                    i.set_text_and_cursor(&hex, usize::MAX, cx)
                                });
                            }
                            cx.notify();
                        }))
                        .child("↺"),
                )
            });
        outcome = outcome.child(Self::form_row("Background color", color_row));
        // Play sound.
        let sound = model::sound_info(&h);
        let mut items: Vec<SharedString> = vec!["None".into()];
        items.extend(
            DEFAULT_SOUNDS
                .iter()
                .map(|d| SharedString::from(d.display_name)),
        );
        items.push("Custom sound...".into());
        let selected = if sound.current.is_empty() {
            Some(0)
        } else {
            DEFAULT_SOUNDS
                .iter()
                .position(|d| d.id == sound.current)
                .map(|i| i + 1)
        };
        let sound_choice = self.choice(
            "hl-d-sound",
            &sound.selected,
            items,
            selected,
            true,
            Rc::new(|this, i, _, cx| {
                if i == 0 || i <= DEFAULT_SOUNDS.len() {
                    let value = if i == 0 {
                        String::new()
                    } else {
                        DEFAULT_SOUNDS[i - 1].id.to_owned()
                    };
                    if let Some(d) = this.dialog_mut() {
                        d.data.outcome.sound = Some(value);
                    }
                    return;
                }
                let paths = cx.prompt_for_paths(PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: false,
                    prompt: Some("Open Sound".into()),
                });
                cx.spawn(async move |this, cx| {
                    if let Ok(Ok(Some(paths))) = paths.await
                        && let Some(file) = paths.into_iter().next()
                    {
                        let _ = this.update(cx, |this, cx| {
                            if let Some(d) = this.dialog_mut() {
                                d.data.outcome.sound = Some(model::file_url(&file));
                            }
                            cx.notify();
                        });
                    }
                })
                .detach();
            }),
            cx,
        );
        let has_sound = !sound.current.is_empty();
        outcome = outcome
            .child(Self::form_row(
                "Play sound",
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(sound_choice)
                    .child(self.reset_button(
                        "hl-d-sound",
                        h.outcome.sound.is_some(),
                        |h| h.outcome.sound = None,
                        cx,
                    )),
            ))
            .child(
                div()
                    .text_color(color(DESCRIPTION))
                    .child(sound.status.clone()),
            )
            .child(
                div()
                    .flex()
                    .child(
                        button("hl-d-test", "Test sound", has_sound).on_click(cx.listener(
                            |this, _, _, _| {
                                if let Some(sound) = this.dialog_mut().and_then(|d| d.data.sound())
                                {
                                    chatterino_session::sound::play(&sound);
                                }
                            },
                        )),
                    ),
            );

        let panel = div()
            .id("hl-dialog")
            .w(px(700.0))
            .max_h(px(560.0))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .p(px(12.0))
            .rounded(px(4.0))
            .border_1()
            .border_color(color(BORDER))
            .bg(color(WINDOW_BG))
            .child(form)
            .child(outcome)
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(6.0))
                    .child(button("hl-d-ok", "Ok", true).on_click(
                        cx.listener(|this, _, _, cx| this.finish_highlight_dialog(true, cx)),
                    ))
                    .child(button("hl-d-cancel", "Cancel", true).on_click(
                        cx.listener(|this, _, _, cx| this.finish_highlight_dialog(false, cx)),
                    )),
            );
        Some(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .bg(rgba(0x0000_0080))
                .occlude()
                .child(panel),
        )
    }
}
