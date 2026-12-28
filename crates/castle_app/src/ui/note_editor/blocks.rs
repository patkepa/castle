//! Draws a note's blocks.

mod objects;

use std::{collections::HashMap, ops::Range};

use castle_runtime::{
    ATOM, Alignment, Atom, Block, BlockId, Container, Content, Mark, MarkKind, Marker, Text,
};
use gpui::{
    AnyElement, App, Context, FontWeight, HighlightStyle, Hsla, MouseButton, Pixels, Role,
    SharedString, StyleRefinement, Window, div, prelude::*, px, rgb, rgba,
};
use gpui_kit::base::text::{
    TextViewStyle,
    editor_host::{
        BlockNode, FlowPosition, InlineNode, LinkMark, Paragraph, RenderContext, TextMark,
    },
};

pub(super) use self::objects::Host;
use super::{FormFactor, NoteEditor, accessibility::AccessibleRow, field::Field, pen};
use crate::theme::*;
use crate::ui::{
    brick::INK,
    canvas::{CARD_LINE, CARD_TEXT, card_heading},
    controls::completion_checkbox,
    notes::horizontal_rule,
    reading,
};

pub(super) type Cell = Option<(usize, usize)>;

/// Names the hover group of a block.
const BLOCK: &str = "note-block";

/// Names one text of the note to the Kit.
pub(super) fn leaf_key(block: BlockId, cell: Cell) -> u64 {
    let cell = cell.map_or(0, |(row, column)| (row as u64 + 1) << 12 | column as u64);
    block.number() << 32 | cell
}

pub(super) fn render_context(host: &Host, cx: &App) -> RenderContext {
    let style = TextViewStyle::from_theme(&gpui_kit::base::Theme::global(cx))
        .with_foreground(rgb(TEXT_SECONDARY).into())
        // This is the color of the line below a link. Its words are as bright
        // as the ones around them, see `foregrounds`.
        .with_link(rgb(reading::LINK_LINE).into())
        .with_link_hover(rgb(TEXT).into())
        .with_strong(HighlightStyle::default())
        .with_inline_code(HighlightStyle {
            background_color: Some(rgba(reading::CODE_GROUND).into()),
            ..Default::default()
        })
        .with_inline_code_style(
            StyleRefinement::default()
                .font_family(CODE_FONT)
                .rounded(px(4.))
                .px(px(5.)),
        );
    RenderContext::from_app(cx)
        .with_style(style)
        .with_body_font_size(px(16.))
        .with_markdown_extensions(host.extensions())
        // The editor follows links itself, so that a drag can start on one.
        .on_link_click(|_, _, _, _| {})
}

