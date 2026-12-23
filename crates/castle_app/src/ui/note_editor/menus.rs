//! Commands that keep the keyboard in the text. A query is ordinary text
//! until a choice replaces it. Escape leaves exactly what was typed.

use castle_runtime::{
    ATOM, Alignment, Atom, BlockKind, Content, MarkKind, Position, ResolvedNoteLink, Selection,
};
use gpui::{
    Anchor, AnyElement, Bounds, Context, Div, FontWeight, MouseButton, Pixels, Role, ScrollHandle,
    Window, anchored, deferred, div, point, prelude::*, px, rgb, size,
};
use gpui_kit::component::{
    Sizable,
    button::{Button, ButtonVariants},
};

use super::{FormFactor, NoteEditor, Step};
use crate::{theme::*, ui::icons::icon};

#[derive(Clone, Copy)]
enum Kind {
    Insert,
    Notes,
    Style,
    Table,
}

#[derive(Clone, Copy)]
struct Trigger {
    // Includes the slash or brackets, also after choosing "Link to note".
    from: Position,
    query: usize,
}

#[derive(Clone)]
enum Command {
    Style(BlockKind),
    Table,
    Divider,
    Image,
    Notes,
    Link(String),
    Row(bool),
    Column(bool),
    RemoveRow,
    RemoveColumn,
    Align(Alignment),
}

struct Choice {
    label: String,
    hint: String,
    command: Command,
}

impl Choice {
    fn new(label: &str, hint: &str, command: Command) -> Self {
        Self {
            label: label.into(),
            hint: hint.into(),
            command,
        }
    }
}

pub(super) struct Menu {
    kind: Kind,
    trigger: Option<Trigger>,
    choices: Vec<Choice>,
    index: usize,
    scroll: ScrollHandle,
}

fn styles(insert: bool) -> Vec<Choice> {
    use BlockKind::*;
    let mut items = vec![];
    let mut style = |label, hint, kind| items.push(Choice::new(label, hint, Command::Style(kind)));
    if !insert {
        style("Paragraph", "¶", Paragraph);
    }
    style("Heading 1", "#", Heading(1));
    style("Heading 2", "##", Heading(2));
    style("Heading 3", "###", Heading(3));
    style("Bulleted list", "–", Bullets);
    style("Numbered list", "1.", Numbers);
    style("Checklist", "[ ]", Checklist);
    style("Quote", ">", Quote);
    style("Code block", "```", Code);
    if insert {
        items.extend([
            Choice::new("Table", "", Command::Table),
            Choice::new("Divider", "–––", Command::Divider),
            Choice::new("Image", "", Command::Image),
            Choice::new("Link to note", "[[", Command::Notes),
        ]);
    }
    items
}

impl NoteEditor {
    fn caret_trigger(&self) -> Option<Trigger> {
        let selection = self.state.selection();
        selection.is_caret().then_some(Trigger {
            from: selection.head,
            query: selection.head.offset,
        })
    }

    pub(super) fn insert_menu(&mut self, cx: &mut Context<Self>) {
        if self
            .menu
            .take()
            .is_some_and(|menu| matches!(menu.kind, Kind::Insert))
        {
            cx.notify();
        } else {
            self.menu(Kind::Insert, self.caret_trigger(), cx);
        }
    }

    pub(super) fn style_menu(&mut self, cx: &mut Context<Self>) {
        self.menu(Kind::Style, None, cx);
    }

    fn note_choices(&self, query: &str) -> Vec<Choice> {
        let Some(library) = &self.host.snapshot else {
            return vec![];
        };
        let mut notes = library
            .notes
            .iter()
            .filter_map(|note| {
                let title = note.title.to_lowercase();
                let rank = if title == query {
                    0
                } else if title.starts_with(query) {
                    1
                } else if title.contains(query) {
                    2
                } else if note.source_file.to_lowercase().contains(query)
                    || note
                        .aliases
                        .iter()
                        .any(|alias| alias.to_lowercase().contains(query))
                {
                    3
                } else {
                    return None;
                };
                Some((rank, title, note))
            })
            .collect::<Vec<_>>();
        notes.sort_unstable_by(|a, b| {
            (&a.0, &a.1, &a.2.source_file).cmp(&(&b.0, &b.1, &b.2.source_file))
        });
        notes
            .into_iter()
            .filter_map(|(_, _, note)| {
                // Prefer a stable path to an ambiguous title. Check the exact
                // destination with the same resolver used when following it.
                let file = note
                    .source_file
                    .strip_suffix(".md")
                    .unwrap_or(&note.source_file);
                let target = [file, &note.id, &note.title]
                    .into_iter()
                    .find(|candidate| {
                        !candidate.contains(['[', ']', '|', '#', '\n'])
                            && matches!(
                                self.host.resolve(candidate, false),
                                Some(ResolvedNoteLink::Note { route, .. }) if route == note.route
                            )
                    })?;
                Some(Choice::new(
                    &note.title,
                    &note.source_file,
                    Command::Link(target.into()),
                ))
            })
            .take(40)
            .collect()
    }

