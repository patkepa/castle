mod edit;
mod grid;
mod history;

use std::{collections::BTreeSet, ops::Range, path::PathBuf, sync::Arc};

use castle_runtime::{
    MAX_PREVIEW_COLUMNS, MAX_PREVIEW_ROWS, ManagedSheet, SheetCellKind, SpreadsheetDocument,
    spreadsheet_column_label,
};
use gpui::{
    AnyElement, Context, Div, ExternalPaths, Focusable, FontWeight, PathPromptOptions,
    SharedString, div, prelude::*, px, rgb, uniform_list,
};

use super::{
    CastleApp,
    actions::{
        ApplySheetCell, ClearSheetCell, LibraryDown, LibraryLeft, LibraryRight, LibraryUp,
        OpenSelected,
    },
    brick::{self, Place},
    text_input::{Copy, Cut, Paste, Redo, Undo},
};
use crate::ui::elastic::ElasticScrollExt;
use crate::{route::Route, theme::*};
use grid::{COLUMN_WIDTH, ROW_LABEL_WIDTH};

#[derive(Default)]
pub(super) struct SheetsState {
    files: Option<Vec<ManagedSheet>>,
    listing: bool,
    catalog_error: Option<String>,
    opening: bool,
    requested: bool,
    generation: u64,
    document: Option<Arc<SpreadsheetDocument>>,
    local_path: Option<PathBuf>,
    edit: Option<edit::CellEdit>,
    history: history::SheetHistory<SpreadsheetDocument>,
    grid: grid::GridView,
    writing: bool,
    notice: Option<String>,
    tab: usize,
    error: Option<String>,
}

impl SheetsState {
    fn dirty(&self) -> bool {
        self.document
            .as_ref()
            .is_some_and(|document| self.history.dirty(document))
    }

    pub(super) fn change_route(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.document = None;
        self.local_path = None;
        self.edit = None;
        self.history = history::SheetHistory::default();
        self.grid = grid::GridView::default();
        self.writing = false;
        self.notice = None;
        self.opening = false;
        self.requested = false;
        self.error = None;
        self.tab = 0;
    }
}

enum OpenSheet {
    Managed(String),
    Local(PathBuf),
}

impl CastleApp {
    pub(super) fn synced_sheet(&mut self, changed: Option<&str>, cx: &mut Context<Self>) {
        if changed.is_some_and(|path| !path.starts_with("sheets/")) {
            return;
        }
        self.sheets.files = None;
        if let Route::Sheet(parts) = &self.route
            && self.sheets.local_path.is_none()
            && !self.sheets.opening
            && !self.sheet_has_unsaved(cx)
            && changed.is_none_or(|path| path == format!("sheets/{}", parts.join("/")))
        {
            self.sheets.requested = false;
        }
        cx.notify();
    }

    fn install_sheet_document(&mut self, document: SpreadsheetDocument, cx: &mut Context<Self>) {
        let document = Arc::new(document);
        self.sheets.history.reset(document.clone());
        self.sheets.document = Some(document);
        self.sheets.grid = grid::GridView {
            focus: Some(cx.focus_handle()),
            ..Default::default()
        };
        self.reload_sheet_field(cx);
    }

    pub(super) fn ensure_sheets(&mut self, cx: &mut Context<Self>) {
        if self.library_chooser_visible || self.library_state.snapshot().is_none() {
            return;
        }
        let path = match &self.route {
            Route::SheetLibrary(_) => None,
            Route::Sheet(parts) => Some(parts.join("/")),
            _ => return,
        };
        if self.sheets.files.is_none() && self.sheets.catalog_error.is_none() {
            self.refresh_sheets(cx);
        }
        if let Some(path) = path
            && !self.sheets.requested
        {
            self.open_sheet(OpenSheet::Managed(path), cx);
        }
    }

