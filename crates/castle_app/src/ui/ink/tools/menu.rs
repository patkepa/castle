//! Compact popovers shared by the edge dock and the Canvas rail.
use super::*;
use crate::{route::Route, ui::ink::Link};
use castle_runtime::{UpdateViewPreference, is_library_section};

enum Command {
    Choose(Action),
    Open(Link),
    Task,
    SaveStamp,
    RemoveStamp(String),
}

struct Item {
    id: String,
    label: String,
    command: Command,
}

impl Item {
    fn icon(&self, filled: bool) -> &'static str {
        match &self.command {
            Command::Choose(Action::Tool(tool)) => tool.icon(filled),
            Command::Choose(Action::ShapeFill(true) | Action::Edit(Edit::Fill(_))) => {
                "ink-box-solid"
            }
            Command::Choose(Action::ShapeFill(false) | Action::Edit(Edit::Outline)) => "ink-box",
            Command::Choose(Action::Panel(Panel::Pens)) => "pen",
            Command::Choose(Action::Panel(Panel::Stamps)) | Command::SaveStamp => "ink-stamp",
            Command::Choose(Action::Panel(Panel::Links(0))) if self.id == "ink-back" => {
                "arrow-left"
            }
            Command::Choose(Action::Panel(Panel::Links(0))) => "link",
            Command::Choose(
                Action::Panel(Panel::Links(1)) | Action::Edit(Edit::Link(Some(Link::Note(_)))),
            ) => "document",
            Command::Choose(
                Action::Panel(Panel::Links(2)) | Action::Edit(Edit::Link(Some(Link::Task(_)))),
            )
            | Command::Task => "task",
            Command::Choose(
                Action::Panel(Panel::Links(3)) | Action::Edit(Edit::Link(Some(Link::Person(_)))),
            ) => "person",
            Command::Choose(
                Action::Panel(Panel::Links(4)) | Action::Edit(Edit::Link(Some(Link::Canvas(_)))),
            ) => "grid-view",
            Command::Choose(Action::Edit(Edit::Link(None))) => "ink-unlink",
            Command::Choose(Action::Edit(Edit::Duplicate)) => "duplicate",
            Command::Choose(Action::Edit(Edit::Rotate)) => "redo",
            Command::Choose(Action::Edit(Edit::Resize(scale))) => {
                if *scale < 1. {
                    "minus"
                } else {
                    "plus"
                }
            }
            Command::Choose(Action::Edit(Edit::Recolor(_))) => "ink-fill",
            Command::Choose(Action::Edit(Edit::Delete)) | Command::RemoveStamp(_) => "trash",
            Command::Open(_) => "arrow-top-right",
            _ => unreachable!("unsupported drawing menu action"),
        }
    }

    fn new(id: &str, label: &str, command: Command) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            command,
        }
    }

    fn choose(id: &str, label: &str, action: Action) -> Self {
        Self::new(id, label, Command::Choose(action))
    }

    fn tool(id: &str, label: &str, tool: Tool) -> Self {
        Self::choose(id, label, Action::Tool(tool))
    }

    fn menu(id: &str, label: &str, panel: Panel) -> Self {
        Self::choose(id, label, Action::Panel(panel))
    }

    fn edit(id: &str, label: &str, edit: Edit) -> Self {
        Self::choose(id, label, Action::Edit(edit))
    }
}

