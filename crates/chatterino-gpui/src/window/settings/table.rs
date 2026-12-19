//! An editable table with Add / Remove / Move up / Move down above it,
//! for the settings pages that are lists (Nicknames, Ignores, ...).
//!
//! Ported from `widgets/helper/EditableModelView.cpp`, like the egui
//! `settings_dialog::table`: one row is selected at a time, a freshly
//! added row is selected, text cells are edited with a double click
//! (Enter or leaving the cell keeps the text, Escape drops it), check
//! cells toggle with a click, and the search hides rows that don't
//! contain the query. The model (columns, [`Row`], search, moves) is
//! shared with egui in `chatterino_session::settings_pages::table`.

use std::collections::HashMap;

use chatterino_session::settings_pages::table::{Column, ColumnKind, Row, move_row, row_matches};
use chatterino_settings::Settings;
use gpui::{
    AnyElement, ClickEvent, Context, Entity, Focusable, SharedString, Subscription, Window, div,
    prelude::*, px,
};

use super::SettingsWindow;
use super::widgets::{color, *};
use crate::input::{Cancelled, ChatInput, Submit};

/// Which table: each keeps its own selection.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) enum TableId {
    Nicknames,
    IgnoredPhrases,
    NotifiedChannels,
    Commands,
    Filters,
    LoggedChannels,
    ModerationActions,
    HighlightBlacklist,
}

/// A table's state that outlives a frame.
#[derive(Default)]
pub(super) struct TableState {
    selected: Option<usize>,
    editing: Option<Editing>,
    /// The row count last drawn, to select rows the page appended.
    last_len: Option<usize>,
}

struct Editing {
    row: usize,
    column: usize,
    input: Entity<ChatInput>,
    _events: Vec<Subscription>,
}

/// The rows of a table, read from where they live and written back.
pub(super) trait RowList {
    fn len(&self) -> usize;
    fn row(&self, i: usize) -> &dyn Row;
    fn row_mut(&mut self, i: usize) -> &mut dyn Row;
    /// `addButtonPressed`: appends the page's new row.
    fn add(&mut self);
    fn remove(&mut self, i: usize);
    /// `moveRow`: the row's new index, if it moved.
    fn move_row(&mut self, i: Option<usize>, dir: isize) -> Option<usize>;
    /// Writes the rows back (the settings, or the main window's
    /// commands).
    fn store(&self, window: &mut SettingsWindow, cx: &mut Context<SettingsWindow>);
}

/// Where a [`List`] keeps its rows.
pub(super) enum Store<R> {
    Settings(fn(&mut Settings, &[R])),
    Window(fn(&mut SettingsWindow, &[R], &mut Context<SettingsWindow>)),
}

/// A [`RowList`] of `R`s.
pub(super) struct List<R> {
    pub rows: Vec<R>,
    pub new_row: fn() -> R,
    pub store: Store<R>,
}

impl<R: Row> RowList for List<R> {
    fn len(&self) -> usize {
        self.rows.len()
    }
    fn row(&self, i: usize) -> &dyn Row {
        &self.rows[i]
    }
    fn row_mut(&mut self, i: usize) -> &mut dyn Row {
        &mut self.rows[i]
    }
    fn add(&mut self) {
        self.rows.push((self.new_row)());
    }
    fn remove(&mut self, i: usize) {
        if i < self.rows.len() {
            self.rows.remove(i);
        }
    }
    fn move_row(&mut self, i: Option<usize>, dir: isize) -> Option<usize> {
        move_row(&mut self.rows, i, dir)
    }
    fn store(&self, window: &mut SettingsWindow, cx: &mut Context<SettingsWindow>) {
        match self.store {
            Store::Settings(store) => window.update_settings(cx, |s| store(s, &self.rows)),
            Store::Window(store) => store(window, &self.rows, cx),
        }
    }
}

pub(super) type OnAdd = fn(&mut SettingsWindow, &mut Window, &mut Context<SettingsWindow>);
pub(super) type OnCellClick =
    fn(&mut SettingsWindow, usize, usize, &mut Window, &mut Context<SettingsWindow>);

/// How a table looks.
pub(super) struct TableOptions {
    pub columns: &'static [Column],
    /// Adds Move up / Move down.
    pub movable: bool,
    /// The columns the search looks at; empty when the page's search
    /// doesn't look at the rows.
    pub searched: &'static [usize],
    /// Replaces appending a row on Add (`addButtonPressed`).
    pub on_add: Option<OnAdd>,
    /// A click on a read-only cell: row and column (`QTableView::clicked`).
    pub on_cell_click: Option<OnCellClick>,
}

impl TableOptions {
    pub fn new(columns: &'static [Column], searched: &'static [usize]) -> Self {
        Self {
            columns,
            movable: true,
            searched,
            on_add: None,
            on_cell_click: None,
        }
    }
}

