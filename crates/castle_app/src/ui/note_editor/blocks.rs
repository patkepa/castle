//! Draws a note's blocks.

mod objects;

use std::{collections::HashMap, ops::Range};

use castle_runtime::{
    ATOM, Alignment, Atom, Block, BlockId, Container, Content, MarkKind, Marker, Text,
};
use gpui::{
    AnyElement, App, Context, FontWeight, HighlightStyle, MouseButton, Pixels, Role, SharedString,
    StyleRefinement, Window, div, prelude::*, px, rgb,
};
use gpui_kit::{
    base::text::{
        TextViewStyle,
        editor_host::{
            BlockNode, FlowPosition, InlineNode, LinkMark, Paragraph, RenderContext, TextMark,
        },
    },
    component::checkbox::Checkbox,
};

pub(super) use self::objects::Host;
use super::{NoteEditor, accessibility::AccessibleRow, field::Field};
use crate::theme::*;
use crate::ui::notes::{BULLET_INDENT, LIST_ITEM_GAP, LIST_MARGIN, bullet_column, horizontal_rule};

pub(super) type Cell = Option<(usize, usize)>;

/// Names one text of the note to the Kit.
pub(super) fn leaf_key(block: BlockId, cell: Cell) -> u64 {
    let cell = cell.map_or(0, |(row, column)| (row as u64 + 1) << 12 | column as u64);
    block.number() << 32 | cell
}

pub(super) fn render_context(host: &Host, cx: &App) -> RenderContext {
    let style = TextViewStyle::from_theme(&gpui_kit::base::Theme::global(cx))
        .with_foreground(rgb(TEXT_SECONDARY).into())
        // The Kit underlines links in their own color, so their text gets its
        // color from `link_colors` instead.
        .with_link(gpui::transparent_black())
        .with_link_hover(rgb(TEXT).into())
        .with_strong(HighlightStyle {
            color: Some(rgb(TEXT).into()),
            ..Default::default()
        })
        .with_inline_code(HighlightStyle {
            background_color: Some(rgb(PANEL).into()),
            ..Default::default()
        })
        .with_inline_code_style(
            StyleRefinement::default()
                .font_family(CODE_FONT)
                .text_color(rgb(TEXT))
                .px_1(),
        );
    RenderContext::from_app(cx)
        .with_style(style)
        .with_body_font_size(px(16.))
        .with_markdown_extensions(host.extensions())
        // The editor follows links itself, so that a drag can start on one.
        .on_link_click(|_, _, _, _| {})
}

/// Colors the links of a block's texts.
fn link_colors(block: &Block, mut context: RenderContext) -> RenderContext {
    for (cell, text) in texts(block) {
        let links = text
            .marks
            .iter()
            .filter(|mark| matches!(mark.kind, MarkKind::Link { .. }))
            .map(|mark| (mark.range.clone(), rgb(ACCENT_HOVER).into()))
            .collect::<Vec<_>>();
        if !links.is_empty() {
            context = context.with_foreground_ranges(leaf_key(block.id(), cell), links);
        }
    }
    context
}

/// What a block's labels depend on beyond the block itself.
#[derive(Default)]
pub(super) struct Numbering {
    items: HashMap<(BlockId, usize), u64>,
    footnotes: HashMap<String, usize>,
}

impl Numbering {
    pub(super) fn of(blocks: &[Block]) -> Self {
        let mut numbering = Self::default();
        // The last number of every list the current block is in.
        let mut lists: Vec<(&Container, u64)> = Vec::new();
        for block in blocks {
            for (_, text) in texts(block) {
                for atom in &text.atoms {
                    if let Atom::Footnote { label } = atom {
                        let next = numbering.footnotes.len() + 1;
                        numbering
                            .footnotes
                            .entry(label.to_lowercase())
                            .or_insert(next);
                    }
                }
            }
            for (level, container) in block.containers().iter().enumerate() {
                let before = lists.get(level).copied();
                if before.is_some() && !container.is_first() {
                    continue;
                }
                lists.truncate(level);
                let number = match (container, before) {
                    (Container::Item { .. }, Some((other, number)))
                        if container.continues_list(other) =>
                    {
                        number.saturating_add(1)
                    }
                    (
                        Container::Item {
                            marker: Marker::Number { value, .. },
                            ..
                        },
                        _,
                    ) => *value,
                    _ => 0,
                };
                lists.push((container, number));
                if matches!(
                    container,
                    Container::Item {
                        marker: Marker::Number { .. },
                        ..
                    }
                ) {
                    numbering.items.insert((block.id(), level), number);
                }
            }
            lists.truncate(block.containers().len());
        }
        numbering
    }

