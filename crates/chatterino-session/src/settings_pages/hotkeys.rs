//! The Hotkeys page without a UI: its table rows, the Add / Edit hotkey
//! dialog's state and checks, and the recording of key presses.
//!
//! Ported from `widgets/settingspages/KeyboardSettingsPage.cpp`,
//! `controllers/hotkeys/HotkeyModel.cpp` (category heading rows, struck
//! out invalid actions) and `widgets/dialogs/EditHotkeyDialog.cpp`, like
//! the egui and GPUI pages. The list itself lives in
//! [`chatterino_settings::hotkeys`].

use chatterino_settings::hotkeys::{
    self, Category, Hotkey, Hotkeys, KeyCombo, KeySequence, find_action, parse_arguments,
};

use super::table::{Column, ColumnKind, Row};

pub const COLUMNS: [Column; 2] = [
    Column::new("Hotkey name", ColumnKind::ReadOnly, false).min_width(250.0),
    Column::new("Keybinding", ColumnKind::ReadOnly, true),
];
/// `filterElements` searches the names.
pub const SEARCHED: [usize; 1] = [0];

/// A row of `HotkeyModel`: a category heading or a hotkey.
pub enum HotkeyRow {
    Heading(&'static str),
    Hotkey { hotkey: Hotkey, hidden: bool },
}

impl Row for HotkeyRow {
    fn text(&self, column: usize) -> String {
        match (self, column) {
            (HotkeyRow::Heading(name), 0) => (*name).to_owned(),
            (HotkeyRow::Heading(_), _) => String::new(),
            (HotkeyRow::Hotkey { hotkey, .. }, 0) => hotkey.name.clone(),
            // `Hotkey::toString`: native text, the same as portable text
            // on Windows.
            (HotkeyRow::Hotkey { hotkey, .. }, _) => hotkey.key_sequence.to_string(),
        }
    }
    fn is_heading(&self) -> bool {
        matches!(self, HotkeyRow::Heading(_))
    }
    fn hidden(&self) -> bool {
        matches!(self, HotkeyRow::Hotkey { hidden: true, .. })
    }
    fn strikethrough(&self) -> bool {
        matches!(self, HotkeyRow::Hotkey { hotkey, .. } if !hotkey.valid_action())
    }
}

/// `HotkeyModel::beforeInsert`: a heading before each category's first
/// hotkey.
pub fn rows(hotkeys: &Hotkeys, search: &KeySequence) -> Vec<HotkeyRow> {
    let mut rows = Vec::new();
    let mut last = None;
    for hotkey in hotkeys.all() {
        if last != Some(hotkey.category) {
            rows.push(HotkeyRow::Heading(hotkey.category.display_name()));
            last = Some(hotkey.category);
        }
        rows.push(HotkeyRow::Hotkey {
            hidden: !search.is_empty() && !search.matches(&hotkey.key_sequence),
            hotkey: hotkey.clone(),
        });
    }
    rows
}

/// Records one key press into `sequence` like `QKeySequenceEdit`: the
/// first press of a recording replaces the old sequence, up to four
/// combinations fit. Returns whether the sequence changed.
pub fn record_press(sequence: &mut KeySequence, started: &mut bool, combo: KeyCombo) -> bool {
    if !*started {
        sequence.0.clear();
        *started = true;
    }
    if sequence.0.len() < 4 {
        sequence.0.push(combo);
        return true;
    }
    false
}

/// The warning under the table about hotkeys using removed actions, if
/// there are any: the text, and the note below it.
pub fn deprecated_warning(list: &Hotkeys) -> Option<(String, &'static str)> {
    let removed = list.removed_or_deprecated();
    if removed.is_empty() {
        return None;
    }
    let names: Vec<String> = removed.iter().map(|n| format!("\"{n}\"")).collect();
    Some((
        format!(
            "Some of your hotkeys use deprecated actions and will not work as expected:  {}.",
            names.join(", ")
        ),
        "You can ignore this warning after you have removed or edited the above-mentioned hotkeys.",
    ))
}

/// Removes the hotkeys of `list` whose names are not in `kept`.
pub fn remove_missing(list: &mut Hotkeys, kept: &Hotkeys) {
    let removed: Vec<usize> = list
        .all()
        .iter()
        .enumerate()
        .filter(|(_, h)| kept.by_name(&h.name).is_none())
        .map(|(i, _)| i)
        .collect();
    for i in removed.into_iter().rev() {
        list.remove_at(i);
    }
}

/// The reset confirmation's text.
pub const RESET_QUESTION: &str = "Are you sure you want to reset hotkeys to defaults?";

/// `EditHotkeyDialog`.
pub struct EditDialog {
    /// The hotkey being edited; `None` when adding.
    pub original: Option<Hotkey>,
    pub name: String,
    pub category: Category,
    pub action: String,
    pub key_sequence: KeySequence,
    pub arguments: String,
    /// The `easyArgsPicker` index, when the picker shows.
    pub easy: Option<usize>,
    pub warning: Option<String>,
    pub shown_single_key_warning: bool,
}

impl EditDialog {
    pub fn add() -> Self {
        let category = Category::SplitInput;
        let mut this = Self {
            original: None,
            name: String::new(),
            category,
            action: String::new(),
            key_sequence: KeySequence::default(),
            arguments: String::new(),
            easy: None,
            warning: None,
            shown_single_key_warning: false,
        };
        this.set_category(category);
        this
    }

