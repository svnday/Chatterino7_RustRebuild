//! The Highlights page.
//!
//! Ported from `widgets/settingspages/HighlightingPage.cpp`,
//! `HighlightingWidget.cpp`, `controllers/highlights/Model.cpp`,
//! `controllers/highlights/ConfigureDialog.cpp` and
//! `controllers/highlights/HighlightBlacklistModel.cpp`.

use chatterino_core::highlights::{
    Background, DEFAULT_SOUNDS, Highlight, HighlightSettings, Kind, Rgba, TWITCH_BADGES,
    resolve_default_sound,
};
use chatterino_settings::{Settings, keys};
use eframe::egui;

use super::ignores::{REGEX_HELP_URL, tab_bar};
use super::table::{EditableTable, TableOptions};
use chatterino_core::highlights::BlacklistUser;
pub use chatterino_session::settings_pages::highlights::*;

macro_rules! button_icon {
    ($name:literal) => {
        egui::include_image!(concat!("../../../../resources/buttons/", $name))
    };
}
macro_rules! settings_icon {
    ($name:literal) => {
        egui::include_image!(concat!("../../../../resources/settings/", $name))
    };
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum HighlightsTab {
    #[default]
    Highlights,
    Blacklist,
}

/// `ConfigureCloseBehaviour`: what closing the dialog without Ok does.
#[derive(Clone, Copy, PartialEq, Eq)]
enum CloseBehaviour {
    Cancel,
    /// A highlight added from the Add menu is dropped again.
    Remove,
}

/// `highlights::ConfigureDialog`: edits a copy of one highlight.
struct ConfigureDialog {
    data: Highlight,
    close: CloseBehaviour,
}

pub struct HighlightsPage {
    tab: HighlightsTab,
    selected: Option<usize>,
    blacklist_table: EditableTable,
    dialog: Option<ConfigureDialog>,
    tip: &'static str,
}

impl Default for HighlightsPage {
    fn default() -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos() as usize);
        Self {
            tab: HighlightsTab::default(),
            selected: None,
            blacklist_table: EditableTable::default(),
            dialog: None,
            tip: TIPS[nanos % TIPS.len()],
        }
    }
}

fn color32(c: Rgba) -> egui::Color32 {
    egui::Color32::from_rgba_unmultiplied(c.r, c.g, c.b, c.a)
}

fn type_icon(kind: &Kind) -> egui::ImageSource<'static> {
    match kind {
        Kind::Message { .. } => button_icon!("text.svg"),
        Kind::User { .. } => settings_icon!("accounts.svg"),
        Kind::Badge { .. } => button_icon!("shield.svg"),
        Kind::Filter { .. } => settings_icon!("filters.svg"),
        _ => button_icon!("settings-darkMode.svg"),
    }
}

