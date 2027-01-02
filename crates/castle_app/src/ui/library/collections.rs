//! Collection folders on Home and in the full, filterable browser.

use std::ops::Range;

use castle_runtime::{AppSnapshot, SectionSummary};
use gpui::{
    AnyElement, Context, Div, UniformListScrollHandle, div, prelude::*, px, rgb, uniform_list,
};

use super::CastleApp;
use crate::{
    route::Route,
    theme::*,
    ui::{
        brick::{GAP, Place},
        icons::icon,
        sentence::count,
    },
};

pub(super) const HEADING_HEIGHT: f32 = 52.;
pub(super) const TILE_HEIGHT: f32 = 94.;

pub(super) fn matching<'a>(
    library: &'a AppSnapshot,
    query: &'a str,
) -> impl Iterator<Item = &'a SectionSummary> {
    library.sections.iter().filter(move |section| {
        query.is_empty()
            || section.label.to_lowercase().contains(query)
            || section.id.contains(query)
    })
}

/// Keep the same column widths on the last row and while filtering.
pub(super) fn columns(width: f32, total: usize) -> usize {
    let fit = ((width + GAP) / (184. + GAP)) as usize;
    let capacity = fit.clamp(if width >= 300. { 2 } else { 1 }, 6);
    // Balance two short rows, e.g. six folders in two rows of three.
    if total > capacity && total <= capacity * 2 {
        total.div_ceil(2)
    } else {
        capacity
    }
}

impl CastleApp {
    pub(super) fn collections_heading(
        &self,
        total: usize,
        index: usize,
        cx: &mut Context<Self>,
    ) -> Div {
        let place = Place::Folder("collections".into());
        let inks = self.brick.inks(&place);
        let content = div()
            .size_full()
            .flex()
            .items_center()
            .gap(px(9.))
            .px(px(16.))
            .child(
                div()
                    .font_family(HEAD_FONT)
                    .text_size(px(19.))
                    .line_height(px(24.))
                    .text_color(rgb(inks.title))
                    .child("Collections"),
            )
            .child(
                div()
                    .figures()
                    .text_color(rgb(inks.body))
                    .child(total.to_string()),
            )
            .child(icon("chevron-right", 14, inks.body));
        div()
            .flex_none()
            .h(px(HEADING_HEIGHT))
            .child(self.entry_stone(
                "home-collections".into(),
                &format!("Browse collections, {total} total"),
                place,
                index,
                0.,
                Route::Collections,
                content,
                cx,
            ))
    }

    pub(super) fn collection_row(
        &self,
        sections: &[SectionSummary],
        columns: usize,
        start: usize,
        cx: &mut Context<Self>,
    ) -> Div {
        div()
            .w_full()
            .flex_none()
            .h(px(TILE_HEIGHT))
            .flex()
            .gap(px(GAP))
            .children((0..columns).map(|column| {
                div()
                    .min_w_0()
                    .flex_1()
                    .h_full()
                    .when_some(sections.get(column), |cell, section| {
                        cell.child(self.collection_tile(section, start + column, cx))
                    })
            }))
    }

    fn collection_tile(
        &self,
        section: &SectionSummary,
        index: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = format!("section-tile-{}", section.id);
        let place = Place::Folder(id.clone().into());
        let inks = self.brick.inks(&place);
        let notes = count(section.count as i64, "1 note", "notes");
        let label = format!("{}, {notes}", section.label);
        let content = div()
            .size_full()
            .flex()
            .flex_col()
            .justify_between()
            .px(px(16.))
            .py(px(14.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(icon("folder-close", 24, inks.body))
                    .child(
                        div()
                            .figures()
                            .text_size(px(12.5))
                            .text_color(rgb(inks.faint))
                            .child(notes),
                    ),
            )
            .child(
                div()
                    .line_clamp(2)
                    .text_ellipsis()
                    .font_family(HEAD_FONT)
                    .text_size(px(16.))
                    .line_height(px(21.))
                    .text_color(rgb(inks.title))
                    .child(section.label.clone()),
            );
        self.entry_stone(
            id,
            &label,
            place,
            index,
            0.,
            Route::browse(&section.id, Vec::new()),
            content,
            cx,
        )
    }

    pub(super) fn render_collections(
        &self,
        sections: Vec<SectionSummary>,
        columns: usize,
        scroll: &UniformListScrollHandle,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        uniform_list(
            "library-section-rows",
            sections.len().div_ceil(columns),
            cx.processor(move |this, rows: Range<usize>, _, cx| {
                rows.map(|row| {
                    let start = row * columns;
                    div().pb(px(GAP)).child(this.collection_row(
                        &sections[start..],
                        columns,
                        start,
                        cx,
                    ))
                })
                .collect::<Vec<_>>()
            }),
        )
        .min_h_0()
        .flex_1()
        .track_scroll(scroll)
    }
}