/// A column's width, unless it stretches: wide enough for its title.
/// `QHeaderView::ResizeToContents`: wide enough for the title and the
/// longest text in the column (`longest` characters), up to 300 px.
fn column_width(column: &Column, longest: usize) -> f32 {
    let title = column
        .title
        .lines()
        .map(|l| l.chars().count())
        .max()
        .unwrap_or(0)
        .max(longest) as f32;
    let min = if column.kind == ColumnKind::Check {
        40.0
    } else {
        column.min_width
    };
    (title * 7.5 + 16.0).clamp(min, 300.0_f32.max(min))
}

const ROW_HEIGHT: f32 = 26.0;
const SELECTED_BG: u32 = 0x1e5a75;

impl SettingsWindow {
    fn table_state(&mut self, id: TableId) -> &mut TableState {
        self.tables.entry(id).or_default()
    }

    /// Changes a table's rows and stores them.
    fn edit_table(
        &mut self,
        id: TableId,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut dyn RowList, &mut TableState) -> bool,
    ) {
        let Some(mut list) = self.table_rows(id, cx) else {
            return;
        };
        let mut state = self.tables.remove(&id).unwrap_or_default();
        let changed = change(list.as_mut(), &mut state);
        self.tables.insert(id, state);
        if changed {
            list.store(self, cx);
        }
        cx.notify();
    }

    /// Ends editing a cell; `commit` keeps the typed text.
    fn finish_edit(&mut self, id: TableId, commit: bool, cx: &mut Context<Self>) {
        let Some(edit) = self.table_state(id).editing.take() else {
            return;
        };
        if !commit {
            cx.notify();
            return;
        }
        let text = edit.input.read(cx).text().to_owned();
        self.edit_table(id, cx, |list, _| {
            if edit.row >= list.len() {
                return false;
            }
            let row = list.row_mut(edit.row);
            let before = row.text(edit.column);
            row.set_text(edit.column, text);
            row.text(edit.column) != before
        });
    }

    fn start_edit(
        &mut self,
        id: TableId,
        row: usize,
        column: usize,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A cell still being edited keeps its text.
        self.finish_edit(id, true, cx);
        let colors = crate::input::InputColors {
            text: color(TEXT),
            selection: gpui::rgba(0x4fc3f766),
            cursor: color(TEXT),
        };
        let input = cx.new(|cx| ChatInput::new(colors, cx));
        input.update(cx, |input, cx| {
            input.set_text_and_cursor(&text, usize::MAX, cx)
        });
        let focus = input.focus_handle(cx);
        let events = vec![
            cx.subscribe(&input, move |this, input, Submit(text), cx| {
                // The input clears itself on Enter.
                input.update(cx, |input, cx| {
                    input.set_text_and_cursor(text, usize::MAX, cx)
                });
                this.finish_edit(id, true, cx);
            }),
            cx.subscribe(&input, move |this, _, _: &Cancelled, cx| {
                this.finish_edit(id, false, cx);
            }),
            cx.on_blur(&focus, window, move |this, _, cx| {
                this.finish_edit(id, true, cx);
            }),
        ];
        window.focus(&focus, cx);
        self.table_state(id).editing = Some(Editing {
            row,
            column,
            input,
            _events: events,
        });
        cx.notify();
    }

    /// Draws a table; `extra` goes after the buttons (`addCustomButton`).
    pub(super) fn table(
        &mut self,
        id: TableId,
        options: TableOptions,
        extra: Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(list) = self.table_rows(id, cx) else {
            return div().into_any_element();
        };
        let len = list.len();
        let state = self.table_state(id);
        // `rowsInserted` selects the freshly added row.
        if state.last_len.is_some_and(|last| len > last) {
            state.selected = Some(len - 1);
        }
        if state.selected.is_some_and(|s| s >= len) {
            state.selected = None;
        }
        state.last_len = Some(len);
        let selected = state.selected;
        let editing = state
            .editing
            .as_ref()
            .map(|e| (e.row, e.column, e.input.clone()));

        let key = format!("{id:?}");
        let on_add = options.on_add;
        let on_cell_click = options.on_cell_click;
        let mut buttons = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(6.0))
            .child(
                button(SharedString::from(format!("{key}-add")), "Add", true).on_click(
                    cx.listener(move |this, _, window, cx| match on_add {
                        Some(add) => add(this, window, cx),
                        None => this.edit_table(id, cx, |list, _| {
                            list.add();
                            true
                        }),
                    }),
                ),
            )
            .child(
                button(
                    SharedString::from(format!("{key}-remove")),
                    "Remove",
                    selected.is_some(),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.edit_table(id, cx, |list, state| {
                        let Some(row) = state.selected.take() else {
                            return false;
                        };
                        state.editing = None;
                        list.remove(row);
                        true
                    });
                })),
            );
        if options.movable {
            for (label, dir) in [("Move up", -1), ("Move down", 1)] {
                buttons = buttons.child(
                    button(
                        SharedString::from(format!("{key}-{label}")),
                        label,
                        selected.is_some(),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.edit_table(id, cx, |list, state| {
                            let Some(target) = list.move_row(state.selected, dir) else {
                                return false;
                            };
                            state.selected = Some(target);
                            state.editing = None;
                            true
                        });
                    })),
                );
            }
        }
        let buttons = buttons.children(extra);

        let columns = options.columns;
        let longest: Vec<usize> = (0..columns.len())
            .map(|c| match columns[c].kind {
                ColumnKind::Check => 0,
                _ => (0..len)
                    .map(|i| list.row(i))
                    .filter(|r| !r.is_heading())
                    .map(|r| r.text(c).chars().count())
                    .max()
                    .unwrap_or(0),
            })
            .collect();
        let cell = |c: usize| {
            let column = &columns[c];
            let cell = div()
                .h_full()
                .flex()
                .items_center()
                .px(px(4.0))
                .overflow_hidden()
                .whitespace_nowrap();
            if column.stretch {
                cell.flex_1().min_w(px(column.min_width))
            } else {
                cell.flex_none().w(px(column_width(column, longest[c])))
            }
        };

        let header = div()
            .flex()
            .flex_none()
            .h(px(ROW_HEIGHT + 8.0))
            .border_b_1()
            .border_color(color(BORDER))
            .text_size(px(12.0))
            .children((0..columns.len()).map(|c| cell(c).child(columns[c].title)));

        let query = self.query.clone();
        let mut body = div()
            .id(SharedString::from(format!("{key}-rows")))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col();
        for i in 0..len {
            let row = list.row(i);
            if row.hidden()
                || (!options.searched.is_empty()
                    && !query.is_empty()
                    && !row_matches(row, &query, options.searched))
            {
                continue;
            }
            let heading = row.is_heading();
            let mut line = div()
                .id(SharedString::from(format!("{key}-row-{i}")))
                .flex()
                .flex_none()
                .h(px(if heading {
                    ROW_HEIGHT + 10.0
                } else {
                    ROW_HEIGHT
                }))
                .when(i % 2 == 1, |r| r.bg(color(0x262626)))
                .when(selected == Some(i), |r| r.bg(color(SELECTED_BG)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    let state = this.table_state(id);
                    if state.selected != Some(i) {
                        state.selected = Some(i);
                        cx.notify();
                    }
                }));
            for (c, column) in columns.iter().enumerate() {
                let content: AnyElement = match column.kind {
                    ColumnKind::Check => {
                        let checked = row.check(c);
                        checkbox(
                            SharedString::from(format!("{key}-check-{i}-{c}")),
                            "",
                            checked,
                            true,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.edit_table(id, cx, |list, state| {
                                state.selected = Some(i);
                                if i >= list.len() {
                                    return false;
                                }
                                list.row_mut(i).set_check(c, !checked);
                                true
                            });
                        }))
                        .into_any_element()
                    }
                    ColumnKind::Text | ColumnKind::ReadOnly => match &editing {
                        Some((r, ec, input)) if *r == i && *ec == c => {
                            field_frame(SharedString::from(format!("{key}-edit")), true)
                                .w_full()
                                .child(input.clone())
                                .into_any_element()
                        }
                        _ => {
                            let text = row.text(c);
                            let editable = column.kind == ColumnKind::Text;
                            let mut label = div()
                                .id(SharedString::from(format!("{key}-cell-{i}-{c}")))
                                .size_full()
                                .flex()
                                .items_center()
                                .overflow_hidden()
                                .when(heading, |l| l.text_size(px(20.0)))
                                .when(row.strikethrough(), |l| l.line_through())
                                .when_some(row.color(c), |l, rgb| l.text_color(color(rgb)))
                                .child(text.clone());
                            if !editable && let Some(click) = on_cell_click {
                                label = label.on_click(cx.listener(
                                    move |this, _: &ClickEvent, window, cx| {
                                        this.table_state(id).selected = Some(i);
                                        click(this, i, c, window, cx);
                                        cx.notify();
                                    },
                                ));
                            }
                            if editable {
                                label = label.on_click(cx.listener(
                                    move |this, event: &ClickEvent, window, cx| {
                                        this.table_state(id).selected = Some(i);
                                        if event.click_count() >= 2 {
                                            this.start_edit(id, i, c, text.clone(), window, cx);
                                        }
                                        cx.notify();
                                    },
                                ));
                            }
                            label.into_any_element()
                        }
                    },
                };
                line = line.child(cell(c).child(content));
            }
            body = body.child(line);
        }

        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(4.0))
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
                    .child(header)
                    .child(body),
            )
            .into_any_element()
    }
}

/// Every table's state, by table.
pub(super) type Tables = HashMap<TableId, TableState>;