impl HighlightsPage {
    pub fn show(&mut self, ui: &mut egui::Ui, settings: &mut Settings) {
        // MISC sits below the tabs: lay it out first from the bottom.
        egui::Panel::bottom("highlight-misc")
            .show_separator_line(false)
            .frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(0, 4)))
            .show(ui, |ui| {
                checkbox(
                    ui,
                    settings,
                    &keys::HIGHLIGHT_ALWAYS_PLAY_SOUND,
                    "Play highlight sound even when Rusterino is focused",
                );
                checkbox(
                    ui,
                    settings,
                    &keys::LONG_ALERTS,
                    "Flash taskbar only stops highlighting when Rusterino is focused",
                );
            });
        tab_bar(
            ui,
            &mut self.tab,
            &[
                (HighlightsTab::Highlights, "Highlights"),
                (HighlightsTab::Blacklist, "Blacklisted Users"),
            ],
        );
        match self.tab {
            HighlightsTab::Highlights => self.highlights(ui, settings),
            HighlightsTab::Blacklist => self.blacklist(ui, settings),
        }
        self.configure_dialog(ui.ctx(), settings);
    }

    fn blacklist(&mut self, ui: &mut egui::Ui, settings: &mut Settings) {
        ui.label("Disable notification sounds and highlights from certain users (e.g. bots).");
        let mut all = load(settings);
        let mut regex_link = |ui: &mut egui::Ui| {
            ui.hyperlink_to(
                egui::RichText::new("regex info").color(egui::Color32::from_rgb(0x99, 0x99, 0xff)),
                REGEX_HELP_URL,
            );
        };
        let response = self.blacklist_table.show(
            ui,
            &mut all.blacklist,
            TableOptions {
                id: "highlight-blacklist",
                columns: &BLACKLIST_COLUMNS,
                movable: true,
                show_header: true,
                search: ("", &[]),
                extra_buttons: Some(&mut regex_link),
            },
        );
        if response.add_pressed {
            all.blacklist.push(BlacklistUser {
                pattern: "blacklisted user".to_owned(),
                regex: false,
            });
        }
        if response.changed || response.add_pressed {
            settings.set_raw(HighlightSettings::BLACKLIST_PATH, all.blacklist_value());
        }
    }

    fn highlights(&mut self, ui: &mut egui::Ui, settings: &mut Settings) {
        let mut all = load(settings);
        let mut changed = false;
        let len = all.highlights.len();
        if self.selected.is_some_and(|s| s >= len) {
            self.selected = None;
        }

        ui.label(format!(
            "Highlights are evaluated from top to bottom. {}",
            self.tip
        ));

        ui.horizontal(|ui| {
            ui.menu_button("Add", |ui| {
                let added = [
                    (
                        button_icon!("text.svg"),
                        "Message highlight",
                        Kind::Message {
                            pattern: "my phrase".to_owned(),
                            regex: None,
                            case_sensitive: None,
                        },
                    ),
                    (
                        settings_icon!("accounts.svg"),
                        "User highlight",
                        Kind::User {
                            username: "highlighted user".to_owned(),
                        },
                    ),
                    (
                        button_icon!("shield.svg"),
                        "Badge highlight",
                        Kind::Badge {
                            badge_name: TWITCH_BADGES[0].1.to_owned(),
                        },
                    ),
                    (
                        settings_icon!("filters.svg"),
                        "Filter highlight",
                        Kind::Filter {
                            filter_text: "message.content contains \"my phrase\"".to_owned(),
                        },
                    ),
                ];
                for (icon, label, kind) in added {
                    let item = egui::Button::image_and_text(
                        egui::Image::new(icon).fit_to_exact_size(egui::vec2(14.0, 14.0)),
                        label,
                    );
                    if ui.add(item).clicked() && self.dialog.is_none() {
                        let h = Highlight::user_defined(kind);
                        all.highlights.push(h.clone());
                        self.selected = Some(all.highlights.len() - 1);
                        self.dialog = Some(ConfigureDialog {
                            data: h,
                            close: CloseBehaviour::Remove,
                        });
                        changed = true;
                        ui.close();
                    }
                }
            });
            let selected = self.selected;
            if ui
                .add_enabled(
                    selected.is_some(),
                    egui::Button::image_and_text(
                        egui::Image::new(button_icon!("edit.svg"))
                            .fit_to_exact_size(egui::vec2(14.0, 14.0)),
                        "Edit...",
                    ),
                )
                .clicked()
                && let Some(i) = selected
            {
                self.open(all.highlights[i].clone(), CloseBehaviour::Cancel);
            }
            if ui
                .add_enabled(
                    selected.is_some_and(|s| s > 0),
                    egui::Button::new("Move up"),
                )
                .clicked()
                && let Some(i) = selected
            {
                all.highlights.swap(i, i - 1);
                self.selected = Some(i - 1);
                changed = true;
            }
            if ui
                .add_enabled(
                    selected.is_some_and(|s| s + 1 < len),
                    egui::Button::new("Move down"),
                )
                .clicked()
                && let Some(i) = selected
            {
                all.highlights.swap(i, i + 1);
                self.selected = Some(i + 1);
                changed = true;
            }
            // Only user-defined highlights are removable.
            let removable = selected
                .and_then(|i| all.highlights.get(i))
                .is_some_and(|h| h.kind.is_user_defined());
            if ui
                .add_enabled(removable, egui::Button::new("Remove"))
                .clicked()
                && let Some(i) = selected
            {
                all.highlights.remove(i);
                self.selected = None;
                changed = true;
            }
        });
        ui.add_space(4.0);

        let row_height = ui.spacing().interact_size.y + 4.0;
        let mut open = None;
        egui_extras::TableBuilder::new(ui)
            .id_salt("highlights")
            .striped(true)
            .sense(egui::Sense::click())
            .auto_shrink([false, false])
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
            .column(egui_extras::Column::exact(100.0))
            .column(egui_extras::Column::remainder().clip(true))
            .column(egui_extras::Column::exact(32.0))
            .body(|mut body| {
                for (i, h) in all.highlights.iter_mut().enumerate() {
                    body.row(row_height, |mut row| {
                        row.set_selected(self.selected == Some(i));
                        let enabled = h.is_enabled();
                        row.col(|ui| {
                            let mut on = enabled;
                            let text = if enabled { "Enabled" } else { "Disabled" };
                            if ui.checkbox(&mut on, text).changed() {
                                h.enabled = Some(on);
                                changed = true;
                            }
                        });
                        row.col(|ui| {
                            ui.add(
                                egui::Image::new(type_icon(&h.kind))
                                    .fit_to_exact_size(egui::vec2(14.0, 14.0)),
                            );
                            let mut text = egui::RichText::new(h.display_name());
                            if !h.name.is_empty() {
                                text = text.italics();
                            }
                            if !enabled {
                                text = text.color(ui.visuals().weak_text_color());
                            }
                            ui.add(egui::Label::new(text).truncate().selectable(false));
                        });
                        row.col(|ui| {
                            let rect = ui.max_rect();
                            if let Some(c) = h.background_color() {
                                ui.painter().rect_filled(rect, 0.0, color32(c));
                            }
                            let icon = if h.sound().is_some() {
                                button_icon!("music-note-1.svg")
                            } else {
                                button_icon!("speaker-mute.svg")
                            };
                            ui.add(
                                egui::Image::new(icon).fit_to_exact_size(egui::vec2(14.0, 14.0)),
                            );
                        });
                        let r = row.response();
                        if r.clicked() {
                            self.selected = Some(i);
                        }
                        if r.double_clicked() {
                            self.selected = Some(i);
                            open = Some(h.clone());
                        }
                    });
                }
            });
        if let Some(h) = open {
            self.open(h, CloseBehaviour::Cancel);
        }
        if changed {
            store_highlights(settings, &all);
        }
    }

    fn open(&mut self, data: Highlight, close: CloseBehaviour) {
        // Only one dialog at a time.
        if self.dialog.is_none() {
            self.dialog = Some(ConfigureDialog { data, close });
        }
    }

    fn configure_dialog(&mut self, ctx: &egui::Context, settings: &mut Settings) {
        let Some(dialog) = &mut self.dialog else {
            return;
        };
        let type_name = format!("{} highlight", dialog.data.kind.info().type_name);
        let mut done = None;
        let mut window_open = true;
        egui::Window::new(format!("Rusterino - Editing {type_name}"))
            .id(egui::Id::unique("highlight-configure"))
            .open(&mut window_open)
            .collapsible(false)
            .resizable(true)
            .default_size([515.0, 500.0])
            .show(ctx, |ui| {
                ui.label(egui::RichText::new(&type_name).strong());
                if let Some(d) = description(&dialog.data.kind) {
                    ui.label(d);
                }
                ui.add_space(6.0);
                form(ui, &mut dialog.data);
                ui.add_space(6.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Cancel").clicked() {
                        done = Some(false);
                    }
                    if ui.button("Ok").clicked() {
                        done = Some(true);
                    }
                });
            });
        if !window_open {
            done = Some(false);
        }
        let Some(ok) = done else {
            return;
        };
        let dialog = self.dialog.take().expect("dialog is open");
        let mut all = load(settings);
        let index = all.highlights.iter().position(|h| h.id == dialog.data.id);
        match (ok, index) {
            (true, Some(i)) => all.highlights[i] = dialog.data,
            (true, None) => {
                tracing::warn!(
                    "Attempted to edit {} but it is missing. Was it removed?",
                    dialog.data.id
                );
                return;
            }
            (false, Some(i)) if dialog.close == CloseBehaviour::Remove => {
                all.highlights.remove(i);
            }
            (false, _) => return,
        }
        store_highlights(settings, &all);
    }
}