impl Toolbar<'_> {
    fn entries(&self, menu: Panel, app: &CastleApp) -> Vec<Item> {
        use Shape::*;
        use Tool::{Brush as Tip, Draw, Shape as DrawShape};
        match menu {
            Panel::Pens => vec![
                Item::tool("ink-regular", "Pen", Draw(Kind::Pen)),
                Item::tool("ink-pencil", "Pencil", Tip(Brush::Pencil)),
                Item::tool("ink-fountain", "Fountain", Tip(Brush::Fountain)),
                Item::tool("ink-marker", "Marker", Tip(Brush::Marker)),
            ],
            Panel::Shapes => vec![
                Item::choose("ink-outline", "Outline", Action::ShapeFill(false)),
                Item::choose("ink-filled", "Filled", Action::ShapeFill(true)),
                Item::tool("ink-line", "Line", DrawShape(Line)),
                Item::tool("ink-rectangle", "Rectangle", DrawShape(Rectangle)),
                Item::tool("ink-ellipse", "Ellipse", DrawShape(Ellipse)),
                Item::tool("ink-triangle", "Triangle", DrawShape(Triangle)),
                Item::tool("ink-diamond", "Diamond", DrawShape(Diamond)),
                Item::menu("ink-stamps", "Stamps", Panel::Stamps),
            ],
            Panel::Stamps => {
                let mut entries = vec![
                    Item::tool("ink-check", "Check", DrawShape(Check)),
                    Item::tool("ink-star", "Star", DrawShape(Star)),
                    Item::tool("ink-cross", "Cross", DrawShape(Cross)),
                    Item::tool("ink-question", "Question", DrawShape(Question)),
                ];
                for (i, stored) in app
                    .library_state
                    .preferences()
                    .drawing_stamps
                    .iter()
                    .enumerate()
                {
                    let Some(stamp) = Mark::read_stamp(stored) else {
                        continue;
                    };
                    entries.push(Item::choose(
                        &format!("ink-stamp-{i}"),
                        &format!("Stamp {}", i + 1),
                        Action::Stamp(Rc::new(stamp)),
                    ));
                    entries.push(Item::new(
                        &format!("ink-remove-stamp-{i}"),
                        "Remove",
                        Command::RemoveStamp(stored.clone()),
                    ));
                }
                entries
            }
            Panel::More => {
                let mut entries = vec![
                    Item::menu("ink-pens", "Pens", Panel::Pens),
                    Item::tool("ink-laser", "Laser", Tool::Laser),
                    Item::tool("ink-picker", "Eyedropper", Tool::Pick),
                    Item::tool("ink-fill", "Fill", Tool::Fill),
                    Item::menu("ink-stamps", "Stamps", Panel::Stamps),
                ];
                if self.name == "note-ink" {
                    entries.push(Item::tool("ink-smart", "Text highlight", Tool::Smart));
                }
                entries
            }
            Panel::Selection => {
                let mut entries = vec![
                    Item::edit("ink-copy", "Duplicate", Edit::Duplicate),
                    Item::edit("ink-turn", "Rotate 90°", Edit::Rotate),
                    Item::edit("ink-shrink", "Smaller", Edit::Resize(0.8)),
                    Item::edit("ink-grow", "Larger", Edit::Resize(1.25)),
                    Item::edit("ink-recolor", "Recolor", Edit::Recolor(self.tools.rgb())),
                    Item::edit("ink-delete", "Delete", Edit::Delete),
                    Item::menu("ink-link", "Link to…", Panel::Links(0)),
                    Item::new("ink-task", "New task", Command::Task),
                    Item::new("ink-save-stamp", "Save stamp", Command::SaveStamp),
                ];
                let marks = &self.tools.selection.marks;
                if !marks.is_empty() && marks.iter().all(Mark::filled_shape) {
                    entries.push(Item::edit("ink-remove-fill", "Outline", Edit::Outline));
                } else if !marks.is_empty() && marks.iter().all(Mark::closed_outline) {
                    entries.push(Item::edit("ink-add-fill", "Fill shape", Edit::Fill(None)));
                }
                if let Some(link) = &self.tools.selection.link {
                    entries.insert(
                        0,
                        Item::new("ink-open", "Open link", Command::Open(link.clone())),
                    );
                    entries.push(Item::edit("ink-unlink", "Unlink", Edit::Link(None)));
                }
                entries
            }
            Panel::Links(0) => ["Notes", "Tasks", "People", "Canvases"]
                .into_iter()
                .enumerate()
                .map(|(i, name)| Item::menu(&format!("ink-links-{i}"), name, Panel::Links(i + 1)))
                .collect(),
            Panel::Links(kind) => {
                let mut items = Vec::new();
                if let Some(library) = app.library_state.snapshot() {
                    let mut add = |title: &str, link: Link| {
                        items.push(Item::edit(
                            &format!("ink-target-{}", items.len()),
                            title,
                            Edit::Link(Some(link)),
                        ))
                    };
                    match kind {
                        1 => {
                            for note in &library.notes {
                                if is_library_section(&note.section) {
                                    add(&note.title, Link::Note(note.id.clone()));
                                }
                            }
                        }
                        2 => {
                            for task in &library.tasks {
                                add(&task.title, Link::Task(task.id.clone()));
                            }
                        }
                        3 => {
                            for note in &library.notes {
                                if note.section == "people" {
                                    add(&note.title, Link::Person(note.id.clone()));
                                }
                            }
                        }
                        _ => {
                            for file in app.code_canvas_catalog().unwrap_or_default() {
                                add(
                                    &crate::ui::canvas::board_title(&file.name),
                                    Link::Canvas(file.relative_path.clone()),
                                );
                            }
                        }
                    }
                }
                items.insert(
                    0,
                    Item::menu(
                        "ink-back",
                        if items.is_empty() {
                            "No matches · Back"
                        } else {
                            "Back"
                        },
                        Panel::Links(0),
                    ),
                );
                items
            }
            _ => unreachable!(),
        }
    }

    fn entry(&self, item: &Item, width: Pixels, height: Pixels, cx: &Context<CastleApp>) -> Button {
        let selected = match &item.command {
            Command::Choose(Action::Tool(tool)) => self.tools.tool == Some(*tool),
            Command::Choose(Action::ShapeFill(filled)) => self.tools.filled == *filled,
            Command::Choose(Action::Stamp(mark)) => {
                self.tools.tool == Some(Tool::Stamp)
                    && self
                        .tools
                        .stamp
                        .as_ref()
                        .is_some_and(|stamp| stamp.same_stamp(mark))
            }
            _ => false,
        };
        let danger = matches!(
            item.command,
            Command::Choose(Action::Edit(Edit::Delete)) | Command::RemoveStamp(_)
        );
        let color = if danger {
            crate::theme::StatusTone::Danger.ink(false)
        } else {
            TEXT
        };
        let stamp = match &item.command {
            Command::Choose(Action::Stamp(mark)) => Some(mark.clone()),
            _ => None,
        };
        let icon_color = if selected || danger { color } else { QUIET };
        let label = div()
            .w(width - px(16.))
            .flex()
            .items_center()
            .gap(px(7.))
            .text_color(rgb(color))
            .text_size(px(13.5))
            .when(stamp.is_none(), |row| {
                row.child(glyph(item.icon(self.tools.filled), 15., icon_color))
            })
            .when_some(stamp, |row, mark| {
                row.child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, (), window, _| {
                            let mut view = super::super::layer::SCREEN;
                            view.zoom = 0.18;
                            mark.edited(&Edit::Recolor(TEXT), (0., 0.), 1.).paint(
                                view,
                                bounds.center(),
                                window,
                            );
                        },
                    )
                    .size(px(18.))
                    .flex_none(),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(item.label.clone()),
            )
            .when(
                matches!(item.command, Command::Choose(Action::Panel(_))) && item.id != "ink-back",
                |row| row.child(icon("chevron-right", 12, QUIET)),
            );
        let b = button(item.id.clone(), item.label.clone(), height, selected)
            .w(width)
            .child(label);
        let view = cx.weak_entity();
        match &item.command {
            Command::Choose(Action::Panel(Panel::Links(4))) => {
                let act = self.act.clone();
                activate(b, move |w, cx| {
                    let _ = view.update(cx, |app, cx| app.refresh_canvas_catalog(cx));
                    act(Action::Panel(Panel::Links(4)), w, cx);
                })
            }
            Command::Choose(action) => self.bind(b, action.clone()),
            Command::SaveStamp => {
                let marks = self.tools.selection.marks.clone();
                let act = self.act.clone();
                activate(b, move |window, cx| {
                    let Some(mark) = Mark::stencil(&marks) else {
                        return;
                    };
                    let stamp = mark.write("stamp").to_string();
                    let _ = view.update(cx, |app, cx| {
                        app.update_preference(
                            UpdateViewPreference::DrawingStamp { stamp, saved: true },
                            cx,
                        )
                    });
                    act(Action::Panel(Panel::Stamps), window, cx);
                })
            }
            Command::RemoveStamp(stamp) => {
                let stamp = stamp.clone();
                activate(b, move |_, cx| {
                    let _ = view.update(cx, |app, cx| {
                        app.update_preference(
                            UpdateViewPreference::DrawingStamp {
                                stamp: stamp.clone(),
                                saved: false,
                            },
                            cx,
                        )
                    });
                })
            }
            Command::Open(link) => {
                let link = link.clone();
                activate(b, move |window, cx| {
                    let _ = view.update(cx, |app, cx| app.follow_drawing(&link, window, cx));
                })
            }
            Command::Task => {
                let marks = self.tools.selection.marks.clone();
                activate(b, move |window, cx| {
                    let _ = view.update(cx, |app, cx| app.task_from_ink(&marks, window, cx));
                })
            }
        }
    }

    pub(super) fn menu(
        &self,
        menu: Panel,
        room: Size<Pixels>,
        app: &CastleApp,
        cx: &Context<CastleApp>,
    ) -> Div {
        let items = self.entries(menu, app);
        let height = self.action + px(4.);
        let widths = matches!(
            (menu, self.tools.tool),
            (Panel::Pens, Some(Tool::Draw(Kind::Pen) | Tool::Brush(_)))
                | (Panel::More, Some(Tool::Laser | Tool::Smart))
                | (Panel::Shapes, Some(Tool::Shape(_) | Tool::Stamp))
        );
        let reserved = if widths {
            self.action + px(16.)
        } else {
            px(0.)
        };
        let rows = (((room.height - px(8.) - reserved) / height).floor() as usize).max(2);
        let list = !widths && menu == Panel::More && rows >= items.len();
        let width = (room.width - px(8.)).clamp(px(100.), if list { px(170.) } else { px(266.) });
        let cols = if width < px(232.) || matches!(menu, Panel::Links(1..)) {
            1
        } else {
            2
        };
        let paged = items.len() > rows * cols;
        let count = (rows - usize::from(paged)) * cols;
        let pages = items.len().div_ceil(count).max(1);
        let page = self.tools.menu_page.min(pages - 1);
        let mut picker = panel().w(width + px(8.));
        for row in items[page * count..].chunks(cols).take(count / cols) {
            picker = picker.child(
                div().flex().children(
                    row.iter()
                        .map(|item| self.entry(item, width / cols as f32, height, cx)),
                ),
            );
        }
        if paged {
            picker = picker.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(self.bind(
                        button("ink-prev-tools", "Previous options", height, false).child(icon(
                            "chevron-left",
                            16,
                            QUIET,
                        )),
                        Action::MenuPage((page + pages - 1) % pages),
                    ))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(QUIET))
                            .child(format!("{} / {}", page + 1, pages)),
                    )
                    .child(self.bind(
                        button("ink-next-tools", "Next options", height, false).child(icon(
                            "chevron-right",
                            16,
                            QUIET,
                        )),
                        Action::MenuPage((page + 1) % pages),
                    )),
            );
        }
        picker.when(widths, |menu| {
            menu.child(colors::divider()).child(
                div()
                    .flex()
                    .justify_center()
                    .child(self.widths(self.action.min(width / 5.), false)),
            )
        })
    }
}