    /// `setFromHotkey`.
    pub fn edit(hotkey: &Hotkey) -> Self {
        let mut this = Self::add();
        this.original = Some(hotkey.clone());
        this.set_category(hotkey.category);
        if !hotkey.valid_action() {
            this.warning = Some(
                "Invalid action, make sure you select the correct action before saving.".to_owned(),
            );
        }
        this.key_sequence = hotkey.key_sequence.clone();
        this.name = hotkey.name.clone();
        if let Some(def) = find_action(hotkey.category, &hotkey.action)
            && !def.possible_arguments.is_empty()
        {
            let found = def
                .possible_arguments
                .iter()
                .rposition(|(_, args)| args.iter().eq(hotkey.arguments.iter()));
            if let Some(i) = found {
                this.easy = Some(i);
                return this;
            }
            this.warning = Some(
                "Arguments do not match what's expected. The argument picker is not available."
                    .to_owned(),
            );
            this.easy = None;
        }
        this.arguments = hotkey.arguments.join("\n");
        this
    }

    /// `updatePossibleActions`: keeps the action if the category has it,
    /// else picks the category's first.
    pub fn set_category(&mut self, category: Category) {
        self.category = category;
        let keep = match &self.original {
            Some(o) if self.action.is_empty() || o.category == category => o.action.clone(),
            _ => self.action.clone(),
        };
        let actions = hotkeys::actions(category);
        let action = if actions.iter().any(|(id, _)| *id == keep) {
            keep
        } else {
            actions
                .first()
                .map(|(id, _)| (*id).to_owned())
                .unwrap_or_default()
        };
        self.set_action(action);
    }

    /// `updateArgumentsInput`.
    pub fn set_action(&mut self, action: String) {
        self.action = action;
        self.easy = find_action(self.category, &self.action)
            .filter(|d| d.max_count_arguments > 0 && !d.possible_arguments.is_empty())
            .map(|_| 0);
    }