fn checkbox(
    ui: &mut egui::Ui,
    settings: &mut Settings,
    key: &chatterino_settings::Setting<bool>,
    text: &str,
) {
    let mut value = settings.get(key);
    if ui.checkbox(&mut value, text).changed() {
        settings.set(key, value);
    }
}

/// A form row with a "Reset to default" context menu (`addSettingMenu`).
/// Returns true when reset was picked.
fn row_with_reset(
    ui: &mut egui::Ui,
    label: &str,
    widget: impl FnOnce(&mut egui::Ui) -> egui::Response,
    extra_menu: impl FnOnce(&mut egui::Ui),
) -> bool {
    let mut reset = false;
    let l = ui.label(label);
    let w = widget(ui);
    ui.end_row();
    let mut menu = |ui: &mut egui::Ui| {
        if ui.button("Reset to default").clicked() {
            reset = true;
            ui.close();
        }
    };
    let mut extra = Some(extra_menu);
    let shown = l.union(w);
    shown.context_menu(|ui| {
        menu(ui);
        if let Some(extra) = extra.take() {
            extra(ui);
        }
    });
    reset
}

/// The dialog's form (`ConfigureDialog::ConfigureDialog`).
fn form(ui: &mut egui::Ui, h: &mut Highlight) {
    egui::Grid::new("highlight-form")
        .num_columns(2)
        .spacing([12.0, 6.0])
        .show(ui, |ui| {
            let mut enabled = h.is_enabled();
            if row_with_reset(ui, "Enabled", |ui| ui.checkbox(&mut enabled, ""), |_| {}) {
                h.enabled = None;
            } else if enabled != h.is_enabled() {
                h.enabled = Some(enabled);
            }

            ui.label("Name");
            let placeholder = {
                let mut unnamed = h.clone();
                unnamed.name.clear();
                unnamed.display_name()
            };
            ui.add(egui::TextEdit::singleline(&mut h.name).hint_text(placeholder));
            ui.end_row();

            kind_rows(ui, &mut h.kind);
        });

    ui.add_space(8.0);
    ui.group(|ui| {
        ui.label("When highlight matches:");
        egui::Grid::new("highlight-outcome")
            .num_columns(2)
            .spacing([12.0, 6.0])
            .show(ui, |ui| outcome_rows(ui, h));
    });
}