/// Colors the links of a block's texts, and whatever is on white.
fn foregrounds(
    block: &Block,
    color: Hsla,
    on_white: &[(Cell, Range<usize>)],
    mut context: RenderContext,
) -> RenderContext {
    for (cell, _) in block.leaves() {
        let links = block.text_at(cell).into_iter().flat_map(|text| {
            let is_link = |mark: &&Mark| matches!(mark.kind, MarkKind::Link { .. });
            text.marks.iter().filter(is_link)
        });
        // The later ones win where they overlap.
        let mut ranges = links
            .map(|link| (link.range.clone(), color))
            .collect::<Vec<_>>();
        let on_white = on_white.iter().filter(|(at, _)| *at == cell);
        ranges.extend(on_white.map(|(_, range)| (range.clone(), rgb(INK).into())));
        if !ranges.is_empty() {
            context = context.with_foreground_ranges(leaf_key(block.id(), cell), ranges);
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
            // The padding of a cell and the gap beside it.
            (width - px(26.)).max(px(62.))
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
            Container::Quote { .. } => inset + metrics.quote_sides,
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

/// The space above a block: what it wants there or what the one before it
/// wants below, whichever is more.
fn gap(block: &Block, previous: Option<&Block>) -> Pixels {
    if matches!(block.content(), Content::Paragraph(text) if is_lone_asset(text)) {
        // The asset brings its own.
        return px(0.);
    }
    let level = shared(block);
    let (around, containers) = block.containers().split_at(level);
    let is_item = |container: &Container| matches!(container, Container::Item { .. });
    let above = match (containers.first(), block.content()) {
        (Some(Container::Item { .. }), _) => 0.,
        (Some(Container::Footnote { .. }), _) if begins_footnotes(block, previous) => {
            reading::heading(2).above
        }
        (Some(Container::Footnote { .. }), _) => reading::ITEM_GAP,
        (Some(Container::Quote { .. }), _) => reading::BLOCK_GAP,
        (None, content) => margins(content).0,
    };
    let Some(previous) = previous else {
        // The title has some space below it.
        return px((above - reading::FIRST_GAP).max(0.));
    };
    let below = match (previous.containers().get(level), containers.first()) {
        // Items stay close together, and so does whatever else is in one.
        (Some(before), Some(now)) if now.continues_list(before) => reading::ITEM_GAP,
        _ if around.iter().any(is_item) => reading::ITEM_GAP,
        (Some(Container::Footnote { .. }), _) => reading::ITEM_GAP,
        (Some(Container::Item { .. }), _) => reading::LIST_GAP,
        (Some(Container::Quote { .. }), _) => reading::BLOCK_GAP,
        (None, _) => margins(previous.content()).1,
    };
    px(above.max(below))
}

/// The space above and below a block that isn't in a list or quote.
fn margins(content: &Content) -> (f32, f32) {
    match content {
        Content::Heading { level, .. } => {
            let heading = reading::heading(usize::from(*level));
            (heading.above, heading.below)
        }
        Content::Code { .. } | Content::Table(_) => (reading::LIST_GAP, reading::BLOCK_GAP),
        Content::Divider => (reading::RULE_GAP, reading::RULE_GAP),
        Content::Paragraph(_) | Content::Raw { .. } => (0., reading::PARAGRAPH_GAP),
    }
}

/// Whether a block is the first of several footnotes in a row.
fn begins_footnotes(block: &Block, previous: Option<&Block>) -> bool {
    let is_footnote = |block: &Block| {
        let mut containers = block.containers().iter();
        containers.any(|container| matches!(container, Container::Footnote { .. }))
    };
    is_footnote(block) && !previous.is_some_and(is_footnote)
}

/// The size of a block's text, and the height of its lines.
fn type_size(block: &Block) -> (f32, f32) {
    match block.content() {
        Content::Heading { level, .. } => {
            let heading = reading::heading(usize::from(*level));
            (heading.size, heading.line)
        }
        Content::Code { .. } => reading::CODE,
        Content::Table(_) => reading::TABLE,
        _ => match block.containers().last() {
            Some(Container::Quote { .. }) => reading::QUOTE,
            Some(Container::Footnote { .. }) => reading::FOOTNOTE,
            _ => reading::BODY,
        },
    }
}

/// How far the text of a list is indented on a card, and the line beside a
/// quote there.
const CARD_INDENT: f32 = 16.;
const CARD_QUOTE_LINE: f32 = 2.;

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
    /// What a quote takes from the width of its text.
    quote_sides: Pixels,
    compact: bool,
}

impl RowMetrics {
    pub(super) fn new(block: &Block, previous: Option<&Block>, field: Option<&Field>) -> Self {
        let Some(field) = field else {
            let (text_size, line_height) = type_size(block);
            return Self {
                line_height: px(line_height),
                text_size: px(text_size),
                heading_weight: FontWeight::SEMIBOLD,
                gap: gap(block, previous),
                bullet_indent: px(reading::ITEM_INDENT),
                marker_width: px(reading::ITEM_INDENT),
                marker_gap: px(0.),
                quote_inset: px(reading::QUOTE_INSET),
                quote_sides: px(2. * reading::QUOTE_INSET),
                compact: false,
            };
        };
        let zoom = field.card_zoom.unwrap_or(1.);
        let card = field.card_zoom.is_some();
        let (height, size) = match block.content() {
            // Headings on a card share the line height of its text.
            Content::Heading { level, .. } if card => (CARD_LINE, card_heading((*level).into())),
            Content::Heading { level: 1, .. } => (23., 17.),
            Content::Heading { level: 2, .. } => (21., 15.),
            Content::Heading { .. } => (20., 13.),
            _ => (CARD_LINE, CARD_TEXT),
        };
        Self {
            line_height: px(height * zoom),
            text_size: px(size * zoom),
            heading_weight: if card {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::BOLD
            },
            gap: px(if previous.is_some() { 6. * zoom } else { 0. }),
            bullet_indent: px(CARD_INDENT * zoom),
            marker_width: px(22. * zoom),
            marker_gap: px(4. * zoom),
            quote_inset: px(7. * zoom),
            quote_sides: px((7. + CARD_QUOTE_LINE) * zoom),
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
    /// How bright its words are, if that depends on the white.
    pub(super) gray: Option<u32>,
    /// The parts of its texts that are on white.
    pub(super) on_white: Vec<(Cell, Range<usize>)>,
    /// Which of its texts the cursor is in.
    pub(super) pen: Option<usize>,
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
    let color = |plain: u32| rgb(layout.gray.unwrap_or(plain));
    let context = &foregrounds(
        block,
        color(TEXT_SECONDARY).into(),
        &layout.on_white,
        context,
    );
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
            // It lies over the corner of the block while the cursor or the
            // pointer is there. Fingers can't point.
            let shown = layout.pen.is_some() || FormFactor::current() != FormFactor::Desktop;
            div()
                .absolute()
                .top(px(2.))
                .right(px(2.))
                .rounded(reading::INSET_CORNER)
                .bg(rgb(reading::INSET))
                .debug_selector(|| "note-block-menu".into())
                .key_context("CastleNoteHeader")
                .when(!shown, |menu| {
                    menu.opacity(0.).group_hover(BLOCK, |menu| menu.opacity(1.))
                })
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(button)
        });
    let accessible = layout.accessible;
    let pen = layout.pen;
    let mut texts = leaves.iter().enumerate().map(|(index, leaf)| {
        let flow = FlowPosition::at(&[leaf], 0, true);
        let element = leaf.render(0, flow, context, window, cx);
        let text = accessible.describe(index, element);
        if pen == Some(index) {
            pen::behind(text, cx)
        } else {
            text
        }
    });
    let content = content(
        block,
        &mut texts,
        control,
        layout.scroll,
        accessible.label.clone(),
        metrics,
    )
    .text_size(text_size)
    .line_height(line_height)
    .text_color(match block.content() {
        Content::Heading { .. } => color(TEXT),
        _ => color(TEXT_SECONDARY),
    });
    drop(texts);

    let first = shared(block);
    let mut row = content.into_any_element();
    if first == block.containers().len() {
        row = div().w_full().pt(gap).child(row).into_any_element();
    }
    for (level, container) in block.containers().iter().enumerate().rev() {
        row = match container {
            Container::Quote { .. } if metrics.compact => div()
                .w_full()
                .pl(metrics.quote_inset)
                .border_l(metrics.quote_sides - metrics.quote_inset)
                .border_color(rgb(reading::BULLET))
                .child(row),
            // The blocks of a quote are rows of their own, on one ground.
            Container::Quote { .. } => {
                let goes_on = layout.next.is_some_and(|next| shared(next) > level);
                let end = px(reading::QUOTE_PADDING);
                div()
                    .w_full()
                    .px(metrics.quote_inset)
                    .bg(rgb(reading::INSET))
                    .when(container.is_first(), |quote| {
                        quote.pt(end).rounded_t(reading::INSET_CORNER)
                    })
                    .when(!goes_on, |quote| {
                        quote.pb(end).rounded_b(reading::INSET_CORNER)
                    })
                    .child(row)
            }
            _ if is_bullet(container) => div()
                .w_full()
                .flex()
                .items_start()
                .child(reading::bullet_column(
                    metrics.bullet_indent,
                    line_height,
                    container.is_first(),
                ))
                .child(div().min_w_0().flex_1().child(row)),
            Container::Item { .. } | Container::Footnote { .. } => {
                let is_footnote = matches!(container, Container::Footnote { .. });
                div()
                    .w_full()
                    .flex()
                    .items_start()
                    .child(
                        div()
                            .min_w(metrics.marker_width)
                            .pr(metrics.marker_gap.max(px(3.)))
                            .flex_none()
                            .text_color(rgb(MUTED))
                            .figures()
                            .text_size(if metrics.compact {
                                text_size
                            } else {
                                px(if is_footnote {
                                    reading::FOOTNOTE.0
                                } else {
                                    reading::BODY.0
                                })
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
                .child(
                    div()
                        .mb(px(8.))
                        .text_size(px(UI_SIZE))
                        .line_height(px(UI_LINE))
                        .font_weight(FontWeight::MEDIUM)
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
        .child(completion_checkbox(
            ("note-checkbox", leaf_key(id, Some((level, 0)))),
            label.clone(),
            checked,
            false,
            cx.listener(move |editor, _: &bool, window, cx| {
                editor.toggle_checked(id, window, cx);
            }),
        ))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .into_any_element()
}

fn content(
    block: &Block,
    texts: &mut dyn Iterator<Item = AnyElement>,
    control: Option<gpui::Div>,
    scroll: Option<gpui::ScrollHandle>,
    label: SharedString,
    metrics: RowMetrics,
) -> gpui::Stateful<gpui::Div> {
    let number = block.id().number();
    let is_quote = matches!(block.containers().last(), Some(Container::Quote { .. }));
    let row = div()
        .id(("note-block", number))
        .debug_selector(move || format!("note-block-{number}"))
        .group(BLOCK)
        .relative()
        .w_full()
        .min_w_0();
    match block.content() {
        Content::Heading { level, .. } => row
            .role(Role::Heading)
            .aria_level(usize::from(*level))
            .aria_label(label)
            .font_weight(metrics.heading_weight)
            .when(!metrics.compact, |heading| heading.font_family(HEAD_FONT))
            .children(texts),
        Content::Code { .. } => row
            .role(Role::Code)
            .aria_label(label)
            .rounded(reading::INSET_CORNER)
            .bg(rgb(reading::INSET))
            .child(
                div()
                    .px(px(18.))
                    .py(px(14.))
                    .font_family(CODE_FONT)
                    .children(texts),
            )
            .children(control),
        Content::Table(table) => {
            let mut grid = div()
                .id(("note-grid", block.id().number()))
                .w_full()
                .overflow_x_scroll()
                .when_some(scroll, |el, scroll| el.track_scroll(&scroll));
            for (index, cells) in table.rows.iter().enumerate() {
                let gap = px(reading::CELL_GAP);
                let mut line = div()
                    .flex()
                    .gap(gap)
                    .when(index > 1, |line| line.mt(gap))
                    .min_w(px(88. * table.alignments.len() as f32));
                for column in 0..cells.cells().len().min(table.alignments.len()) {
                    let cell = div()
                        .min_w_0()
                        .flex_1()
                        .px(px(12.))
                        .map(|cell| {
                            if index == 0 {
                                cell.pt(px(3.))
                                    .pb(px(5.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(MUTED))
                            } else {
                                cell.py(px(9.)).rounded(px(3.)).bg(rgb(reading::INSET))
                            }
                        })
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
            row.role(Role::Table)
                .aria_label(label)
                .child(grid)
                .children(control)
        }
        Content::Divider => row.role(Role::Splitter).child(horizontal_rule()),
        Content::Paragraph(_) | Content::Raw { .. } => row
            .role(Role::Paragraph)
            .aria_label(label)
            .when(is_quote && !metrics.compact, |quote| {
                quote.font_weight(FontWeight::MEDIUM)
            })
            .children(texts),
    }
}
