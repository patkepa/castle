//! Panels beside a page, such as the details of what is selected there.

use gpui::{
    BoxShadow, Corners, Div, MouseButton, Pixels, SharedString, Stateful, Styled, div, prelude::*,
    px, rgb,
};

use gpui_kit::base::Dialog;

use super::{CastleApp, brick};
use crate::theme::*;

/// How far the words in a panel are from its edges.
pub(super) const PANEL_INSET: f32 = 22.;
/// How far a row sticks out beyond the words when it is pointed at.
const ROW_INSET: f32 = 8.;

impl CastleApp {
    /// Window-level modal. Kit confines focus and stacks nested pickers.
    /// The foreground gets the last offer for the white, even with no caret.
    pub(super) fn modal(
        &self,
        label: &'static str,
        panel: impl IntoElement,
        cx: &mut gpui::App,
    ) -> Dialog {
        Dialog::new(cx)
            .accessibility_label(label)
            .backdrop(
                div()
                    .absolute()
                    .inset_0()
                    .occlude()
                    .bg(gpui::rgba(DIMMED_PAGE))
                    .child(self.brick.cover()),
            )
            .popup(panel)
            .child(self.brick.flight())
    }

    /// A stone that lies back beside the page, in the corner of the window.
    pub(super) fn side_panel(&self) -> Div {
        let corners = Corners {
            bottom_right: brick::OUTER_CORNER,
            ..Corners::all(brick::CORNER)
        };
        self.brick
            .slab_of(self.brick.stone(None).back().corners(corners))
            .h_full()
            .flex()
            .flex_col()
            .text_size(px(UI_SIZE))
            .line_height(px(UI_LINE))
    }

    /// A row of a list in a panel.
    pub(super) fn detail_row(&self, id: impl Into<SharedString>) -> Stateful<Div> {
        let id = id.into();
        div()
            .id(id.clone())
            .group(id)
            .flex_none()
            .min_h(self.metrics().task_relation_row)
            .mx(px(-ROW_INSET))
            .px(px(ROW_INSET))
            .py(px(4.))
            .flex()
            .items_center()
            .gap(px(11.))
            .rounded(px(7.))
            .hover(|row| row.bg(rgb(RAISED)).text_color(rgb(TEXT)))
    }

    /// A row that leads somewhere, with a quiet word about it at its end.
    pub(super) fn link_row(
        &self,
        id: impl Into<SharedString>,
        title: impl Into<SharedString>,
        about: impl IntoElement,
    ) -> Stateful<Div> {
        self.detail_row(id)
            .tab_index(0)
            .cursor_pointer()
            .text_color(rgb(QUIET))
            .focus_visible(|row| row.bg(rgb(RAISED)).text_color(rgb(TEXT)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .line_clamp(2)
                    .text_ellipsis()
                    .child(title.into()),
            )
            .child(
                div()
                    .flex_none()
                    .max_w(gpui::relative(0.5))
                    .truncate()
                    .text_color(rgb(MUTED))
                    .child(about),
            )
    }

    /// Holds what a row only shows while it is pointed at. Fingers can't
    /// point, so touch screens always show it. Clicking it isn't a click on
    /// the row.
    pub(super) fn revealed(&self, row: impl Into<SharedString>) -> Div {
        let controls = div()
            .flex_none()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        controls.when(!self.on_tablet() && !self.on_phone(), |controls| {
            controls
                .opacity(0.)
                .group_hover(row, |controls| controls.opacity(1.))
        })
    }
}

/// Shared focus scope and sizing for short creation forms.
pub(super) fn creation_panel(id: &'static str, width: f32, window: &gpui::Window) -> Stateful<Div> {
    let viewport = window.viewport_size();
    afloat(div())
        .id(id)
        .debug_selector(move || id.into())
        .occlude()
        .tab_group()
        .w(px(width).min(viewport.width - px(24.)))
        .max_h(viewport.height - px(36.))
        .flex()
        .flex_col()
        .px(px(PANEL_INSET))
        .py(px(16.))
        .gap(px(12.))
        .font_family(UI_FONT)
        .text_size(px(UI_SIZE))
        .line_height(px(UI_LINE))
        .text_color(rgb(TEXT))
}

/// The corner of what floats above the page.
pub(super) const FLOAT_CORNER: Pixels = px(8.);

/// A menu, card or tool bar that floats above the page. The black around it
/// is as wide as a gap between stones.
pub(super) fn afloat<E: Styled>(surface: E) -> E {
    surface
        .bg(rgb(RAISED))
        .rounded(FLOAT_CORNER)
        .shadow(vec![edge()])
}

/// How far the rows of a menu are from its edges.
const MENU_INSET: Pixels = px(5.);

/// Holds the rows of a menu.
pub(super) fn menu_rows() -> Div {
    div().p(MENU_INSET).flex().flex_col()
}

/// Splits a menu into groups, as if each lay on a stone of its own.
pub(super) fn joint() -> Div {
    div()
        .flex_none()
        .mx(-MENU_INSET)
        .my(MENU_INSET)
        .h(px(brick::GAP))
        .bg(rgb(brick::GROUND))
}

/// The black around something that lies on top of the page.
pub(super) fn edge() -> BoxShadow {
    BoxShadow::new(px(0.), px(0.), rgb(brick::GROUND).into()).spread_radius(px(brick::GAP))
}

/// The words above a list in a panel, with room for a detail at the right.
pub(super) fn section_heading(text: &'static str) -> Div {
    div()
        .flex_none()
        .mt(px(24.))
        .mb(px(6.))
        .flex()
        .justify_between()
        .text_size(px(12.5))
        .line_height(px(18.))
        .text_color(rgb(MUTED))
        .child(div().font_weight(gpui::FontWeight::MEDIUM).child(text))
}