    fn refresh_sheets(&mut self, cx: &mut Context<Self>) {
        if self.sheets.listing {
            return;
        }
        let Some(client) = self.client.clone() else {
            return;
        };
        let epoch = client.epoch();
        let background = cx.background_executor().clone();
        self.sheets.listing = true;
        self.sheets.catalog_error = None;
        cx.spawn(async move |this, cx| {
            let result = background.spawn(async move { client.list_sheets() }).await;
            let _ = this.update(cx, |this, cx| {
                if this.library_state.active_epoch() != Some(epoch) {
                    return;
                }
                this.sheets.listing = false;
                match result {
                    Ok(files) => this.sheets.files = Some(files),
                    Err(error) => this.sheets.catalog_error = Some(format!("{error:#}")),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn open_sheet(&mut self, source: OpenSheet, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            return;
        };
        self.sheets.requested = true;
        self.sheets.opening = true;
        self.sheets.error = None;
        let epoch = client.epoch();
        let generation = self.sheets.generation;
        let background = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let result = background
                .spawn(async move {
                    match source {
                        OpenSheet::Managed(path) => {
                            client.open_sheet(path).map(|document| (document, None))
                        }
                        OpenSheet::Local(path) => SpreadsheetDocument::open_local(&path)
                            .map(|document| (document, Some(path))),
                    }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.library_state.active_epoch() != Some(epoch)
                    || this.sheets.generation != generation
                {
                    return;
                }
                this.sheets.opening = false;
                if this.sheet_has_unsaved(cx) {
                    return;
                }
                match result {
                    Ok((document, local_path)) => {
                        this.sheets.local_path = local_path;
                        this.sheets.notice = None;
                        this.sheets.tab = 0;
                        this.install_sheet_document(document, cx);
                    }
                    Err(error) => this.sheets.error = Some(format!("{error:#}")),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn open_local_sheet(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if !self.sheets.opening && self.can_leave_sheet(cx) {
            self.open_sheet(OpenSheet::Local(path), cx);
        }
    }

    fn pick_sheet(&mut self, cx: &mut Context<Self>) {
        if self.sheets.opening || !self.can_leave_sheet(cx) {
            return;
        }
        self.sheets.opening = true;
        self.sheets.error = None;
        let epoch = self.library_state.active_epoch();
        let generation = self.sheets.generation;
        let selection = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Open a local OpenDocument spreadsheet".into()),
        });
        cx.spawn(async move |this, cx| {
            let selected = selection.await;
            let _ = this.update(cx, |this, cx| {
                if this.library_state.active_epoch() != epoch
                    || this.sheets.generation != generation
                {
                    return;
                }
                this.sheets.opening = false;
                match selected {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.into_iter().next() {
                            this.open_sheet(OpenSheet::Local(path), cx);
                        }
                    }
                    Ok(Err(error)) => {
                        this.sheets.error =
                            Some(format!("Could not open the file picker: {error:#}"))
                    }
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn render_sheets(&self, cx: &mut Context<Self>) -> AnyElement {
        let is_library = matches!(self.route, Route::SheetLibrary(_));
        let folder = match &self.route {
            Route::SheetLibrary(parts) => parts.as_slice(),
            Route::Sheet(parts) => &parts[..parts.len().saturating_sub(1)],
            _ => &[],
        };
        let opened = self.sheets.document.as_ref();
        let outside_preview = opened.is_some_and(|document| document.workbook.is_truncated());
        let title = opened.map_or_else(
            || if is_library { "Sheets" } else { "Spreadsheet" }.to_owned(),
            |document| document.file.name.clone(),
        );
        div()
            .id("sheets")
            .key_context("CastleSheets")
            .on_action(cx.listener(|this, _: &ApplySheetCell, window, cx| {
                if this.apply_sheet_cell(cx) {
                    this.focus_sheet_grid(window, cx);
                }
            }))
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .bg(rgb(CANVAS)).gap(px(brick::GAP))
            .when(is_library, |page| {
                page.on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                    if !this.sheets.opening
                        && let Some(path) = paths.paths().first()
                        && this.can_leave_sheet(cx)
                    {
                        this.open_sheet(OpenSheet::Local(path.clone()), cx);
                    }
                }))
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .flex_none().gap(px(brick::GAP))
                    .when(
                        !is_library || opened.is_some() || !folder.is_empty(),
                        |bar| {
                            let parent = if is_library && opened.is_none() {
                                folder[..folder.len().saturating_sub(1)].to_vec()
                            } else {
                                folder.to_vec()
                            };
                            bar.child(
                                self.page_button("sheets-back", "Back to sheets", false, cx).on_click(
                                    cx.listener(move |this, _, _, cx| {
                                        let route = Route::SheetLibrary(parent.clone());
                                        if this.route == route {
                                            if this.can_leave_sheet(cx) {
                                                this.sheets.change_route();
                                                cx.notify();
                                            }
                                        } else {
                                            this.navigate(route, cx);
                                        }
                                    }),
                                ),
                            )
                        },
                    )
                    .child(self.on_stone(div().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).child(title))
                     .px(px(15.)).flex_1().min_w(px(125.)))
                    .when(opened.is_none() && !folder.is_empty(), |bar| {
                        bar.child(
                            self.on_stone(brick::aside(folder.join(" / "))).px(px(15.)).min_w_0(),
                        )
                    })
                    .when(opened.is_some(), |bar| {
                        bar.when(
                            self.sheets.local_path.is_none() && !outside_preview,
                            |bar| {
                                bar.child(self.page_button("save-sheet", "Save", false, cx).on_click(
                                    cx.listener(|this, _, _, cx| this.save_sheet_action(cx)),
                                ))
                            },
                        )
                        .child(
                            self.page_button("export-sheet", if self.sheets.dirty() && outside_preview { "Export preview…" } else { "Export ODS…" }, false, cx)
                                .on_click(cx.listener(|this, _, _, cx| this.export_sheet(cx))),
                        )
                        .when(
                            self.sheets.history.can_undo() && !self.sheets.writing,
                            |bar| {
                                bar.child(self.page_button("undo-sheet", "Undo", false, cx).on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.step_sheet_history(false, cx)
                                    }),
                                ))
                            },
                        )
                        .when(
                            self.sheets.history.can_redo() && !self.sheets.writing,
                            |bar| {
                                bar.child(self.page_button("redo-sheet", "Redo", false, cx).on_click(
                                    cx.listener(|this, _, _, cx| this.step_sheet_history(true, cx)),
                                ))
                            },
                        )
                        .when(self.sheets.dirty(), |bar| {
                            bar.child(
                                self.page_button("discard-sheet", "Discard changes…", false, cx).on_click(
                                    cx.listener(|this, _, window, cx| {
                                        this.discard_sheet_changes(window, cx)
                                    }),
                                ),
                            )
                        })
                    })
                    .when(is_library && opened.is_none(), |bar| {
                        bar.child(
                            self.page_button("refresh-sheets", "Refresh", false, cx)
                                .on_click(cx.listener(|this, _, _, cx| this.refresh_sheets(cx))),
                        )
                        .child(
                            self.page_button("open-local-sheet", "Open local ODS…", false, cx)
                                .on_click(cx.listener(|this, _, _, cx| this.pick_sheet(cx))),
                        )
                    }),
            )
            .when_some(
                self.sheets
                    .error
                    .as_ref()
                    .or(self.sheets.catalog_error.as_ref()),
                |page, error| {
                    page.child(
                        div()
                            .p_3()
                            .text_sm()
                            .text_color(rgb(DANGER))
                            .child(error.clone()),
                    )
                },
            )
            .when_some(
                self.sheets
                    .notice
                    .as_deref()
                    .filter(|_| self.sheets.error.is_none()),
                |page, notice| {
                    page.child(
                        div()
                            .p_3()
                            .text_sm()
                            .text_color(rgb(MUTED))
                            .child(notice.to_owned()),
                    )
                },
            )
            .when(outside_preview, |page| {
                page.child(div().px_3().py_2().text_xs().text_color(rgb(MUTED)).child(
                    "This workbook extends beyond the preview. Edited cells can be exported to a separate file.",
                ))
            })
            .when(self.sheets.writing, |page| {
                page.child(div().p_3().text_sm().child("Writing spreadsheet…"))
            })
            .when(self.sheets.dirty() && !self.sheets.writing, |page| {
                page.child(
                    div()
                        .px_3()
                        .py_2()
                        .text_xs()
                        .text_color(rgb(MUTED))
                        .child("Unsaved spreadsheet changes"),
                )
            })
            .when(self.sheets.opening, |page| {
                page.child(div().p_3().text_sm().child("Opening spreadsheet…"))
            })
            .when_some(opened, |page, document| {
                page.child(self.render_workbook(document.clone(), cx))
            })
            .when(
                opened.is_none() && is_library && !self.sheets.opening,
                |page| page.child(self.render_sheet_folder(folder, cx)),
            )
            .into_any_element()
    }

    fn render_sheet_folder(&self, folder: &[String], cx: &mut Context<Self>) -> AnyElement {
        let Some(files) = &self.sheets.files else {
            return if self.sheets.listing {
                div()
                    .p_3()
                    .text_sm()
                    .child("Loading library spreadsheets…")
                    .into_any_element()
            } else {
                div().into_any_element()
            };
        };
        let prefix = if folder.is_empty() {
            String::new()
        } else {
            format!("{}/", folder.join("/"))
        };
        let mut directories = BTreeSet::new();
        let mut documents = Vec::new();
        for file in files {
            if let Some(relative) = file.relative_path.strip_prefix(&prefix) {
                if let Some((parent, _)) = relative.split_once('/') {
                    directories.insert(parent);
                } else {
                    documents.push(file);
                }
            }
        }
        let mut directory_names = directories.into_iter().collect::<Vec<_>>();
        directory_names.sort_by(|left, right| castle_runtime::locale_compare(left, right));
        let empty = directory_names.is_empty() && documents.is_empty();
        div()
            .id("sheet-folder")
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(px(brick::GAP))
            .when(empty, |body| {
                body.child(
                    self.brick
                        .slab()
                        .p(px(18.))
                        .text_size(px(UI_SIZE))
                        .text_color(rgb(QUIET))
                        .child("No ODS workbooks in this folder."),
                )
            })
            .children(directory_names.into_iter().map(|directory| {
                let mut path = folder.to_vec();
                path.push(directory.to_owned());
                self.page_button(
                    SharedString::from(format!("sheet-directory-{directory}")),
                    format!("Folder · {directory}"),
                    false,
                    cx,
                )
                .w_full()
                .justify_start()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.navigate(Route::SheetLibrary(path.clone()), cx)
                }))
            }))
            .children(documents.into_iter().map(|file| {
                let parts = file
                    .relative_path
                    .split('/')
                    .map(str::to_owned)
                    .collect::<Vec<_>>();
                self.page_button(
                    SharedString::from(format!("sheet-file-{}", file.relative_path)),
                    file.name.clone(),
                    false,
                    cx,
                )
                .w_full()
                .justify_start()
                .on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.navigate(Route::Sheet(parts.clone()), cx)
                    }),
                )
            }))
            .elastic_scroll()
            .into_any_element()
    }

