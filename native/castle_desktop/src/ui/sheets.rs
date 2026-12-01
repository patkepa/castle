use std::{collections::BTreeSet, ops::Range, path::PathBuf, sync::Arc};

use castle_runtime::{
    MAX_PREVIEW_COLUMNS, MAX_PREVIEW_ROWS, ManagedSheet, SheetCellKind, SpreadsheetDocument,
    spreadsheet_column_label,
};
use gpui::{
    AnyElement, Context, Div, ExternalPaths, FontWeight, PathPromptOptions, SharedString, Stateful,
    div, prelude::*, px, rgb, uniform_list,
};

use super::CastleApp;
use crate::{route::Route, theme::*};

#[derive(Default)]
pub(super) struct SheetsState {
    files: Option<Vec<ManagedSheet>>,
    listing: bool,
    catalog_error: Option<String>,
    opening: bool,
    requested: bool,
    generation: u64,
    document: Option<Arc<SpreadsheetDocument>>,
    tab: usize,
    error: Option<String>,
}

impl SheetsState {
    pub(super) fn change_route(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.document = None;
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
                        OpenSheet::Managed(path) => client.open_sheet(path),
                        OpenSheet::Local(path) => SpreadsheetDocument::open_local(&path),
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
                match result {
                    Ok(document) => {
                        this.sheets.document = Some(Arc::new(document));
                        this.sheets.tab = 0;
                    }
                    Err(error) => this.sheets.error = Some(format!("{error:#}")),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn pick_sheet(&mut self, cx: &mut Context<Self>) {
        if self.sheets.opening {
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
        let title = opened.map_or_else(
            || if is_library { "Sheets" } else { "Spreadsheet" }.to_owned(),
            |document| document.file.name.clone(),
        );
        div()
            .id("sheets")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .bg(rgb(CANVAS))
            .when(is_library, |page| {
                page.on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                    if !this.sheets.opening
                        && let Some(path) = paths.paths().first()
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
                    .gap_3()
                    .p_3()
                    .border_b_1()
                    .border_color(rgb(LINE))
                    .when(
                        !is_library || opened.is_some() || !folder.is_empty(),
                        |bar| {
                            let parent = if is_library && opened.is_none() {
                                folder[..folder.len().saturating_sub(1)].to_vec()
                            } else {
                                folder.to_vec()
                            };
                            bar.child(
                                sheet_button("sheets-back", "Back to sheets", false).on_click(
                                    cx.listener(move |this, _, _, cx| {
                                        let route = Route::SheetLibrary(parent.clone());
                                        if this.route == route {
                                            this.sheets.change_route();
                                            cx.notify();
                                        } else {
                                            this.navigate(route, cx);
                                        }
                                    }),
                                ),
                            )
                        },
                    )
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .when(opened.is_none() && !folder.is_empty(), |bar| {
                        bar.child(
                            div()
                                .text_sm()
                                .text_color(rgb(MUTED))
                                .child(folder.join(" / ")),
                        )
                    })
                    .child(div().flex_1())
                    .when(is_library, |bar| {
                        bar.child(
                            sheet_button("refresh-sheets", "Refresh", false)
                                .on_click(cx.listener(|this, _, _, cx| this.refresh_sheets(cx))),
                        )
                        .child(
                            sheet_button("open-local-sheet", "Open local ODS…", false)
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
            .overflow_y_scroll()
            .p_3()
            .flex()
            .flex_col()
            .gap_2()
            .when(empty, |body| {
                body.child(
                    div()
                        .p_2()
                        .text_sm()
                        .text_color(rgb(MUTED))
                        .child("No ODS workbooks in this folder."),
                )
            })
            .children(directory_names.into_iter().map(|directory| {
                let mut path = folder.to_vec();
                path.push(directory.to_owned());
                sheet_button(
                    SharedString::from(format!("sheet-directory-{directory}")),
                    format!("Folder · {directory}"),
                    false,
                )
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
                sheet_button(
                    SharedString::from(format!("sheet-file-{}", file.relative_path)),
                    file.name.clone(),
                    false,
                )
                .on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.navigate(Route::Sheet(parts.clone()), cx)
                    }),
                )
            }))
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
        let tabs = document
            .workbook
            .sheets
            .iter()
            .enumerate()
            .map(|(index, sheet)| {
                sheet_button(
                    SharedString::from(format!("worksheet-{index}")),
                    sheet.name.clone(),
                    index == tab,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.sheets.tab = index;
                    cx.notify();
                }))
            })
            .collect::<Vec<_>>();
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(
                div()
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
                    .gap_2()
                    .p_2()
                    .children(tabs),
            )
            .child(
                div()
                    .id("worksheet-grid")
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .overflow_x_scroll()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .h_full()
                            .w(px(52. + 120. * columns as f32))
                            .child(
                                div()
                                    .flex()
                                    .h(px(28.))
                                    .flex_none()
                                    .child(grid_cell("", 52., true, false))
                                    .children((0..columns).map(|column| {
                                        grid_cell(
                                            spreadsheet_column_label(column),
                                            120.,
                                            true,
                                            false,
                                        )
                                    })),
                            )
                            .child(
                                uniform_list(
                                    SharedString::from(format!("worksheet-rows-{tab}")),
                                    rows,
                                    cx.processor(move |_, range: Range<usize>, _, _| {
                                        let sheet = &document.workbook.sheets[tab];
                                        range
                                            .map(|index| {
                                                let row = sheet.rows.get(index);
                                                div()
                                                    .flex()
                                                    .h(px(28.))
                                                    .child(grid_cell(
                                                        (index + 1).to_string(),
                                                        52.,
                                                        true,
                                                        false,
                                                    ))
                                                    .children((0..columns).map(|column| {
                                                        let cell = row
                                                            .and_then(|row| row.get(column))
                                                            .and_then(Option::as_deref);
                                                        let text =
                                                            cell.map_or_else(String::new, |cell| {
                                                                cell.value
                                                                    .chars()
                                                                    .take(500)
                                                                    .collect::<String>()
                                                            });
                                                        grid_cell(
                                                            text,
                                                            120.,
                                                            false,
                                                            cell.is_some_and(|cell| {
                                                                cell.kind == SheetCellKind::Error
                                                            }),
                                                        )
                                                    }))
                                            })
                                            .collect::<Vec<_>>()
                                    }),
                                )
                                .flex_1()
                                .min_h_0(),
                            ),
                    ),
            )
            .into_any_element()
    }
}

fn sheet_button(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    selected: bool,
) -> Stateful<Div> {
    div()
        .id(id.into())
        .tab_index(0)
        .cursor_pointer()
        .flex_none()
        .px_3()
        .py_2()
        .text_sm()
        .rounded_sm()
        .border_1()
        .border_color(rgb(LINE))
        .bg(rgb(if selected { ACTIVE } else { PANEL }))
        .hover(|style| style.bg(rgb(ACTIVE)))
        .focus(|style| style.border_color(rgb(ACCENT)))
        .child(label.into())
}

fn grid_cell(value: impl Into<SharedString>, width: f32, header: bool, error: bool) -> Div {
    div()
        .w(px(width))
        .h_full()
        .flex_none()
        .border_b_1()
        .border_r_1()
        .border_color(rgb(LINE))
        .px_2()
        .py_1()
        .text_xs()
        .truncate()
        .bg(rgb(if header { NAV } else { PANEL }))
        .text_color(rgb(if error {
            DANGER
        } else if header {
            MUTED
        } else {
            TEXT
        }))
        .child(value.into())
}
