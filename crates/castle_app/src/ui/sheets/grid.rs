use std::sync::Arc;

use castle_runtime::{MAX_PREVIEW_COLUMNS, MAX_PREVIEW_ROWS};
use gpui::{
    ClipboardItem, Context, FocusHandle, Focusable, ScrollHandle, ScrollStrategy,
    UniformListScrollHandle, Window, px,
};

use super::CastleApp;

pub(super) const ROW_LABEL_WIDTH: f32 = 52.;
pub(super) const COLUMN_WIDTH: f32 = 120.;

pub(super) struct GridView {
    pub(super) cursor: (usize, usize),
    pub(super) focus: Option<FocusHandle>,
    pub(super) rows: UniformListScrollHandle,
    pub(super) columns: ScrollHandle,
}

impl Default for GridView {
    fn default() -> Self {
        Self {
            cursor: (0, 0),
            focus: None,
            rows: UniformListScrollHandle::new(),
            columns: ScrollHandle::new(),
        }
    }
}

impl CastleApp {
    pub(super) fn focus_sheet_grid(&self, window: &mut Window, cx: &mut gpui::App) {
        if let Some(focus) = &self.sheets.grid.focus {
            focus.focus(window, cx);
        }
    }

    pub(super) fn focus_sheet_cell_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.sheets.writing || self.sheets.opening {
            return;
        }
        if let Some(edit) = &self.sheets.edit {
            edit.input.focus_handle(cx).focus(window, cx);
        }
    }

    pub(super) fn move_sheet_cursor(
        &mut self,
        row_offset: isize,
        column_offset: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(document) = &self.sheets.document else {
            return;
        };
        let sheet = &document.workbook.sheets[self.sheets.tab];
        let (row, column) = self.sheets.grid.cursor;
        let next = (
            row.saturating_add_signed(row_offset)
                .min(sheet.row_count.clamp(30, MAX_PREVIEW_ROWS) - 1),
            column
                .saturating_add_signed(column_offset)
                .min(sheet.column_count.clamp(12, MAX_PREVIEW_COLUMNS) - 1),
        );
        if next == (row, column) || !self.apply_sheet_cell(cx) {
            return;
        }
        self.select_sheet_cell(next.0, next.1, false, window, cx);
        self.sheets
            .grid
            .rows
            .scroll_to_item(next.0, ScrollStrategy::Top);
        let horizontal = &self.sheets.grid.columns;
        let width = horizontal.bounds().size.width;
        let left = px(ROW_LABEL_WIDTH + next.1 as f32 * COLUMN_WIDTH);
        let mut offset = horizontal.offset();
        let scroll_start = -offset.x;
        if next.1 == 0 {
            offset.x = px(0.);
        } else if left < scroll_start {
            offset.x = -left;
        } else if left + px(COLUMN_WIDTH) > scroll_start + width {
            offset.x = (width - left - px(COLUMN_WIDTH)).min(px(0.));
        }
        horizontal.set_offset(offset);
        cx.notify();
    }

    pub(super) fn clipboard_sheet_cell(&mut self, cut: bool, cx: &mut Context<Self>) {
        if cut && !self.apply_sheet_cell(cx) {
            return;
        }
        let Some(document) = &self.sheets.document else {
            return;
        };
        let (row, column) = self.sheets.grid.cursor;
        let text = document.workbook.sheets[self.sheets.tab]
            .rows
            .get(row)
            .and_then(|row| row.get(column))
            .and_then(Option::as_deref)
            .map_or_else(String::new, |cell| cell.value.clone());
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        if cut {
            self.clear_sheet_cell(cx);
        }
    }

    pub(super) fn clear_sheet_cell(&mut self, cx: &mut Context<Self>) {
        if !self.apply_sheet_cell(cx) {
            return;
        }
        let (row, column) = self.sheets.grid.cursor;
        if self.update_sheet_cells(&[(row, column, "")]) {
            self.reload_sheet_field(cx);
        }
        cx.notify();
    }

    pub(super) fn paste_sheet_cells(&mut self, cx: &mut Context<Self>) {
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return;
        };
        if text.is_empty() || !self.apply_sheet_cell(cx) {
            return;
        }
        let text = text.replace('\r', "");
        let (row, column) = self.sheets.grid.cursor;
        match paste_updates(&text, row, column) {
            Ok(updates) => {
                if self.update_sheet_cells(&updates) {
                    self.reload_sheet_field(cx);
                }
            }
            Err(error) => self.sheets.error = Some(error.into()),
        }
        cx.notify();
    }

    pub(super) fn update_sheet_cells(&mut self, updates: &[(usize, usize, &str)]) -> bool {
        if self.sheets.opening || self.sheets.writing {
            return false;
        }
        let Some(original) = self.sheets.document.as_ref() else {
            return false;
        };
        let mut next = original.clone();
        match Arc::make_mut(&mut next)
            .workbook
            .set_cells(self.sheets.tab, updates)
        {
            Ok(changed) => {
                if changed {
                    self.sheets.history.remember(original.clone());
                    self.sheets.document = Some(next);
                    self.sheets.notice = None;
                }
                self.sheets.error = None;
                true
            }
            Err(error) => {
                self.sheets.error = Some(format!("{error:#}"));
                false
            }
        }
    }

    pub(super) fn step_sheet_history(&mut self, forward: bool, cx: &mut Context<Self>) {
        if self.sheets.opening || self.sheets.writing {
            return;
        }
        if !forward && self.revert_sheet_field(cx) {
            return;
        }
        if self
            .sheets
            .edit
            .as_ref()
            .is_some_and(|field| field.dirty(cx))
        {
            return;
        }
        let Some(current) = self.sheets.document.clone() else {
            return;
        };
        let Some(next) = self.sheets.history.step(current, forward) else {
            return;
        };
        let sheet = &next.workbook.sheets[self.sheets.tab];
        let (row, column) = self.sheets.grid.cursor;
        self.sheets.grid.cursor = (
            row.min(sheet.row_count.clamp(30, MAX_PREVIEW_ROWS) - 1),
            column.min(sheet.column_count.clamp(12, MAX_PREVIEW_COLUMNS) - 1),
        );
        self.sheets.document = Some(next);
        self.sheets.notice = None;
        self.sheets.error = None;
        self.reload_sheet_field(cx);
        cx.notify();
    }
}

type CellUpdate<'a> = (usize, usize, &'a str);

fn paste_updates(
    text: &str,
    row: usize,
    column: usize,
) -> Result<Vec<CellUpdate<'_>>, &'static str> {
    let mut updates = Vec::new();
    for (row_offset, line) in text.split('\n').enumerate() {
        for (column_offset, input) in line.split('\t').enumerate() {
            let row = row + row_offset;
            let column = column + column_offset;
            if row >= MAX_PREVIEW_ROWS || column >= MAX_PREVIEW_COLUMNS {
                return Err("The clipboard selection exceeds the worksheet preview limits.");
            }
            updates.push((row, column, input));
        }
    }
    Ok(updates)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paste_preserves_blank_cells_and_offsets_the_rectangle() {
        assert_eq!(
            paste_updates("2\t\n=A1\tdone", 3, 5).unwrap(),
            [(3, 5, "2"), (3, 6, ""), (4, 5, "=A1"), (4, 6, "done"),]
        );
        assert!(paste_updates("A\tB", 0, MAX_PREVIEW_COLUMNS - 1).is_err());
        assert!(paste_updates("A\nB", MAX_PREVIEW_ROWS - 1, 0).is_err());
    }
}
