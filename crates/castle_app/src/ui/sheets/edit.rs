use std::{path::PathBuf, sync::Arc};

use castle_runtime::{
    MAX_PREVIEW_COLUMNS, MAX_PREVIEW_ROWS, SpreadsheetDocument, spreadsheet_column_label,
};
use gpui::{App, Context, Div, Entity, PromptLevel, Window, div, prelude::*, px, rgb};

use super::CastleApp;
use crate::{
    route::Route,
    theme::*,
    ui::{
        controls::compact_button,
        file_dialog::{downloads_directory, same_file},
        text_input::{TextInput, TextInputKind},
    },
};

pub(super) struct CellEdit {
    row: usize,
    column: usize,
    original: String,
    pub(super) input: Entity<TextInput>,
}

impl CellEdit {
    pub(super) fn dirty(&self, cx: &App) -> bool {
        self.input.read(cx).text() != self.original
    }
}

impl CastleApp {
    pub(in crate::ui) fn sheet_has_unsaved(&self, cx: &App) -> bool {
        self.sheets.dirty()
            || self.sheets.writing
            || self.sheets.edit.as_ref().is_some_and(|edit| edit.dirty(cx))
    }

    pub(in crate::ui) fn can_leave_sheet(&mut self, cx: &mut Context<Self>) -> bool {
        if self.sheet_has_unsaved(cx) {
            self.sheets.error = Some(
                if self.sheets.writing {
                    "Wait for the spreadsheet write to finish."
                } else if self
                    .sheets
                    .document
                    .as_ref()
                    .is_some_and(|doc| doc.workbook.is_truncated())
                {
                    "Discard the edits before leaving this preview. You can export a copy first."
                } else if self.sheets.local_path.is_some() {
                    "Export or discard the spreadsheet changes before leaving."
                } else {
                    "Save or discard the spreadsheet changes before leaving."
                }
                .into(),
            );
            cx.notify();
            return false;
        }
        true
    }

    pub(super) fn select_sheet_cell(
        &mut self,
        row: usize,
        column: usize,
        focus: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sheets.writing || !self.apply_sheet_cell(cx) {
            return;
        }
        self.sheets.grid.cursor = (row, column);
        self.reload_sheet_field(cx);
        self.sheets.error = None;
        if focus {
            self.focus_sheet_cell_editor(window, cx);
        } else {
            self.focus_sheet_grid(window, cx);
        }
        cx.notify();
    }

    pub(super) fn reload_sheet_field(&mut self, cx: &mut Context<Self>) {
        self.sheets.edit = None;
        let Some(document) = &self.sheets.document else {
            return;
        };
        let (row, column) = self.sheets.grid.cursor;
        let original = document.workbook.sheets[self.sheets.tab]
            .rows
            .get(row)
            .and_then(|row| row.get(column))
            .and_then(Option::as_deref)
            .map_or_else(String::new, |cell| cell.input().to_owned());
        let value = original.clone();
        let input = cx.new(|cx| {
            let mut input = TextInput::new(cx, TextInputKind::SheetCell, "Cell value or formula");
            input.set_text(value, cx);
            input
        });
        cx.observe(&input, |_, _, cx| cx.notify()).detach();
        self.sheets.edit = Some(CellEdit {
            row,
            column,
            original,
            input,
        });
    }

    pub(in crate::ui) fn apply_sheet_cell(&mut self, cx: &mut Context<Self>) -> bool {
        if self.sheets.writing {
            return false;
        }
        let Some(edit) = &self.sheets.edit else {
            return true;
        };
        if !edit.dirty(cx) {
            return true;
        }
        let value = edit.input.read(cx).text().to_owned();
        if self.update_sheet_cells(&[(edit.row, edit.column, &value)]) {
            if let Some(edit) = &mut self.sheets.edit {
                edit.original = value;
            }
            cx.notify();
            return true;
        }
        cx.notify();
        false
    }

    pub(in crate::ui) fn revert_sheet_field(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(edit) = &self.sheets.edit else {
            return false;
        };
        if !edit.dirty(cx) {
            return false;
        }
        let value = edit.original.clone();
        edit.input.update(cx, |input, cx| input.set_text(value, cx));
        self.sheets.error = None;
        cx.notify();
        true
    }