fn kind_rows(ui: &mut egui::Ui, kind: &mut Kind) {
    match kind {
        Kind::Filter { filter_text } => {
            ui.label("Filter");
            ui.text_edit_singleline(filter_text);
            ui.end_row();
        }
        Kind::Badge { badge_name } => {
            ui.label("Badge");
            let current = TWITCH_BADGES
                .iter()
                .find(|(_, id)| id == badge_name)
                .map_or("", |(name, _)| *name);
            egui::ComboBox::from_id_salt("highlight-badge")
                .selected_text(current)
                .show_ui(ui, |ui| {
                    for (name, id) in TWITCH_BADGES {
                        if ui.selectable_label(badge_name == id, name).clicked() {
                            *badge_name = id.to_owned();
                        }
                    }
                });
            ui.end_row();
        }
        Kind::User { username } => {
            ui.label("Username");
            ui.text_edit_singleline(username);
            ui.end_row();
        }
        Kind::Message {
            pattern,
            regex,
            case_sensitive,
        } => {
            ui.label("Pattern");
            ui.text_edit_singleline(pattern);
            ui.end_row();

            let mut is_regex = regex.unwrap_or(false);
            let reset = row_with_reset(
                ui,
                "Regex",
                |ui| ui.checkbox(&mut is_regex, ""),
                |ui| {
                    ui.hyperlink_to("Regex help", "https://wiki.chatterino.com/Regex/");
                },
            );
            if reset {
                *regex = None;
            } else if is_regex != regex.unwrap_or(false) {
                *regex = Some(is_regex);
            }

            let mut case = case_sensitive.unwrap_or(false);
            if row_with_reset(
                ui,
                "Case sensitive",
                |ui| ui.checkbox(&mut case, ""),
                |_| {},
            ) {
                *case_sensitive = None;
            } else if case != case_sensitive.unwrap_or(false) {
                *case_sensitive = Some(case);
            }
        }
        Kind::Announcements {
            override_colored_announcements,
        } => {
            let mut value = override_colored_announcements.unwrap_or(false);
            let reset = row_with_reset(
                ui,
                "Override colored announcements",
                |ui| {
                    ui.checkbox(&mut value, "").on_hover_text(
                        "If enabled, colored announcements will show up with your \
                         selected Announcements highlight color.",
                    )
                },
                |_| {},
            );
            if reset {
                *override_colored_announcements = None;
            } else if value != override_colored_announcements.unwrap_or(false) {
                *override_colored_announcements = Some(value);
            }
        }
        _ => {}
    }
}