impl CastleApp {
    fn follow_drawing(&mut self, link: &Link, window: &mut Window, cx: &mut Context<Self>) {
        let Some(library) = self.library_state.snapshot() else {
            return;
        };
        match link {
            Link::Note(id)
                if library
                    .note_by_id(id)
                    .is_some_and(|n| is_library_section(&n.section)) =>
            {
                self.navigate(Route::Note(id.clone()), cx)
            }
            Link::Task(id) if library.tasks.iter().any(|t| t.id == *id) => {
                self.navigate(Route::Tasks, cx);
                if self.route == Route::Tasks {
                    self.select_task(id, window, cx);
                }
            }
            Link::Person(id)
                if library
                    .note_by_id(id)
                    .is_some_and(|n| n.section == "people") =>
            {
                self.navigate(Route::RelationshipGraph, cx);
                if self.route == Route::RelationshipGraph {
                    self.open_person_profile(id, cx);
                }
            }
            Link::Canvas(path)
                if path.ends_with(".canvas")
                    && !path.contains(['\\', '\0'])
                    && path.split('/').all(|c| !matches!(c, "" | ".." | ".")) =>
            {
                self.navigate(Route::Canvas, cx);
                if self.route == Route::Canvas {
                    self.open_canvas(path.clone(), cx);
                }
            }
            _ => self.show_context_feedback("This drawing’s link is no longer available.", cx),
        }
    }
}
