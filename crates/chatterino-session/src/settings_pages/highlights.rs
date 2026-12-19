//! The Highlights page's model.
//!
//! Ported from `widgets/settingspages/HighlightingPage.cpp` and
//! `controllers/highlights/HighlightBlacklistModel.cpp`.

use chatterino_core::highlights::{
    BlacklistUser, Highlight, HighlightSettings, Kind, TWITCH_BADGES, resolve_default_sound,
};
use chatterino_settings::Settings;

use super::table::{Column, ColumnKind, Row};

pub const BLACKLIST_COLUMNS: [Column; 2] = [
    Column::new("Username", ColumnKind::Text, true),
    Column::new("Enable\nregex", ColumnKind::Check, false),
];

impl Row for BlacklistUser {
    fn text(&self, column: usize) -> String {
        if column == 0 {
            self.pattern.clone()
        } else {
            String::new()
        }
    }

    fn set_text(&mut self, column: usize, value: String) {
        if column == 0 {
            self.pattern = value;
        }
    }

    fn check(&self, column: usize) -> bool {
        column == 1 && self.regex
    }

    fn set_check(&mut self, column: usize, value: bool) {
        if column == 1 {
            self.regex = value;
        }
    }
}

pub fn load(settings: &Settings) -> HighlightSettings {
    HighlightSettings::from_values(
        settings.get_raw(HighlightSettings::HIGHLIGHTS_PATH),
        settings.get_raw(HighlightSettings::BLACKLIST_PATH),
    )
}

pub fn store_highlights(settings: &mut Settings, s: &HighlightSettings) {
    settings.set_raw(HighlightSettings::HIGHLIGHTS_PATH, s.highlights_value());
}

/// `HighlightBlacklistModel::getEmptyRow`'s row.
pub fn new_blacklist_user() -> BlacklistUser {
    BlacklistUser {
        pattern: "blacklisted user".to_owned(),
        regex: false,
    }
}

/// Writes the blacklist back, leaving the highlights alone.
pub fn store_blacklist(settings: &mut Settings, blacklist: &[BlacklistUser]) {
    let mut all = load(settings);
    all.blacklist = blacklist.to_vec();
    settings.set_raw(HighlightSettings::BLACKLIST_PATH, all.blacklist_value());
}

/// Tips shown at the top of the page, one picked at launch.
pub const TIPS: [&str; 3] = [
    "Filter highlights are handy for advanced highlights.",
    "User highlights highlight any message from the given user.",
    "You can edit a highlight by double-clicking it.",
];

pub const BLACKLIST_NOTE: &str =
    "Disable notification sounds and highlights from certain users (e.g. bots).";

pub const ALWAYS_PLAY_SOUND_LABEL: &str = "Play highlight sound even when Rusterino is focused";
pub const LONG_ALERTS_LABEL: &str =
    "Flash taskbar only stops highlighting when Rusterino is focused";

/// The kinds of the Add menu: its label and a fresh highlight's kind.
pub fn add_menu() -> [(&'static str, Kind); 4] {
    [
        (
            "Message highlight",
            Kind::Message {
                pattern: "my phrase".to_owned(),
                regex: None,
                case_sensitive: None,
            },
        ),
        (
            "User highlight",
            Kind::User {
                username: "highlighted user".to_owned(),
            },
        ),
        (
            "Badge highlight",
            Kind::Badge {
                badge_name: TWITCH_BADGES[0].1.to_owned(),
            },
        ),
        (
            "Filter highlight",
            Kind::Filter {
                filter_text: "message.content contains \"my phrase\"".to_owned(),
            },
        ),
    ]
}

/// The `DESCRIPTION` of the types that have one.
pub fn description(kind: &Kind) -> Option<&'static str> {
    match kind {
        Kind::Filter { .. } => Some(
            "Filters allow you to create more complex highlights.\n\
             See wiki.chatterino.com/Filters for more information.",
        ),
        Kind::UncategorizedNotification => Some(
            "Any notification that isn't categorized,\nor too rare to have its own category.\n\
             Examples include subscription upgrades from Prime subs.",
        ),
        Kind::Whispers => Some(
            "The background color only applies to inline whispers if\nthe \
             \"Show Twitch whispers inline\" setting is enabled.",
        ),
        _ => None,
    }
}

/// What the dialog's "Play sound" row shows for a highlight.
pub struct SoundInfo {
    /// The effective sound: a built-in ID, a URL, or empty for none.
    pub current: String,
    /// The dropdown's text.
    pub selected: String,
    /// The line next to it.
    pub status: String,
}

pub fn sound_info(h: &Highlight) -> SoundInfo {
    let current = h
        .outcome
        .sound
        .clone()
        .unwrap_or_else(|| h.kind.info().sound.map(str::to_owned).unwrap_or_default());
    let (selected, status) = if current.is_empty() {
        ("None".to_owned(), "Not playing any sound".to_owned())
    } else if let Some(d) = resolve_default_sound(&current) {
        (
            d.display_name.to_owned(),
            format!("Playing bill-tin {}", d.display_name),
        )
    } else {
        (file_name(&current), format!("Playing custom {current}"))
    };
    SoundInfo {
        current,
        selected,
        status,
    }
}

/// `QUrl::fileName`.
pub fn file_name(url: &str) -> String {
    url.rsplit(['/', '\\']).next().unwrap_or(url).to_owned()
}

/// `QUrl::fromLocalFile(..).toString()`.
pub fn file_url(path: &std::path::Path) -> String {
    let p = path.to_string_lossy().replace('\\', "/");
    if p.starts_with('/') {
        format!("file://{p}")
    } else {
        format!("file:///{p}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sound_urls() {
        assert_eq!(
            file_url(std::path::Path::new("C:\\a\\ping.wav")),
            "file:///C:/a/ping.wav"
        );
        assert_eq!(file_name("file:///C:/a/ping.wav"), "ping.wav");
    }

    #[test]
    fn blacklist_store_keeps_highlights() {
        let mut settings = Settings::in_memory();
        store_blacklist(&mut settings, &[new_blacklist_user()]);
        let all = load(&settings);
        assert_eq!(all.blacklist, [new_blacklist_user()]);
        assert_eq!(all.highlights.len(), 12);
    }

    #[test]
    fn defaults_load_and_store() {
        let mut settings = Settings::in_memory();
        let mut all = load(&settings);
        assert_eq!(all.highlights.len(), 12);
        all.highlights[0].enabled = Some(false);
        store_highlights(&mut settings, &all);
        assert_eq!(load(&settings).highlights[0].enabled, Some(false));
    }
}