    pub(super) fn has_same_footnotes(&self, other: &Self) -> bool {
        self.footnotes == other.footnotes
    }

    pub(super) fn footnote(&self, label: &str) -> SharedString {
        match self.footnotes.get(&label.to_lowercase()) {
            Some(number) => number.to_string().into(),
            None => label.to_owned().into(),
        }
    }

    /// What stands beside the first block of a list item or footnote.
    pub(super) fn label(&self, block: &Block, level: usize) -> String {
        match &block.containers()[level] {
            Container::Item {
                marker: Marker::Number { value, .. },
                ..
            } => {
                let number = self.items.get(&(block.id(), level)).unwrap_or(value);
                format!("{number}.")
            }
            Container::Item { .. } => "•".to_owned(),
            Container::Footnote { label, .. } => format!("{}.", self.footnote(label)),
            Container::Quote { .. } => String::new(),
        }
    }
}

fn texts(block: &Block) -> impl Iterator<Item = (Cell, &Text)> {
    block
        .leaves()
        .filter_map(|(cell, _)| Some((cell, block.text_at(cell)?)))
}

pub(super) fn is_hidden(block: &Block) -> bool {
    matches!(block.content(), Content::Raw { hidden: true, .. })
}

/// A block's texts as the Kit draws them, in the order of `Block::leaves`.
/// `composing` is underlined.
pub(super) fn leaves(
    block: &Block,
    host: &Host,
    numbering: &Numbering,
    metrics: RowMetrics,
    composing: Option<(Cell, &Range<usize>)>,
) -> Vec<BlockNode> {
    let is_alone =
        matches!(block.content(), Content::Paragraph(text) if text.text.trim() == ATOM.to_string());
    block
        .leaves()
        .map(|(cell, shown)| {
            let composing = composing.and_then(|(at, range)| (at == cell).then_some(range));
            let key = leaf_key(block.id(), cell);
            let paragraph = match block.text_at(cell) {
                Some(text) => paragraph(text, composing, |atom| {
                    host.object(atom, is_alone, room(block, metrics), numbering)
                }),
                None => {
                    let marks = composing.map(|range| (range.clone(), underlined()));
                    let mut paragraph = Paragraph::default();
                    paragraph.push(InlineNode::new(shown.to_owned()).marks(Vec::from_iter(marks)));
                    paragraph
                }
            };
            BlockNode::Paragraph(paragraph.with_leaf_key(key))
        })
        .collect()
}

fn is_lone_asset(text: &Text) -> bool {
    text.text.trim() == ATOM.to_string()
        && matches!(
            text.atoms.first(),
            Some(Atom::Image { .. } | Atom::NoteLink { embed: true, .. })
        )
}

fn underlined() -> TextMark {
    TextMark::default().underline()
}

fn paragraph(
    text: &Text,
    composing: Option<&Range<usize>>,
    mut object: impl FnMut(&Atom) -> gpui_kit::base::text::MarkdownNode,
) -> Paragraph {
    let mut paragraph = Paragraph::default();
    let mut push = |range: Range<usize>, atom: Option<&Atom>| {
        let marks = runs(text, composing, range.clone());
        let node = match atom {
            Some(atom) => InlineNode::custom(object(atom)),
            None => InlineNode::new(text.text[range].to_owned()),
        };
        paragraph.push(node.marks(marks));
    };
    let mut start = 0;
    for ((at, atom), content) in text.text.match_indices(ATOM).zip(&text.atoms) {
        if start < at {
            push(start..at, None);
        }
        start = at + atom.len();
        push(at..start, Some(content));
    }
    if start < text.text.len() || start == 0 {
        push(start..text.text.len(), None);
    }
    paragraph
}