    fn table_choices(&self) -> Vec<Choice> {
        use Command::*;
        let at = self.state.selection().head;
        let Some(index) = self.document().index_of(at.block) else {
            return vec![];
        };
        let Content::Table(table) = self.document().blocks()[index].content() else {
            return vec![];
        };
        let mut items = vec![
            Choice::new("Insert row above", "", Row(false)),
            Choice::new("Insert row below", "", Row(true)),
            Choice::new("Insert column left", "", Column(false)),
            Choice::new("Insert column right", "", Column(true)),
        ];
        for (label, alignment) in [
            ("Align left", Alignment::Left),
            ("Center", Alignment::Center),
            ("Align right", Alignment::Right),
            ("Default alignment", Alignment::Default),
        ] {
            let selected = at
                .cell
                .is_some_and(|(_, col)| table.alignments[col] == alignment);
            items.push(Choice::new(
                label,
                if selected { "✓" } else { "" },
                Align(alignment),
            ));
        }
        if table.rows.len() > 1
            && (at.cell.is_some_and(|(row, _)| row != 0)
                || table.rows[1].cells().len() <= table.alignments.len())
        {
            items.push(Choice::new("Remove row", "", RemoveRow));
        }
        if table.alignments.len() > 1 {
            items.push(Choice::new("Remove column", "", RemoveColumn));
        }
        items
    }

    fn menu(&mut self, kind: Kind, trigger: Option<Trigger>, cx: &mut Context<Self>) {
        let head = self.state.selection().head;
        let query = trigger
            .and_then(|t| self.state.text_of(head).get(t.query..head.offset))
            .unwrap_or_default()
            .trim()
            .to_lowercase();
        let choices = match kind {
            Kind::Notes => self.note_choices(&query),
            Kind::Table => self.table_choices(),
            Kind::Style => styles(false),
            Kind::Insert => styles(true)
                .into_iter()
                .filter(|item| {
                    item.label.to_lowercase().contains(&query) || item.hint.contains(&query)
                })
                .collect(),
        };
        self.menu = Some(Menu {
            kind,
            trigger,
            choices,
            index: 0,
            scroll: ScrollHandle::new(),
        });
        cx.notify();
    }

    /// Called only on committed keyboard input, never on a paste or an
    /// incoming revision. Menu matching stops at code or another object.
    pub(super) fn after_typing(&mut self, typed: &str, cx: &mut Context<Self>) {
        let active = self
            .menu
            .take()
            .and_then(|menu| Some((menu.kind, menu.trigger?)));
        self.after_edit(cx);
        // Ordinary typing needn't scan the paragraph for an old trigger.
        if active.is_none() && !typed.contains(['[', '/']) {
            return;
        }
        let head = self.state.selection().head;
        let Some(index) = self.document().index_of(head.block) else {
            return;
        };
        let Some(text) = self.document().blocks()[index].text_at(head.cell) else {
            return;
        };
        let before = &text.text[..head.offset];
        // A single commit from an input method can include both the
        // trigger and the first characters of the filter.
        let committed = head.offset.saturating_sub(typed.len());
        let trigger = |offset, len| Trigger {
            from: Position { offset, ..head },
            query: offset + len,
        };
        let (kind, trigger) = if let Some(offset) = before.rfind("[[")
            && offset + 2 > committed
            && !before[..offset].ends_with('\\')
        {
            (Kind::Notes, trigger(offset, 2))
        } else if head.cell.is_none()
            && let Some(offset) = before.rfind('/')
            && offset >= committed
            && (offset == 0 || before[..offset].ends_with(char::is_whitespace))
        {
            (Kind::Insert, trigger(offset, 1))
        } else if let Some((kind, trigger)) = active
            && head.block == trigger.from.block
            && head.cell == trigger.from.cell
        {
            (kind, trigger)
        } else {
            return;
        };
        if before
            .get(trigger.query..)
            .is_none_or(|query| query.contains(['\n', '[', ']', ATOM]))
        {
            return;
        }
        if text.marks.iter().any(|mark| {
            matches!(mark.kind, MarkKind::Code | MarkKind::Link { .. })
                && mark.range.start < head.offset
                && mark.range.end > trigger.from.offset
        }) {
            return;
        }
        self.menu(kind, Some(trigger), cx);
    }

