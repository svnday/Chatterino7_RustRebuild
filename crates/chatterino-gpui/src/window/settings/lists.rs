//! The settings pages that are mostly a table: Nicknames, Ignores and
//! Live Notifications.
//!
//! Ported from `widgets/settingspages/NicknamesPage.cpp`,
//! `IgnoresPage.cpp` and `NotificationPage.cpp`, like the egui pages;
//! the rows, texts and setting rows are shared through
//! `chatterino_session::settings_pages`.

use chatterino_session::settings_pages::tabs::Tab;
use chatterino_session::settings_pages::view::PageContext;
use chatterino_session::settings_pages::{
    commands, filters, highlights, ignores, nicknames, notifications,
};
use chatterino_settings::keys;
use chatterino_settings::nicknames::Nickname;
use gpui::{
    AnyElement, App, Context, PathPromptOptions, SharedString, Window, div, prelude::*, px,
};

use super::SettingsWindow;
use super::table::{List, RowList, Store, TableId, TableOptions};
use super::widgets::{color, *};

/// The two tabs of the Ignores and Live Notifications pages
/// (`QTabWidget`).
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(super) enum SubTab {
    #[default]
    First,
    Second,
    Third,
}

impl SettingsWindow {
    /// A table's rows, read from the settings.
    pub(super) fn table_rows(&self, id: TableId, cx: &App) -> Option<Box<dyn RowList>> {
        let chat = self.chat.upgrade()?;
        let chat = chat.read(cx);
        let settings = &chat.session.settings;
        Some(match id {
            TableId::Nicknames => Box::new(List {
                rows: chatterino_settings::nicknames::load(settings),
                new_row: Nickname::placeholder,
                store: Store::Settings(chatterino_settings::nicknames::store),
            }),
            TableId::IgnoredPhrases => Box::new(List {
                rows: ignores::load(settings),
                new_row: ignores::new_phrase,
                store: Store::Settings(ignores::store),
            }),
            TableId::NotifiedChannels => Box::new(List {
                rows: notifications::load_channels(settings),
                new_row: notifications::new_channel,
                store: Store::Settings(notifications::store_channels),
            }),
            TableId::Commands => Box::new(List {
                rows: commands::rows(chat.commands.custom_commands()),
                new_row: || commands::CommandRow {
                    command: commands::new_command(),
                    duplicate: false,
                },
                store: Store::Window(|this, rows, cx| {
                    let edited = rows.iter().map(|r| r.command.clone()).collect();
                    this.set_commands(edited, cx);
                }),
            }),
            TableId::LoggedChannels | TableId::ModerationActions => {
                return Self::moderation_rows(id, settings);
            }
            TableId::HighlightBlacklist => Box::new(List {
                rows: highlights::load(settings).blacklist,
                new_row: highlights::new_blacklist_user,
                store: Store::Settings(highlights::store_blacklist),
            }),
            TableId::Filters => Box::new(List {
                rows: filters::load(settings),
                new_row: filters::quick_add_record,
                store: Store::Settings(filters::store),
            }),
        })
    }