/// The formatting within `range`, as stretches that do not overlap.
fn runs(
    text: &Text,
    composing: Option<&Range<usize>>,
    range: Range<usize>,
) -> Vec<(Range<usize>, TextMark)> {
    let marks = text
        .marks
        .iter()
        .map(|mark| (&mark.range, Some(&mark.kind)))
        .chain(composing.map(|range| (range, None)))
        .filter(|(mark, _)| mark.start < range.end && mark.end > range.start)
        .collect::<Vec<_>>();
    let mut edges = marks
        .iter()
        .flat_map(|(mark, _)| [mark.start.max(range.start), mark.end.min(range.end)])
        .collect::<Vec<_>>();
    edges.sort_unstable();
    edges.dedup();
    edges
        .windows(2)
        .filter_map(|edge| {
            let style = marks
                .iter()
                .filter(|(mark, _)| mark.start <= edge[0] && edge[1] <= mark.end)
                .fold(TextMark::default(), |style, (_, kind)| match kind {
                    Some(MarkKind::Bold) => style.bold(),
                    Some(MarkKind::Italic) => style.italic(),
                    Some(MarkKind::Strike) => style.strikethrough(),
                    Some(MarkKind::Code) => style.code(),
                    Some(MarkKind::HardBreak) => style,
                    Some(MarkKind::Link { address, title }) => style.link(LinkMark {
                        url: address.clone().into(),
                        identifier: None,
                        title: title.clone().map(Into::into),
                    }),
                    None => style.underline(),
                });
            let within = edge[0] - range.start..edge[1] - range.start;
            (style != TextMark::default()).then_some((within, style))
        })
        .collect()
}

/// How much of the page's width a text has.
#[derive(Clone, Copy)]
pub(super) struct Room {
    inset: Pixels,
    columns: usize,
}

impl Room {
    fn width(self, page: Pixels) -> Pixels {
        let width = (page - self.inset) / self.columns as f32;
        if self.columns > 1 {
            // The padding and border of a cell.
            (width - px(25.)).max(px(63.))
        } else {
            width.max(px(80.))
        }
    }
}

fn is_bullet(container: &Container) -> bool {
    matches!(
        container,
        Container::Item {
            marker: Marker::Bullet(_),
            checked: None,
            ..
        }
    )
}

fn room(block: &Block, metrics: RowMetrics) -> Room {
    let inset = block
        .containers()
        .iter()
        .fold(px(0.), |inset, container| match container {
            Container::Quote { .. } => inset + metrics.quote_inset + metrics.quote_border,
            _ if is_bullet(container) => inset + metrics.bullet_indent,
            _ => inset + metrics.marker_width + metrics.marker_gap,
        });
    let columns = match block.content() {
        Content::Table(table) => table.alignments.len().max(1),
        _ => 1,
    };
    Room { inset, columns }
}

/// How many of its containers a block shares with the one before it.
fn shared(block: &Block) -> usize {
    let mut containers = block.containers().iter();
    containers
        .position(Container::is_first)
        .unwrap_or(block.containers().len())
}

/// The space above a block, as today's reader has it.
fn gap(block: &Block, previous: Option<&Block>) -> Pixels {
    if matches!(block.content(), Content::Paragraph(text) if is_lone_asset(text)) {
        // The asset brings its own.
        return px(0.);
    }
    let level = shared(block);
    let containers = block.containers();
    let after_heading =
        previous.is_some_and(|previous| matches!(previous.content(), Content::Heading { .. }));
    let after_list = matches!(
        previous.and_then(|block| block.containers().first()),
        Some(Container::Item { .. })
    );
    let above = match (containers.get(level), block.content()) {
        (Some(Container::Item { .. }), _) => {
            let previous = previous.and_then(|previous| previous.containers().get(level));
            let is_later = previous.is_some_and(|other| containers[level].continues_list(other));
            let is_nested = containers[..level]
                .iter()
                .any(|container| matches!(container, Container::Item { .. }));
            if is_later || is_nested {
                LIST_ITEM_GAP
            } else {
                LIST_MARGIN
            }
        }
        (Some(Container::Footnote { .. }), _) if begins_footnotes(block, previous) => 20.,
        (Some(Container::Footnote { .. }), _) => 12.,
        (Some(Container::Quote { .. }), _) => 24.,
        (None, Content::Heading { level: 1, .. }) => 38.,
        (None, Content::Heading { .. }) => 28.,
        (None, Content::Code { .. } | Content::Table(_)) => 24.,
        (None, Content::Divider) => 20.,
        (None, Content::Paragraph(_) | Content::Raw { .. }) => match containers.last() {
            Some(Container::Item { .. } | Container::Footnote { .. }) => 4.,
            Some(Container::Quote { .. }) => 12.,
            None if after_list => LIST_MARGIN,
            None => 20.,
        },
    };
    px(if after_heading {
        f32::max(above, 12.)
    } else {
        above
    })
}