    fn render_workbook(
        &self,
        document: Arc<SpreadsheetDocument>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tab = self.sheets.tab;
        let sheet = &document.workbook.sheets[tab];
        let rows = sheet.row_count.clamp(30, MAX_PREVIEW_ROWS);
        let columns = sheet.column_count.clamp(12, MAX_PREVIEW_COLUMNS);
        let truncated = sheet.truncated;
        let editable = !self.sheets.writing && !self.sheets.opening;
        let selected = self.sheets.grid.cursor;
        let tabs = document
            .workbook
            .sheets
            .iter()
            .enumerate()
            .map(|(index, sheet)| {
                self.page_button(
                    SharedString::from(format!("worksheet-{index}")),
                    sheet.name.clone(),
                    index == tab,
                    cx,
                )
                .toggled(index == tab)
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !this.sheets.writing && this.apply_sheet_cell(cx) {
                        this.sheets.tab = index;
                        let focus = this.sheets.grid.focus.take();
                        this.sheets.grid = grid::GridView {
                            focus,
                            ..Default::default()
                        };
                        this.reload_sheet_field(cx);
                        cx.notify();
                    }
                }))
            })
            .collect::<Vec<_>>();
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0().gap(px(brick::GAP))
            .child(
                self.brick.slab()
                    .px_3()
                    .py_2()
                    .text_sm()
                    .text_color(rgb(MUTED))
                    .child(format!(
                        "{} rows · {} columns{}",
                        sheet.row_count,
                        sheet.column_count,
                        if truncated {
                            " · Preview shows up to 500 rows and 64 columns"
                        } else {
                            ""
                        },
                    )),
            )
            .child(
                div()
                    .id("worksheet-tabs")
                    .overflow_x_scroll()
                    .flex()
                    .gap(px(brick::GAP)).children(tabs),
            )
            .when(self.sheets.edit.is_some() && !self.sheets.writing, |page| page.child(self.render_sheet_editor(cx)))
            .child(
                div()
                    .id("worksheet-grid")
                    .key_context("CastleSheetGrid")
                    .when_some(self.sheets.grid.focus.as_ref(), |grid, focus| grid.track_focus(focus).tab_index(0))
                    .track_scroll(&self.sheets.grid.columns)
                    .on_action(cx.listener(|this, _: &LibraryUp, window, cx| this.move_sheet_cursor(-1, 0, window, cx)))
                    .on_action(cx.listener(|this, _: &LibraryDown, window, cx| this.move_sheet_cursor(1, 0, window, cx)))
                    .on_action(cx.listener(|this, _: &LibraryLeft, window, cx| this.move_sheet_cursor(0, -1, window, cx)))
                    .on_action(cx.listener(|this, _: &LibraryRight, window, cx| this.move_sheet_cursor(0, 1, window, cx)))
                    .on_action(cx.listener(|this, _: &OpenSelected, window, cx| this.focus_sheet_cell_editor(window, cx)))
                    .on_action(cx.listener(|this, _: &Copy, _, cx| this.clipboard_sheet_cell(false, cx)))
                    .on_action(cx.listener(|this, _: &Cut, _, cx| this.clipboard_sheet_cell(true, cx)))
                    .on_action(cx.listener(|this, _: &Paste, _, cx| this.paste_sheet_cells(cx)))
                    .on_action(cx.listener(|this, _: &ClearSheetCell, _, cx| this.clear_sheet_cell(cx)))
                    .on_action(cx.listener(|this, _: &Undo, _, cx| this.step_sheet_history(false, cx)))
                    .on_action(cx.listener(|this, _: &Redo, _, cx| this.step_sheet_history(true, cx)))
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .overflow_x_scroll()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .h_full()
                            .w(px(ROW_LABEL_WIDTH + COLUMN_WIDTH * columns as f32))
                            .child(
                                div()
                                    .flex()
                                    .h(px(28.))
                                    .flex_none()
                                    .child(grid_cell(ROW_LABEL_WIDTH, true))
                                    .children((0..columns).map(|column| {
                                        grid_cell(COLUMN_WIDTH, true).child(spreadsheet_column_label(column))
                                    })),
                            )
                            .child(
                                uniform_list(
                                    SharedString::from(format!("worksheet-rows-{tab}")),
                                    rows,
                                    cx.processor(move |app, range: Range<usize>, window, cx| {
                                        let editing = app.sheets.edit.as_ref().is_some_and(|edit| edit.input.focus_handle(cx).is_focused(window));
                                        let sheet = &document.workbook.sheets[tab];
                                        range
                                            .map(|index| {
                                                let row = sheet.rows.get(index);
                                                div()
                                                    .flex()
                                                    .h(px(28.))
                                                    .child(grid_cell(ROW_LABEL_WIDTH, true).child((index+1).to_string()))
                                                    .children((0..columns).map(|column| {
                                                        let cell = row
                                                            .and_then(|row| row.get(column))
                                                            .and_then(Option::as_deref);
                                                        let text = cell.map_or_else(String::new, |cell| {
                                                            if cell.value.is_empty() {
                                                                cell.input()
                                                            } else {
                                                                &cell.value
                                                            }.chars().take(500).collect::<String>()
                                                        });
                                                        let error = cell.is_some_and(|cell| cell.kind == SheetCellKind::Error || cell.calculation_error.is_some());
                                                        let place = (!editing && selected == (index, column)).then_some(Place::SheetCell(tab,index,column));
                                                        let lit = place.as_ref().is_some_and(|place| app.brick.is_on(place));
                                                        grid_cell(COLUMN_WIDTH, false)
                                                            .id(SharedString::from(format!("sheet-cell-{index}-{column}")))
                                                            .when(editing && selected == (index, column), |cell| cell.bg(rgb(FIELD)))
                                                            .when_some(place, |cell, place| cell.debug_selector(|| "sheet-selection".into()).child(app.brick.spot(place,px(2.))))
                                                            .text_color(rgb(if lit {brick::INK} else if error {DANGER} else {TEXT}))
                                                            .child(text)
                                                            .when(editable, |cell| cell.cursor_text())
                                                            .on_click(cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                                                                this.select_sheet_cell(index, column, event.click_count() > 1, window, cx);
                                                            }))

                                                    }))
                                            })
                                            .collect::<Vec<_>>()
                                    }),
                                )
                                .track_scroll(&self.sheets.grid.rows)
                                .flex_1()
                                .min_h_0()
                                .map(|list| crate::ui::elastic::elastic("sheet-body", list, &self.sheets.grid.rows)),
                            ),
                    ),
            )
            .into_any_element()
    }
}

// Keep a single black pixel between cells. Their outer dimensions are
// also used by the keyboard and scroll logic in grid.rs.
fn grid_cell(width: f32, header: bool) -> Div {
    div()
        .relative()
        .w(px(width))
        .h_full()
        .flex_none()
        .border_b_1()
        .border_r_1()
        .border_color(rgb(brick::GROUND))
        .px(px(8.))
        .py(px(4.))
        .text_size(px(13.))
        .line_height(px(19.))
        .truncate()
        .bg(rgb(if header { RAISED } else { PANEL }))
        .text_color(rgb(QUIET))
}