    /// A small tab bar (`QTabWidget`).
    pub(super) fn sub_tabs(
        &self,
        page: Tab,
        current: SubTab,
        names: &[&'static str],
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let mut bar = div()
            .flex()
            .flex_none()
            .gap(px(2.0))
            .border_b_1()
            .border_color(color(BORDER));
        for (tab, name) in [SubTab::First, SubTab::Second, SubTab::Third]
            .into_iter()
            .zip(names.iter().copied())
        {
            let active = tab == current;
            bar = bar.child(
                div()
                    .id(SharedString::from(format!("subtab-{page:?}-{tab:?}")))
                    .px(px(12.0))
                    .py(px(5.0))
                    .cursor_pointer()
                    .when(active, |t| t.bg(color(CONTROL_BG)).text_color(color(TITLE)))
                    .when(!active, |t| t.hover(|s| s.bg(color(0x2c2c2c))))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.sub_tabs.insert(page, tab);
                        cx.notify();
                    }))
                    .child(name),
            );
        }
        bar
    }

    pub(super) fn sub_tab(&self, page: Tab) -> SubTab {
        self.sub_tabs.get(&page).copied().unwrap_or_default()
    }

    /// `NicknamesPage`.
    pub(super) fn nicknames_page(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let table = self.table(
            TableId::Nicknames,
            TableOptions::new(&nicknames::COLUMNS, &nicknames::SEARCHED),
            Vec::new(),
            cx,
        );
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(div().flex_none().child(nicknames::NOTE))
            .child(div().flex_1().min_h_0().child(table))
            .into_any_element()
    }

    /// `IgnoresPage`: "Messages" (ignored phrases) and "Users".
    pub(super) fn ignores_page(
        &mut self,
        page_ctx: &PageContext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let current = self.sub_tab(Tab::Ignores);
        let tabs = self.sub_tabs(Tab::Ignores, current, &["Messages", "Users"], cx);
        let content = match current {
            SubTab::First => {
                let table = self.table(
                    TableId::IgnoredPhrases,
                    TableOptions::new(&ignores::COLUMNS, &[]),
                    vec![regex_link("ignores-regex").into_any_element()],
                    cx,
                );
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(div().flex_none().child(ignores::MESSAGES_NOTE))
                    .child(div().flex_1().min_h_0().child(table))
                    .into_any_element()
            }
            SubTab::Second | SubTab::Third => {
                let items = self.ignores_users.clone();
                let rows = self.rows(Tab::Ignores, &items, false, page_ctx, window, cx);
                let mut users = page_ctx.blocked_users.clone();
                users.sort_by_key(|u| u.to_lowercase());
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(div().flex_none().h(px(150.0)).child(rows))
                    .child(
                        div()
                            .id("blocked-users")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .p(px(4.0))
                            .bg(color(0x1a1a1a))
                            .children(users.into_iter().map(|u| div().child(u))),
                    )
                    .into_any_element()
            }
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(tabs)
            .child(div().flex_1().min_h_0().child(content))
            .into_any_element()
    }

    /// `NotificationPage`: "Options" and "Selected Channels", with the
    /// custom sound below.
    pub(super) fn notifications_page(
        &mut self,
        page_ctx: &PageContext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let current = self.sub_tab(Tab::LiveNotifications);
        let tabs = self.sub_tabs(
            Tab::LiveNotifications,
            current,
            &["Options", "Selected Channels"],
            cx,
        );
        let content = match current {
            SubTab::First => {
                let items = self.notify_options.clone();
                self.rows(Tab::LiveNotifications, &items, false, page_ctx, window, cx)
                    .into_any_element()
            }
            SubTab::Second | SubTab::Third => {
                let table = self.table(
                    TableId::NotifiedChannels,
                    TableOptions::new(&notifications::COLUMNS, &[]),
                    Vec::new(),
                    cx,
                );
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(div().flex_none().child(notifications::CHANNELS_NOTE))
                    .child(div().flex_1().min_h_0().child(table))
                    .into_any_element()
            }
        };
        let custom = self
            .settings(cx)
            .is_some_and(|s| s.get(&keys::NOTIFICATION_CUSTOM_SOUND));
        let sound = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(10.0))
            .child(
                checkbox("custom-sound", "Custom sound", custom, true).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.update_settings(cx, |s| {
                            s.set(&keys::NOTIFICATION_CUSTOM_SOUND, !custom);
                        });
                    },
                )),
            )
            .child(
                button("custom-sound-file", "Select custom sound file", true).on_click(
                    cx.listener(|_, _, _, cx| {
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
                                    this.update_settings(cx, |s| {
                                        s.set(
                                            &keys::NOTIFICATION_PATH_SOUND,
                                            file.display().to_string(),
                                        );
                                    });
                                });
                            }
                        })
                        .detach();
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
            .child(sound)
            .into_any_element()
    }
}

/// `EditableModelView::addRegexHelpLink`.
fn regex_link(id: &'static str) -> impl IntoElement {
    div()
        .id(id)
        .text_color(color(0x9999ff))
        .cursor_pointer()
        .hover(|s| s.underline())
        .on_click(|_, _, cx| cx.open_url(ignores::REGEX_HELP_URL))
        .child("regex info")
}