/// Whether a block is the first of several footnotes in a row.
fn begins_footnotes(block: &Block, previous: Option<&Block>) -> bool {
    let is_footnote = |block: &Block| {
        let mut containers = block.containers().iter();
        containers.any(|container| matches!(container, Container::Footnote { .. }))
    };
    is_footnote(block) && !previous.is_some_and(is_footnote)
}

/// The heights of a block's lines, and of its text.
fn type_size(block: &Block) -> (Pixels, Pixels) {
    let (line, text) = match block.content() {
        Content::Heading { level: 1, .. } => (38., 32.),
        Content::Heading { level: 2, .. } => (32., 26.),
        Content::Heading { level: 3, .. } => (26., 21.),
        Content::Heading { .. } => (26., 17.),
        Content::Code { .. } => (22., 14.),
        Content::Table(_) => (23., 14.),
        _ => match block.containers().last() {
            Some(Container::Item { .. }) => (26., 16.),
            Some(_) => (23., 14.),
            None => (28., 16.),
        },
    };
    (px(line), px(text))
}

/// Text and embedded objects must agree on how much width remains in a list
/// or quote. Cards use the same type sizes and insets as their board preview.
#[derive(Clone, Copy)]
pub(super) struct RowMetrics {
    line_height: Pixels,
    text_size: Pixels,
    heading_weight: FontWeight,
    gap: Pixels,
    bullet_indent: Pixels,
    marker_width: Pixels,
    marker_gap: Pixels,
    quote_inset: Pixels,
    quote_border: Pixels,
    compact: bool,
}

impl RowMetrics {
    pub(super) fn new(block: &Block, previous: Option<&Block>, field: Option<&Field>) -> Self {
        let Some(field) = field else {
            let (line_height, text_size) = type_size(block);
            return Self {
                line_height,
                text_size,
                heading_weight: FontWeight::BOLD,
                gap: gap(block, previous),
                bullet_indent: px(BULLET_INDENT),
                marker_width: px(22.),
                marker_gap: px(12.),
                quote_inset: px(20.),
                quote_border: px(2.),
                compact: false,
            };
        };
        let zoom = field.card_zoom.unwrap_or(1.);
        let card = field.card_zoom.is_some();
        let (height, size) = match block.content() {
            Content::Heading { level: 1, .. } => (23., 17.),
            Content::Heading { level: 2, .. } => (21., 15.),
            Content::Heading { .. } => (20., 13.),
            _ => (19., if card { 12. } else { 13. }),
        };
        // Canvas headings share the preview's line height with body text.
        let height = if card { 18. } else { height };
        Self {
            line_height: px(height * zoom),
            text_size: px(size * zoom),
            heading_weight: if card {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::BOLD
            },
            gap: px(if previous.is_some() { 6. * zoom } else { 0. }),
            bullet_indent: px(BULLET_INDENT * zoom),
            marker_width: px(22. * zoom),
            marker_gap: px(4. * zoom),
            quote_inset: px(7. * zoom),
            quote_border: px(2. * zoom),
            compact: true,
        }
    }
}

/// Space around the visible row and any horizontal scroll inside it.
pub(super) struct RowLayout<'a> {
    pub(super) metrics: RowMetrics,
    pub(super) accessible: AccessibleRow,
    pub(super) scroll: Option<gpui::ScrollHandle>,
    pub(super) previous: Option<&'a Block>,
    pub(super) next: Option<&'a Block>,
}