    pub(super) fn menu_move(&mut self, step: Step, select: bool, cx: &mut Context<Self>) -> bool {
        if let Some(menu) = &mut self.menu
            && !select
            && let Step::Line { forward } = step
            && !menu.choices.is_empty()
        {
            let count = menu.choices.len();
            menu.index = (menu.index + if forward { 1 } else { count - 1 }) % count;
            menu.scroll.scroll_to_item(menu.index);
            cx.notify();
            return true;
        }
        self.menu = None;
        false
    }

    pub(super) fn accept(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(menu) = self.menu.take() else {
            return false;
        };
        let Some(item) = menu.choices.get(menu.index) else {
            return false;
        };
        let head = self.state.selection().head;
        window.focus(&self.focus, cx);
        if matches!(item.command, Command::Notes) {
            let trigger = menu
                .trigger
                .map(|from| Trigger {
                    query: head.offset,
                    ..from
                })
                .or_else(|| self.caret_trigger());
            self.menu(Kind::Notes, trigger, cx);
            return true;
        }
        let selection = menu.trigger.map(|t| Selection {
            anchor: t.from,
            head,
        });
        if matches!(item.command, Command::Image) {
            self.choose_image(selection.unwrap_or(self.state.selection()), cx);
            return true;
        }
        self.edit(cx, |state| {
            if let Some(selection) = selection {
                state.select(selection);
            }
            match &item.command {
                Command::Style(kind) if selection.is_some() => state.replace_with_block(*kind),
                Command::Style(kind) => state.set_block(*kind),
                Command::Divider => state.insert_divider(),
                Command::Table => state.insert_table(),
                Command::Link(target) => state.replace_with_atom(Atom::NoteLink {
                    target: target.clone(),
                    label: None,
                    embed: false,
                }),
                Command::Row(below) => state.insert_table_row(*below),
                Command::Column(right) => state.insert_table_column(*right),
                Command::RemoveRow => state.remove_table_row(),
                Command::RemoveColumn => state.remove_table_column(),
                Command::Align(alignment) => state.align_table_column(*alignment),
                Command::Notes | Command::Image => unreachable!(),
            }
        });
        true
    }

    pub(super) fn table_menu(
        &mut self,
        block: castle_runtime::BlockId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let at = self.state.selection().head;
        let position = if at.block == block {
            at
        } else {
            Position {
                block,
                cell: Some((0, 0)),
                offset: 0,
            }
        };
        self.state.select(Selection::caret(position));
        self.moved(cx);
        window.focus(&self.focus, cx);
        self.menu(Kind::Table, None, cx);
    }