    /// `afterEdit`: the hotkey to store, or `None` after showing a warning.
    pub fn accept(&mut self, list: &Hotkeys) -> Option<Hotkey> {
        let mut arguments = parse_arguments(&self.arguments);
        let editing = self.original.as_ref();
        if list.by_name(&self.name).is_some() && editing.is_none_or(|o| o.name != self.name) {
            self.warning = Some("Hotkey with this name already exists.".to_owned());
            return None;
        }
        if self.name.is_empty() {
            self.warning = Some("Hotkey name is missing".to_owned());
            return None;
        }
        let Some(first) = self.key_sequence.0.first() else {
            self.warning = Some("Key Sequence is missing".to_owned());
            return None;
        };
        if self.action.is_empty() {
            self.warning = Some("Action name cannot be empty".to_owned());
            return None;
        }
        let exempt = matches!(first.key.as_str(), "Esc" | "Enter" | "Return");
        if !exempt && !first.has_modifier() && !self.shown_single_key_warning {
            self.warning = Some(
                "Warning: using keybindings without modifiers can lead to not being\n\
                 able to use the key for the normal purpose.\n\
                 Press the submit button again to do it anyway."
                    .to_owned(),
            );
            self.shown_single_key_warning = true;
            return None;
        }
        if let Some(def) = find_action(self.category, &self.action)
            && let Some(i) = self.easy
            && let Some((_, args)) = def.possible_arguments.get(i)
        {
            arguments = args.iter().map(|a| (*a).to_owned()).collect();
        }
        let hotkey = Hotkey {
            category: self.category,
            key_sequence: self.key_sequence.clone(),
            action: self.action.clone(),
            arguments,
            name: self.name.clone(),
        };
        let duplicate = match editing {
            Some(o) => {
                (o.key_sequence != hotkey.key_sequence || o.name != hotkey.name)
                    && list.is_duplicate(&hotkey, &o.name)
            }
            None => list.is_duplicate(&hotkey, ""),
        };
        if duplicate {
            self.warning = Some("Keybinding needs to be unique in the category.".to_owned());
            return None;
        }
        Some(hotkey)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chatterino_settings::Settings;

    fn list() -> (Settings, Hotkeys) {
        let mut settings = Settings::in_memory();
        let hotkeys = Hotkeys::load(&mut settings);
        (settings, hotkeys)
    }

    #[test]
    fn rows_have_category_headings_and_key_search() {
        let (_, hotkeys) = list();
        let all = rows(&hotkeys, &KeySequence::default());
        assert_eq!(all[0].text(0), "Popup Windows");
        assert!(all[0].is_heading());
        let headings: Vec<String> = all
            .iter()
            .filter(|r| r.is_heading())
            .map(|r| r.text(0))
            .collect();
        assert_eq!(
            headings,
            ["Popup Windows", "Split", "Split input box", "Window"]
        );

        let found = rows(&hotkeys, &KeySequence::parse("Ctrl+F"));
        let shown: Vec<String> = found
            .iter()
            .filter(|r| !r.is_heading() && !r.hidden())
            .map(|r| r.text(0))
            .collect();
        assert_eq!(shown, ["popup focus search box", "show search"]);
    }

    #[test]
    fn dialog_validates_like_cpp() {
        let (_, hotkeys) = list();
        let mut add = EditDialog::add();
        assert_eq!(add.category, Category::SplitInput);
        assert_eq!(add.action, "cancelReply");
        assert!(add.accept(&hotkeys).is_none());
        assert_eq!(add.warning.as_deref(), Some("Hotkey name is missing"));

        add.name = "new split".to_owned();
        assert!(add.accept(&hotkeys).is_none());
        assert_eq!(
            add.warning.as_deref(),
            Some("Hotkey with this name already exists.")
        );

        add.name = "mine".to_owned();
        assert!(add.accept(&hotkeys).is_none());
        assert_eq!(add.warning.as_deref(), Some("Key Sequence is missing"));

        add.key_sequence = KeySequence::parse("Q");
        assert!(add.accept(&hotkeys).is_none());
        assert!(
            add.warning
                .as_deref()
                .unwrap()
                .starts_with("Warning: using")
        );
        // Pressing OK again goes through.
        let hotkey = add.accept(&hotkeys).unwrap();
        assert_eq!(hotkey.key_sequence.to_string(), "Q");

        let mut dup = EditDialog::add();
        dup.name = "mine".to_owned();
        dup.key_sequence = KeySequence::parse("Return");
        assert!(dup.accept(&hotkeys).is_none());
        assert_eq!(
            dup.warning.as_deref(),
            Some("Keybinding needs to be unique in the category.")
        );
    }

    #[test]
    fn editing_uses_the_argument_picker() {
        let (_, hotkeys) = list();
        let zoom = hotkeys.by_name("zoom out").unwrap();
        let mut dialog = EditDialog::edit(zoom);
        assert_eq!(dialog.easy, Some(1));
        assert!(dialog.warning.is_none());
        dialog.easy = Some(2);
        let edited = dialog.accept(&hotkeys).unwrap();
        assert_eq!(edited.arguments, ["reset"]);

        // "toggle" isn't one of the picker's arguments.
        let tabs = hotkeys.by_name("toggle tab visibility").unwrap();
        let dialog = EditDialog::edit(tabs);
        assert_eq!(dialog.easy, None);
        assert_eq!(dialog.arguments, "toggle");
        assert!(
            dialog
                .warning
                .as_deref()
                .unwrap()
                .starts_with("Arguments do not match")
        );

        // Switching category picks that category's first action.
        let mut dialog = EditDialog::edit(zoom);
        dialog.set_category(Category::Split);
        assert_eq!(dialog.action, "changeChannel");
        dialog.set_category(Category::Window);
        assert_eq!(dialog.action, "zoom");
    }
}