pub(super) fn row(
    block: &Block,
    leaves: &[BlockNode],
    layout: RowLayout<'_>,
    numbering: &Numbering,
    context: &RenderContext,
    window: &mut Window,
    cx: &mut Context<NoteEditor>,
) -> AnyElement {
    if is_hidden(block) {
        return div().into_any_element();
    }
    let metrics = layout.metrics;
    let RowMetrics {
        text_size,
        line_height,
        gap,
        ..
    } = metrics;
    let context = if metrics.compact {
        context.clone().with_body_font_size(text_size)
    } else {
        context.clone()
    };
    let context = &link_colors(block, context);
    let block_id = block.id();
    let control =
        match block.content() {
            Content::Table(_) => Some(
                super::menus::tool("Edit table")
                    .tab_stop(true)
                    .label("Table")
                    .dropdown_caret(true)
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.table_menu(block_id, window, cx)
                    })),
            ),
            Content::Code { language, .. } => Some(
                super::menus::tool("Change code language")
                    .tab_stop(true)
                    .label(if language.is_empty() {
                        "Plain text".to_owned()
                    } else {
                        language.clone()
                    })
                    .dropdown_caret(true)
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.code_language(block_id, window, cx)
                    })),
            ),
            _ => None,
        }
        .map(|button| {
            div()
                .flex()
                .justify_end()
                .px_1()
                .py_1()
                .debug_selector(|| "note-block-menu".into())
                .key_context("CastleNoteHeader")
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(button)
        });
    let accessible = layout.accessible;
    let mut texts = leaves.iter().enumerate().map(|(index, leaf)| {
        let flow = FlowPosition::at(&[leaf], 0, true);
        let element = leaf.render(0, flow, context, window, cx);
        accessible.describe(index, element)
    });
    let content = content(
        block,
        &mut texts,
        control,
        layout.scroll,
        accessible.label.clone(),
        metrics.heading_weight,
    )
    .text_size(text_size)
    .line_height(line_height);
    drop(texts);

    let first = shared(block);
    let mut row = content.into_any_element();
    if first == block.containers().len() {
        row = div().w_full().pt(gap).child(row).into_any_element();
    }
    for (level, container) in block.containers().iter().enumerate().rev() {
        row = match container {
            Container::Quote { .. } => {
                let goes_on = layout.next.is_some_and(|next| shared(next) > level);
                div()
                    .w_full()
                    .pl(metrics.quote_inset)
                    .when(!metrics.compact && container.is_first(), |quote| {
                        quote.pt_2()
                    })
                    .when(!metrics.compact && !goes_on, |quote| quote.pb_2())
                    .border_l(metrics.quote_border)
                    .border_color(rgb(ACCENT))
                    .child(row)
            }
            Container::Item { .. } | Container::Footnote { .. } => {
                let is_footnote = matches!(container, Container::Footnote { .. });
                let column = if is_bullet(container) {
                    bullet_column(metrics.bullet_indent)
                } else {
                    div()
                        .w(metrics.marker_width)
                        .mr(metrics.marker_gap)
                        .flex_none()
                        .text_color(rgb(if is_footnote { MUTED } else { ACCENT_HOVER }))
                };
                div()
                    .w_full()
                    .flex()
                    .items_start()
                    .child(
                        column
                            .text_size(if metrics.compact {
                                text_size
                            } else {
                                px(if is_footnote { 14. } else { 16. })
                            })
                            .line_height(line_height)
                            .when(container.is_first(), |marker| {
                                marker.child(self::marker(
                                    block,
                                    level,
                                    line_height,
                                    numbering,
                                    &accessible.label,
                                    cx,
                                ))
                            }),
                    )
                    .child(div().min_w_0().flex_1().child(row))
            }
        }
        .into_any_element();
        if level == first && begins_footnotes(block, layout.previous) {
            row = div()
                .w_full()
                .pt_3()
                .border_t_1()
                .border_color(rgb(LINE))
                .child(
                    div()
                        .mb_3()
                        .text_sm()
                        .text_color(rgb(MUTED))
                        .child("Footnotes"),
                )
                .child(row)
                .into_any_element();
        }
        if level == first {
            row = div().w_full().pt(gap).child(row).into_any_element();
        }
    }
    row
}