    fn choices(
        &self,
        menu: &Menu,
        target: Bounds<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let title = match menu.kind {
            Kind::Notes => "Link to note",
            Kind::Style => "Turn into",
            Kind::Table => "Table",
            Kind::Insert => "Insert",
        };
        let metrics = FormFactor::current().metrics();
        let (room, row_height) = if Self::software_keyboard(window) {
            (keyboard_space(window, target).1, metrics.note_touch_target)
        } else {
            (
                target
                    .top()
                    .max(window.viewport_size().height - target.bottom()),
                metrics.task_relation_row,
            )
        };
        let visible = ((room - px(42.)) / row_height).floor().clamp(1., 12.);
        let mut choices = div()
            .id("note-choices")
            .overflow_y_scroll()
            .track_scroll(&menu.scroll)
            .max_h(row_height * visible);
        for (index, item) in menu.choices.iter().enumerate() {
            let active = index == menu.index;
            let name = item.label.clone();
            let row = div()
                .id(("note-choice", index))
                .rounded_sm()
                .h(row_height)
                .when(active, |row| row.bg(rgb(ACTIVE)))
                .hover(|row| row.bg(rgb(HOVER)))
                .child(
                    Button::new(("choose", index))
                        .ghost()
                        .small()
                        .compact()
                        .w_full()
                        .h_full()
                        .aria_selected(active)
                        .accessibility_label(name.clone())
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .gap_3()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .text_color(rgb(if active {
                                            ACCENT_HOVER
                                        } else {
                                            TEXT_SECONDARY
                                        }))
                                        .child(name),
                                )
                                .child(
                                    div()
                                        .max_w(px(112.))
                                        .truncate()
                                        .text_xs()
                                        .text_color(rgb(MUTED))
                                        .child(item.hint.clone()),
                                ),
                        )
                        .on_click(cx.listener(move |view, _, window, cx| {
                            if let Some(menu) = &mut view.menu {
                                menu.index = index;
                                view.accept(window, cx);
                            }
                        })),
                );
            choices = choices.child(row);
        }
        panel()
            .debug_selector(|| "note-commands".into())
            .w(px(264.))
            .p_1()
            .child(
                div()
                    .px_2()
                    .py_1()
                    .text_xs()
                    .text_color(rgb(MUTED))
                    .child(title),
            )
            .when(menu.choices.is_empty(), |el| {
                el.child(div().px_2().py_1().text_sm().child("No matches"))
            })
            .child(choices)
    }

    fn toolbar(&self, cx: &mut Context<Self>) -> gpui::Stateful<Div> {
        let mut row = panel()
            .debug_selector(|| "note-toolbar".into())
            .id("note-toolbar")
            .role(Role::Toolbar)
            .flex()
            .items_center()
            .p_1()
            .gap_1();
        if self.state.selection().head.cell.is_none() {
            row = row
                .child(
                    tool("Block style")
                        .label("Style")
                        .dropdown_caret(true)
                        .on_click(cx.listener(|view, _, window, cx| {
                            window.focus(&view.focus, cx);
                            view.menu(Kind::Style, None, cx)
                        })),
                )
                .child(div().w_px().h_4().bg(rgb(LINE)));
        }
        for (kind, label, symbol) in [
            (MarkKind::Bold, "Bold", "B"),
            (MarkKind::Italic, "Italic", "I"),
            (MarkKind::Strike, "Strikethrough", "S"),
            (MarkKind::Code, "Inline code", "<>"),
        ] {
            let on = self.state.is_on(&kind);
            let glyph = div()
                .text_sm()
                .text_color(rgb(if on { ACCENT_HOVER } else { TEXT_SECONDARY }))
                .when(kind == MarkKind::Bold, |el| {
                    el.font_weight(FontWeight::BOLD)
                })
                .when(kind == MarkKind::Italic, |el| el.italic())
                .when(kind == MarkKind::Strike, |el| el.line_through())
                .when(kind == MarkKind::Code, |el| el.font_family(CODE_FONT))
                .child(symbol);
            row = row.child(
                div().debug_selector(move || format!("note-{label}")).child(
                    tool(label)
                        .w_7()
                        .toggled(on)
                        .child(glyph)
                        .on_click(cx.listener(move |view, _, window, cx| {
                            window.focus(&view.focus, cx);
                            view.edit(cx, |state| state.toggle(kind.clone()));
                        })),
                ),
            );
        }
        row.child(
            tool("Edit link")
                .w_7()
                .child(icon("link", 15, TEXT_SECONDARY))
                .on_click(cx.listener(|view, _, window, cx| {
                    view.edit_current_link(window, cx);
                })),
        )
    }

    pub(super) fn update_anchor(&mut self, bounds: Bounds<Pixels>, cx: &mut Context<Self>) {
        let head = self.head();
        let mut target = self.geometry_of(head.position).and_then(|geometry| {
            let pos = geometry.position_for_caret(self.caret_at(head));
            let anchor = Bounds::new(pos, size(px(1.), geometry.line_height()));
            anchor.intersects(&bounds).then_some(anchor)
        });
        // Keep a wrapped selection clear of the toolbar, including when
        // the popup flips to the other side near the top of the window.
        if !self.state.selection().is_caret() && self.menu.is_none() {
            let (start, end) = self.state.range();
            if let (Some(first), Some(last)) = (self.geometry_of(start), self.geometry_of(end)) {
                let from = first.position_for_index(start.offset);
                let to = last.position_for_caret(
                    gpui_kit::base::text::editor_host::Caret::upstream(end.offset),
                );
                if bounds.contains(&from) && bounds.contains(&to) {
                    let height = (to.y + last.line_height() - from.y).max(first.line_height());
                    target = Some(Bounds::new(from, size(px(1.), height)));
                }
            }
        }
        if self.anchor != target {
            self.anchor = target;
            if self.menu.is_some() || self.form.is_some() || !self.state.selection().is_caret() {
                cx.notify();
            }
        }
    }

    pub(super) fn tools(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if let Some(form) = &self.form {
            return Some(floating(
                window,
                form.anchor,
                Placement::Form,
                self.render_form(form, cx),
            ));
        }
        if let Some(preview) = self.link_preview(window, cx) {
            return Some(preview);
        }
        if !self.focus.is_focused(window)
            || self.drag.is_some()
            || self.touch.dragging()
            || self.composing.is_some()
        {
            return None;
        }
        let target = self.anchor?;
        if let Some(menu) = &self.menu {
            return Some(floating(
                window,
                target,
                Placement::Menu,
                self.choices(menu, target, window, cx),
            ));
        }
        let selection = self.state.selection();
        if selection.is_caret() || self.dismissed == Some(selection) || self.find.open() {
            return None;
        }
        let start = self.state.range().0;
        let block = &self.document().blocks()[self.document().index_of(start.block)?];
        let end = self.state.range().1;
        if start.block == end.block
            && start.cell == end.cell
            && end.offset - start.offset == ATOM.len_utf8()
            && let Some(text) = block.text_at(start.cell)
            && text.text[start.offset..].starts_with(ATOM)
        {
            let index = text.text[..start.offset].matches(ATOM).count();
            let label = match text.atoms.get(index)? {
                Atom::Image { .. } | Atom::NoteLink { embed: true, .. } => "Edit caption",
                Atom::NoteLink { .. } => "Edit note link",
                Atom::Footnote { .. } => return None,
            };
            let button = tool(label)
                .label(label)
                .on_click(cx.listener(|view, _, window, cx| {
                    view.edit_current_link(window, cx);
                }));
            return Some(floating(
                window,
                target,
                Placement::Selection,
                panel().p_1().child(button),
            ));
        }
        if self.touch.virtual_input {
            return Some(floating(
                window,
                target,
                Placement::Selection,
                self.touch_clipboard(cx),
            ));
        }
        block.text_at(start.cell)?;
        Some(floating(
            window,
            target,
            Placement::Selection,
            self.toolbar(cx),
        ))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Placement {
    Selection,
    Menu,
    Form,
    Preview,
}

/// Pick the larger side of the edited line, excluding the keyboard and
/// its controls. The menu's row count and its anchor use the same space.
fn keyboard_space(window: &Window, target: Bounds<Pixels>) -> (bool, Pixels) {
    let visible = window.fully_visible_bounds();
    let bar = FormFactor::current().metrics().note_touch_target;
    let above = target.top() - visible.top();
    let below = visible.bottom() - bar - target.bottom();
    (above >= below, above.max(below))
}

pub(super) fn floating(
    window: &Window,
    target: Bounds<Pixels>,
    placement: Placement,
    body: impl IntoElement,
) -> AnyElement {
    let body = crate::ui::motion::popover("editor-popup-in", div().child(body));
    let gap = if window.last_input_was_touch() {
        px(12.)
    } else {
        px(6.)
    };
    let panel = if NoteEditor::software_keyboard(window) {
        // GPUI's normal popup limits include the space under the keyboard.
        let visible = window.fully_visible_bounds();
        let (above, room) = keyboard_space(window, target);
        let bar = FormFactor::current().metrics().note_touch_target;
        let bottom = visible.bottom() - bar - px(6.);
        let (corner, y, height) =
            if matches!(placement, Placement::Form | Placement::Preview) || room < bar * 2. {
                (Anchor::BottomLeft, bottom, bottom - visible.top() - px(6.))
            } else if above {
                (Anchor::BottomLeft, target.top() - gap, room - gap - px(6.))
            } else {
                (Anchor::TopLeft, target.bottom() + gap, room - gap - px(6.))
            };
        let x = if placement == Placement::Menu {
            target
                .left()
                .min(visible.right() - px(264.) - px(8.))
                .max(visible.left() + px(8.))
        } else {
            target.left()
        };
        anchored().anchor(corner).position(point(x, y)).child(
            div()
                .id("note-panel-scroll")
                .overflow_y_scroll()
                .max_h(height.max(px(1.)))
                .child(body),
        )
    } else {
        let (here, there, offset) =
            if matches!(placement, Placement::Selection | Placement::Preview) {
                (Anchor::BottomLeft, Anchor::TopLeft, -gap)
            } else {
                (Anchor::TopLeft, Anchor::BottomLeft, gap)
            };
        anchored()
            .anchor(here)
            .attach(target, there)
            .offset(point(px(0.), offset))
            .child(body)
    };
    div()
        .absolute()
        .top_0()
        .left_0()
        .child(deferred(panel.snap_to_window_with_margin(px(6.))))
        .into_any_element()
}

pub(super) fn panel() -> Div {
    div()
        .occlude()
        .cursor_default()
        .bg(rgb(RAISED))
        .text_color(rgb(TEXT_SECONDARY))
        .text_sm()
        .rounded_lg()
        .border_1()
        .border_color(rgb(LINE))
        .shadow_md()
        .on_mouse_down(MouseButton::Left, |_, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
        })
}

pub(super) fn tool(label: &'static str) -> Button {
    Button::new(label)
        .ghost()
        .small()
        .compact()
        .accessibility_label(label)
        .tooltip(label)
}