    pub(super) fn render_sheet_editor(&self, cx: &mut Context<Self>) -> Div {
        let Some(edit) = &self.sheets.edit else {
            return div();
        };
        let error = self
            .sheets
            .document
            .as_ref()
            .and_then(|document| {
                document.workbook.sheets[self.sheets.tab]
                    .rows
                    .get(edit.row)?
                    .get(edit.column)?
                    .as_ref()?
                    .calculation_error
            })
            .filter(|_| !edit.dirty(cx));
        div()
            .flex()
            .gap_2()
            .items_center()
            .p_2()
            .border_b_1()
            .border_color(rgb(LINE))
            .child(div().text_sm().text_color(rgb(MUTED)).child(format!(
                "{}{}",
                spreadsheet_column_label(edit.column),
                edit.row + 1
            )))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h(px(28.))
                    .child(edit.input.clone()),
            )
            .child(
                compact_button("apply-sheet-cell", "Apply", false).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.apply_sheet_cell(cx);
                    },
                )),
            )
            .when_some(error, |bar, error| {
                bar.child(
                    div()
                        .flex_none()
                        .text_xs()
                        .text_color(rgb(DANGER))
                        .child(error.label()),
                )
            })
            .when(edit.dirty(cx), |bar| {
                bar.child(
                    compact_button("revert-sheet-field", "Revert cell", false).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.revert_sheet_field(cx);
                        }),
                    ),
                )
            })
    }

    pub(super) fn discard_sheet_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.sheets.writing || self.sheets.opening {
            return;
        }
        let generation = self.sheets.generation;
        let reply = window.prompt(
            PromptLevel::Warning,
            "Discard spreadsheet changes?",
            None,
            &["Discard Changes", "Cancel"],
            cx,
        );
        cx.spawn(async move |this, cx| {
            if reply.await.ok() != Some(0) {
                return;
            }
            let _ = this.update(cx, |this, cx| {
                if this.sheets.generation != generation || this.sheets.writing {
                    return;
                }
                let local = this.sheets.local_path.clone();
                this.sheets.change_route();
                if let Some(path) = local {
                    this.open_sheet(super::OpenSheet::Local(path), cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::ui) fn save_sheet_action(&mut self, cx: &mut Context<Self>) {
        if self.sheets.local_path.is_some() {
            self.export_sheet(cx);
            return;
        }
        if self.sheets.opening
            || self.sheets.writing
            || !self.apply_sheet_cell(cx)
            || !self.sheets.dirty()
        {
            return;
        }
        let (Some(client), Some(document)) = (self.client.clone(), self.sheets.document.clone())
        else {
            return;
        };
        if document.workbook.is_truncated() {
            self.sheets.error = Some("Export the edited preview as a separate ODS file.".into());
            cx.notify();
            return;
        }
        let epoch = client.epoch();
        let generation = self.sheets.generation;
        self.sheets.writing = true;
        self.sheets.error = None;
        let background = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let result = background
                .spawn(async move {
                    client.save_sheet(
                        document.file.relative_path.clone(),
                        document.revision.clone(),
                        document.workbook.clone(),
                    )
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.library_state.active_epoch() != Some(epoch)
                    || this.sheets.generation != generation
                {
                    return;
                }
                this.sheets.writing = false;
                match result {
                    Ok(document) => {
                        this.finish_sheet_write(document, cx);
                        this.refresh_sheets(cx);
                    }
                    Err(error) => this.sheets.error = Some(format!("{error:#}")),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn finish_sheet_write(&mut self, document: SpreadsheetDocument, cx: &mut Context<Self>) {
        let document = Arc::new(document);
        let sheet = &document.workbook.sheets[self.sheets.tab];
        let (row, column) = self.sheets.grid.cursor;
        self.sheets.grid.cursor = (
            row.min(sheet.row_count.clamp(30, MAX_PREVIEW_ROWS) - 1),
            column.min(sheet.column_count.clamp(12, MAX_PREVIEW_COLUMNS) - 1),
        );
        self.sheets.history.reset(document.clone());
        self.sheets.document = Some(document);
        self.reload_sheet_field(cx);
    }

    pub(super) fn export_sheet(&mut self, cx: &mut Context<Self>) {
        if self.sheets.opening || self.sheets.writing || !self.apply_sheet_cell(cx) {
            return;
        }
        let Some(document) = self.sheets.document.clone() else {
            return;
        };
        let local = self.sheets.local_path.clone();
        let managed = if local.is_none() {
            self.library_state.snapshot().map(|library| {
                library
                    .library_root()
                    .join("sheets")
                    .join(&document.file.relative_path)
            })
        } else {
            None
        };
        let directory = local
            .as_ref()
            .and_then(|path| path.parent())
            .map(PathBuf::from)
            .or_else(downloads_directory)
            .unwrap_or_else(|| PathBuf::from("."));
        let selection = cx.prompt_for_new_path(&directory, Some(&document.file.name));
        let edited = self.sheets.dirty();
        let generation = self.sheets.generation;
        let epoch = self.library_state.active_epoch();
        let background = cx.background_executor().clone();
        self.sheets.writing = true;
        self.sheets.error = None;
        cx.spawn(async move |this, cx| {
            let result = match selection.await {
                Ok(Ok(Some(target))) => background.spawn(async move {
                    anyhow::ensure!(!managed.as_ref().is_some_and(|path| same_file(path, &target)),
                        "Use Save to replace the managed spreadsheet or choose another export destination.");
                    let expected = local.as_ref().filter(|path| same_file(path, &target)).map(|_| document.revision.as_str());
                    let exported = document.export(&target, edited, expected)?;
                    Ok::<_, anyhow::Error>(Some((target, exported)))
                }).await.map_err(|error| format!("{error:#}")),
                Ok(Ok(None)) | Err(_) => Ok(None),
                Ok(Err(error)) => Err(format!("Could not open the export dialog: {error:#}")),
            };
            let _ = this.update(cx, |this, cx| {
                if this.library_state.active_epoch() != epoch || this.sheets.generation != generation { return; }
                this.sheets.writing = false;
                match result {
                    Ok(Some((target, document))) => {
                        if this.sheets.local_path.is_some() {
                            this.sheets.local_path = Some(target);
                            this.finish_sheet_write(document, cx);
                        }
                        this.sheets.notice = Some("Spreadsheet exported.".into());
                    }
                    Ok(None) => {}
                    Err(error) => this.sheets.error = Some(error),
                }
                cx.notify();
            });
        }).detach();
        cx.notify();
    }

    pub(in crate::ui) fn is_sheet_route(&self) -> bool {
        matches!(self.route, Route::Sheet(_) | Route::SheetLibrary(_))
    }
}