fn marker(
    block: &Block,
    level: usize,
    line_height: Pixels,
    numbering: &Numbering,
    label: &SharedString,
    cx: &mut Context<NoteEditor>,
) -> AnyElement {
    let Container::Item {
        checked: Some(checked),
        ..
    } = block.containers()[level]
    else {
        let label = numbering.label(block, level);
        let Container::Footnote { label: name, .. } = &block.containers()[level] else {
            return label.into_any_element();
        };
        let name = name.clone();
        return div()
            .id(("note-footnote", block.id().number()))
            .cursor_pointer()
            .hover(|style| style.text_color(rgb(TEXT)))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |editor, _, _, cx| editor.show_reference(&name, cx)))
            .child(label)
            .into_any_element();
    };
    let id = block.id();
    div()
        .h(line_height)
        .flex()
        .items_center()
        .child(
            Checkbox::new(("note-checkbox", leaf_key(id, Some((level, 0)))))
                .checked(checked)
                .accessibility_label(label.clone())
                .on_click(cx.listener(move |editor, _, window, cx| {
                    editor.toggle_checked(id, window, cx);
                })),
        )
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .into_any_element()
}

fn content(
    block: &Block,
    texts: &mut dyn Iterator<Item = AnyElement>,
    control: Option<gpui::Div>,
    scroll: Option<gpui::ScrollHandle>,
    label: SharedString,
    heading_weight: FontWeight,
) -> gpui::Stateful<gpui::Div> {
    let number = block.id().number();
    let row = div()
        .id(("note-block", number))
        .debug_selector(move || format!("note-block-{number}"))
        .w_full()
        .min_w_0();
    match block.content() {
        Content::Heading { level, .. } => row
            .role(Role::Heading)
            .aria_level(usize::from(*level))
            .aria_label(label)
            .font_weight(heading_weight)
            .text_color(rgb(TEXT))
            .children(texts),
        Content::Code { .. } => row
            .role(Role::Code)
            .aria_label(label)
            .border_1()
            .border_color(rgb(LINE))
            .bg(rgb(PANEL))
            .children(control.map(|toolbar| toolbar.border_b_1().border_color(rgb(LINE))))
            .child(
                div()
                    .p_5()
                    .font_family(CODE_FONT)
                    .text_color(rgb(TEXT_SECONDARY))
                    .children(texts),
            ),
        Content::Table(table) => {
            let drawn = row
                .role(Role::Table)
                .aria_label(label)
                .children(
                    control
                        .map(|toolbar| toolbar.border_r_1().border_b_1().border_color(rgb(LINE))),
                )
                .border_t_1()
                .border_l_1()
                .border_color(rgb(LINE));
            let mut grid = div()
                .id(("note-grid", block.id().number()))
                .w_full()
                .overflow_x_scroll()
                .when_some(scroll, |el, scroll| el.track_scroll(&scroll));
            for (index, cells) in table.rows.iter().enumerate() {
                let mut line = div().flex().min_w(px(88. * table.alignments.len() as f32));
                for column in 0..cells.cells().len().min(table.alignments.len()) {
                    let cell = div()
                        .min_w_0()
                        .flex_1()
                        .p_3()
                        .border_r_1()
                        .border_b_1()
                        .border_color(rgb(LINE))
                        .bg(rgb(if index == 0 { PANEL } else { CANVAS }))
                        .when(index == 0, |cell| cell.font_weight(FontWeight::BOLD))
                        .flex();
                    let cell = match table.alignments.get(column) {
                        Some(Alignment::Center) => cell.justify_center(),
                        Some(Alignment::Right) => cell.justify_end(),
                        _ => cell,
                    };
                    line = line.child(cell.child(div().min_w_0().children(texts.next())));
                }
                grid = grid.child(line);
            }
            drawn.child(grid).text_color(rgb(TEXT_SECONDARY))
        }
        Content::Divider => row.role(Role::Splitter).child(horizontal_rule()),
        Content::Paragraph(_) | Content::Raw { .. } => row
            .role(Role::Paragraph)
            .aria_label(label)
            .text_color(rgb(TEXT_SECONDARY))
            .children(texts),
    }
}