fn outcome_rows(ui: &mut egui::Ui, h: &mut Highlight) {
    let mut mentions = h.show_in_mentions();
    if row_with_reset(
        ui,
        "Show message in mentions",
        |ui| ui.checkbox(&mut mentions, ""),
        |_| {},
    ) {
        h.outcome.show_in_mentions = None;
    } else if mentions != h.show_in_mentions() {
        h.outcome.show_in_mentions = Some(mentions);
    }

    let mut alert = h.alert();
    if row_with_reset(
        ui,
        "Flash taskbar",
        |ui| ui.checkbox(&mut alert, ""),
        |_| {},
    ) {
        h.outcome.alert = None;
    } else if alert != h.alert() {
        h.outcome.alert = Some(alert);
    }

    // Background color; a disabled color shows as transparent.
    let current = h.background_color();
    let mut color = current.map_or(egui::Color32::TRANSPARENT, color32);
    let mut disable = false;
    let reset = row_with_reset(
        ui,
        "Background color",
        |ui| {
            egui::color_picker::color_edit_button_srgba(
                ui,
                &mut color,
                egui::color_picker::Alpha::OnlyBlend,
            )
        },
        |ui| {
            if ui.button("Disable background color").clicked() {
                disable = true;
                ui.close();
            }
        },
    );
    if reset {
        h.outcome.background_color = None;
    } else if disable {
        h.outcome.background_color = Some(Background::None);
    } else if Some(color) != current.map(color32) {
        let [r, g, b, a] = color.to_srgba_unmultiplied();
        h.outcome.background_color = Some(Background::Color(Rgba::new(r, g, b, a)));
    }

    // Play sound.
    let sound = h
        .outcome
        .sound
        .clone()
        .unwrap_or_else(|| h.kind.info().sound.map(str::to_owned).unwrap_or_default());
    let (selected, status) = if sound.is_empty() {
        ("None".to_owned(), "Not playing any sound".to_owned())
    } else if let Some(d) = resolve_default_sound(&sound) {
        (
            d.display_name.to_owned(),
            format!("Playing bill-tin {}", d.display_name),
        )
    } else {
        (file_name(&sound), format!("Playing custom {sound}"))
    };
    let mut picked: Option<String> = None;
    let reset = row_with_reset(
        ui,
        "Play sound",
        |ui| {
            egui::ComboBox::from_id_salt("highlight-sound")
                .selected_text(&selected)
                .show_ui(ui, |ui| {
                    if ui.selectable_label(sound.is_empty(), "None").clicked() {
                        picked = Some(String::new());
                    }
                    for d in &DEFAULT_SOUNDS {
                        if ui.selectable_label(sound == d.id, d.display_name).clicked() {
                            picked = Some(d.id.to_owned());
                        }
                    }
                    if !sound.is_empty() && resolve_default_sound(&sound).is_none() {
                        let _ = ui.selectable_label(true, file_name(&sound));
                    }
                    if ui.selectable_label(false, "Custom sound...").clicked()
                        && let Some(path) = rfd::FileDialog::new()
                            .set_title("Open Sound")
                            .add_filter("Audio Files", &["mp3", "wav"])
                            .pick_file()
                    {
                        picked = Some(file_url(&path));
                    }
                })
                .response
        },
        |_| {},
    );
    if reset {
        h.outcome.sound = None;
    } else if let Some(p) = picked {
        h.outcome.sound = Some(p);
    }
    ui.label(status);
    ui.end_row();

    if ui
        .add_enabled(!sound.is_empty(), egui::Button::new("Test sound"))
        .on_disabled_hover_text("No sound selected")
        .clicked()
        && let Some(sound) = h.sound()
    {
        crate::sound::play(&sound);
    }
    ui.end_row();
}
