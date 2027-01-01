//! The current group stays above a virtualized list of dated sections.
use std::collections::HashMap;

use castle_runtime::{AppSnapshot, Task, TaskStatus, compare_task_order};
use chrono::{Local, NaiveDate};
use gpui::{AnyElement, Context, FontWeight, Hsla, Stateful, div, prelude::*, px, rgb, rgba};
use gpui_kit::component::{
    Selectable,
    button::{Button, ButtonCustomVariant, ButtonVariants},
};

use super::super::{
    presentation::{DateGroup, TaskGroup, task_matches},
    readable_status,
    stone::status_tone,
};
use crate::{
    theme::*,
    ui::{
        CastleApp,
        brick::{self, Place},
        icons::icon,
    },
};

/// A chip's resting fill, as in the quick entry sheet.
const TINT: u32 = 0xffffff14;
const CHIP: f32 = 44.;

pub(super) enum PhoneRow<'a> {
    /// A section's heading, with how many tasks it holds.
    Header(DateGroup, usize),
    Task(&'a Task),
    /// The Completed section's heading, which opens and closes it.
    Completed {
        count: usize,
        open: bool,
    },
}

#[derive(Clone, PartialEq, Eq)]
enum ListRow {
    Filter(TaskStatus),
    Empty,
    Section(DateGroup, usize),
    Task(String, DateGroup),
    Completed(usize, bool),
}

#[derive(PartialEq, Eq)]
struct ListKey {
    snapshot: u64,
    today: NaiveDate,
    group: TaskGroup,
    filter: Option<TaskStatus>,
    query: String,
    lingering: HashMap<String, DateGroup>,
    hide_completed: bool,
    completed_open: bool,
    saved_groups: std::collections::BTreeMap<String, Vec<String>>,
}

struct RowModel {
    key: ListKey,
    rows: Vec<ListRow>,
    groups: Vec<(TaskGroup, usize)>,
    open: usize,
}

pub(in crate::ui::tasks) struct PhoneList {
    pub(super) state: gpui::ListState,
    /// The list's rubber band past its ends.
    stretch: crate::ui::elastic::Elastic,
    badge: std::cell::Cell<Option<(u64, NaiveDate, usize)>>,
    model: std::cell::RefCell<Option<std::rc::Rc<RowModel>>>,
}

impl Default for PhoneList {
    fn default() -> Self {
        Self {
            state: gpui::ListState::new(0, gpui::ListAlignment::Top, px(180.)),
            stretch: Default::default(),
            badge: Default::default(),
            model: Default::default(),
        }
    }
}

impl PhoneList {
    pub(in crate::ui::tasks) fn to_top(&self) {
        self.state.scroll_to(Default::default());
    }

    fn install(&self, model: RowModel) -> std::rc::Rc<RowModel> {
        let model = std::rc::Rc::new(model);
        let mut cached = self.model.borrow_mut();
        let top = self.state.logical_scroll_top();
        let anchor = cached.as_ref().and_then(|old| {
            if old.key.group != model.key.group
                || old.key.query != model.key.query
                || old.key.filter != model.key.filter
            {
                return None;
            }
            // If completion moves the top row, keep the next surviving neighbor at the top.
            surviving_anchor(old.rows.get(top.item_ix..)?, &model.rows)
        });
        self.state.reset(model.rows.len());
        if let Some(item_ix) = anchor {
            self.state.scroll_to(gpui::ListOffset { item_ix, ..top });
        }
        *cached = Some(model.clone());
        model
    }
}

fn surviving_anchor(previous: &[ListRow], current: &[ListRow]) -> Option<usize> {
    let positions: HashMap<_, _> = current
        .iter()
        .enumerate()
        .filter_map(|(index, row)| match row {
            ListRow::Task(id, group) => Some((id, (index, group))),
            _ => None,
        })
        .collect();
    previous.iter().find_map(|row| match row {
        ListRow::Task(id, group) => positions
            .get(id)
            .filter(|(_, now)| *now == group)
            .map(|(index, _)| *index),
        ListRow::Section(group, _) => current
            .iter()
            .position(|row| matches!(row,ListRow::Section(now,_) if now == group)),
        ListRow::Completed(..) => current
            .iter()
            .position(|row| matches!(row, ListRow::Completed(..))),
        row => current.iter().position(|new| new == row),
    })
}

/// The section `task` shows in: where it was a moment ago while it lingers
/// after being completed, otherwise where its date and status put it.
fn section(task: &Task, today: NaiveDate, lingering: &HashMap<String, DateGroup>) -> DateGroup {
    lingering
        .get(&task.id)
        .copied()
        .unwrap_or_else(|| DateGroup::for_task(task, today))
}

/// Splits `tasks`, already in their saved order, into sections. Completed
/// tasks show only while `completed_open`, and their heading only while
/// `show_completed`.
pub(super) fn phone_rows<'a>(
    mut tasks: Vec<&'a Task>,
    today: NaiveDate,
    lingering: &HashMap<String, DateGroup>,
    show_completed: bool,
    completed_open: bool,
) -> Vec<PhoneRow<'a>> {
    // Within a section, tasks waiting on unfinished blockers follow those ready.
    tasks.sort_by_key(|task| (section(task, today, lingering), task.waiting));
    let mut rows = Vec::new();
    let mut start = 0;
    while start < tasks.len() {
        let group = section(tasks[start], today, lingering);
        let end = tasks[start..]
            .iter()
            .position(|task| section(task, today, lingering) != group)
            .map_or(tasks.len(), |offset| start + offset);
        let count = end - start;
        if group == DateGroup::Completed {
            if show_completed {
                rows.push(PhoneRow::Completed {
                    count,
                    open: completed_open,
                });
                if completed_open {
                    rows.extend(tasks[start..end].iter().map(|task| PhoneRow::Task(task)));
                }
            }
        } else {
            rows.push(PhoneRow::Header(group, count));
            rows.extend(tasks[start..end].iter().map(|task| PhoneRow::Task(task)));
        }
        start = end;
    }
    rows
}

/// What a list says when it has nothing left to do.
fn empty_message(group: &TaskGroup, query: &str) -> (String, &'static str) {
    if !query.is_empty() {
        return (format!("No tasks match “{query}”"), "Try another word.");
    }
    let title = group.empty_title();
    (title, "Tap + to add a task.")
}

impl CastleApp {
    /// The tasks the phone list shows: those in the chosen list and status,
    /// matching the search, and any that linger after being completed.
    pub(super) fn phone_visible_tasks<'a>(
        &self,
        library: &'a AppSnapshot,
        today: NaiveDate,
        cx: &gpui::App,
    ) -> Vec<&'a Task> {
        let query = self.task_search_input.read(cx).text().trim().to_lowercase();
        let mut visible = library
            .tasks
            .iter()
            .filter(|task| {
                let listed = self.tasks.lingering.contains_key(&task.id)
                    || (self.tasks.group.matches(task, today)
                        && self.tasks.filter.is_none_or(|status| status == task.status));
                listed && task_matches(task, None, &query)
            })
            .collect::<Vec<_>>();
        visible.sort_by(|left, right| compare_task_order(left, right));
        visible
    }

    /// The Todo tab's badge: tasks late or due today, none without a library.
    pub(in crate::ui) fn phone_todo_badge(&self) -> usize {
        self.library_state.snapshot().map_or(0, |library| {
            let today = Local::now().date_naive();
            let cache = &self.tasks.phone_list.badge;
            if let Some((revision, date, count)) = cache.get()
                && revision == library.sequence()
                && date == today
            {
                return count;
            }
            let count = super::super::presentation::due_count(&library.tasks, today);
            cache.set(Some((library.sequence(), today, count)));
            count
        })
    }

    pub(super) fn render_phone_task_list(
        &self,
        library: &AppSnapshot,
        cx: &mut Context<Self>,
    ) -> Stateful<gpui::Div> {
        let today = Local::now().date_naive();
        let key = ListKey {
            snapshot: library.sequence(),
            today,
            group: self.tasks.group.clone(),
            filter: self.tasks.filter,
            query: self.task_search_input.read(cx).text().trim().to_owned(),
            lingering: self.tasks.lingering.clone(),
            hide_completed: self.tasks.hide_completed,
            completed_open: self.tasks.completed_open,
            saved_groups: self.library_state.preferences().task_groups.clone(),
        };
        let list = &self.tasks.phone_list;
        let cached = list
            .model
            .borrow()
            .as_ref()
            .filter(|model| model.key == key)
            .cloned();
        let model = cached.unwrap_or_else(|| {
            let visible = self.phone_visible_tasks(library, today, cx);
            let open = visible
                .iter()
                .filter(|task| !task.status.is_closed() && !key.lingering.contains_key(&task.id))
                .count();
            let only_done = key.filter == Some(TaskStatus::Done);
            let tasks = phone_rows(
                visible,
                today,
                &key.lingering,
                !key.hide_completed || only_done,
                key.completed_open || only_done,
            );
            let mut rows = Vec::new();
            rows.extend(key.filter.map(ListRow::Filter));
            if !tasks.iter().any(|row| matches!(row, PhoneRow::Header(..))) {
                rows.push(ListRow::Empty);
            }
            rows.extend(tasks.into_iter().map(|row| match row {
                PhoneRow::Header(group, count) => ListRow::Section(group, count),
                PhoneRow::Task(task) => {
                    ListRow::Task(task.id.clone(), section(task, today, &key.lingering))
                }
                PhoneRow::Completed { count, open } => ListRow::Completed(count, open),
            }));
            let groups = [
                TaskGroup::Today,
                TaskGroup::Upcoming,
                TaskGroup::Inbox,
                TaskGroup::All,
            ]
            .into_iter()
            .chain(self.task_group_names().into_iter().map(TaskGroup::Custom))
            .map(|group| {
                let count = library
                    .tasks
                    .iter()
                    .filter(|task| !task.status.is_closed() && group.matches(task, today))
                    .count();
                (group, count)
            })
            .collect();
            list.install(RowModel {
                key,
                rows,
                open,
                groups,
            })
        });
        if let Some(fresh) = self
            .tasks
            .fresh
            .as_ref()
            .filter(|fresh| !fresh.scrolled.get())
            && let Some(index) = model
                .rows
                .iter()
                .position(|row| matches!(row, ListRow::Task(id, _) if *id == fresh.id))
        {
            // A fresh snapshot can have unmeasured rows before the new task.
            list.state.scroll_to(gpui::ListOffset {
                item_ix: index,
                offset_in_item: px(0.),
            });
            fresh.scrolled.set(true);
        }
        let library = self
            .library_state
            .snapshot()
            .expect("task list has a library")
            .clone();
        let heading = self.phone_task_heading(today, model.open, &model.groups, cx);
        let page = div()
            .id("phone-task-list")
            .min_h_0()
            .flex_1()
            .flex()
            .flex_col()
            .child(heading);
        // A virtual row knows only its content height. Use the remaining page
        // height when there are no task rows, keeping the filter and Completed
        // controls accessible. Short landscape windows can still scroll.
        let body = &model.rows[usize::from(model.key.filter.is_some())..];
        if matches!(
            body,
            [ListRow::Empty] | [ListRow::Empty, ListRow::Completed(_, false)]
        ) {
            return page
                .when_some(model.key.filter, |page, status| {
                    page.child(self.phone_status_filter_chip(status, cx))
                })
                .child(
                    div()
                        .id("phone-task-empty-space")
                        .debug_selector(|| "phone-task-empty-space".into())
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .overflow_y_scroll()
                        .child(div().flex_1())
                        .child(self.phone_task_empty(&model.key.query))
                        .child(div().flex_1()),
                )
                .map(|page| match body.last() {
                    Some(ListRow::Completed(count, false)) => {
                        page.child(self.phone_completed_heading(*count, false, cx))
                    }
                    _ => page,
                });
        }
        let items = gpui::list(
            list.state.clone(),
            cx.processor(move |this, index: usize, _, cx| match &model.rows[index] {
                ListRow::Filter(status) => this
                    .phone_status_filter_chip(*status, cx)
                    .into_any_element(),
                ListRow::Empty => this.phone_task_empty(&model.key.query).into_any_element(),
                ListRow::Section(group, count) => section_heading(*group, *count),
                ListRow::Task(id, _) => this.phone_task_row(
                    &library.tasks[library
                        .task_index_by_id(id)
                        .expect("task belongs to this snapshot")],
                    today,
                    cx,
                ),
                ListRow::Completed(count, open) => this.phone_completed_heading(*count, *open, cx),
            }),
        );
        page.child(crate::ui::elastic::elastic(
            items.flex_1().min_h_0().w_full(),
            &list.state,
            &list.stretch,
        ))
    }

    fn phone_task_heading(
        &self,
        today: NaiveDate,
        open: usize,
        groups: &[(TaskGroup, usize)],
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        use gpui_kit::component::menu::DropdownMenu;
        let group = self.tasks.group.clone();
        let name = group.label().to_owned();
        let place = Place::Choice(format!("todo-group-{name}").into());
        let inks = self.brick.inks(&place);
        let dropdown = self.dropdown();
        let groups = groups.to_vec();
        let app = cx.weak_entity();
        let button = Button::new("phone-task-group")
            .custom(ButtonCustomVariant::new(cx))
            .accessibility_label(format!("{name}, {open} to do. Choose list"))
            .h(px(48.))
            .w_full()
            .rounded(brick::CORNER)
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .font_family(HEAD_FONT)
                    .text_size(px(19.))
                    .text_color(rgb(inks.title))
                    .child(name),
            )
            .child(
                div()
                    .figures()
                    .text_color(rgb(inks.body))
                    .child(open.to_string()),
            )
            .child(icon("chevron-down", 16, inks.body))
            .dropdown_menu_with_anchor(gpui::Anchor::TopLeft, move |menu, window, _| {
                let mut menu = dropdown.menu(menu, window);
                for (choice, count) in &groups {
                    let app = app.clone();
                    let choice = choice.clone();
                    menu = menu.item(
                        dropdown
                            .counted(choice.label(), *count)
                            .checked(group.same_filter(&choice))
                            .on_click(move |_, _, cx| {
                                let _ = app.update(cx, |this, cx| {
                                    this.select_task_group(choice.clone(), cx)
                                });
                            }),
                    );
                }
                menu
            });
        div()
            .flex()
            .flex_none()
            .gap(px(brick::GAP))
            .h(px(48.))
            .mb(px(brick::GAP))
            .child(
                self.brick
                    .slab_of(self.brick.stone(Some(place)))
                    .w(gpui::relative(0.45))
                    .child(button),
            )
            .child(
                self.brick
                    .slab()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .truncate()
                            .text_color(rgb(QUIET))
                            .child(today.format("%A, %-d %B").to_string()),
                    ),
            )
    }

    /// Shows the status the list is narrowed to, and clears it when tapped.
    fn phone_status_filter_chip(&self, status: TaskStatus, cx: &mut Context<Self>) -> gpui::Div {
        div().flex_none().px_4().pb_2().flex().child(
            list_chip("phone-task-status-filter", true, cx)
                .accessibility_label(format!(
                    "Showing only {}. Show every status",
                    readable_status(status)
                ))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .text_color(rgb(status_tone(status).ink(false)))
                        .child(format!("Status: {}", readable_status(status)))
                        .child(icon("small-cross", 16, TEXT)),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.tasks.filter = None;
                    cx.notify();
                })),
        )
    }

    fn phone_task_empty(&self, query: &str) -> gpui::Div {
        let (title, hint) = empty_message(&self.tasks.group, query);
        div()
            .debug_selector(|| "phone-task-empty".into())
            .flex_none()
            .w_full()
            .py_6()
            .px_8()
            .text_center()
            .flex()
            .flex_col()
            .items_center()
            .gap_2()
            .child(icon("tick-circle", 40, MUTED))
            .child(
                div()
                    .w_full()
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(TEXT_SECONDARY))
                    .child(title),
            )
            .when(self.client.is_some(), |empty| {
                empty.child(div().text_sm().text_color(rgb(MUTED)).child(hint))
            })
    }

    fn phone_completed_heading(
        &self,
        count: usize,
        open: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .id("phone-task-completed")
            .flex_none()
            .h(px(48.))
            .mt_2()
            .px_4()
            .flex()
            .items_center()
            .gap_2()
            .cursor_pointer()
            .active(|row| row.bg(rgb(HOVER)))
            .on_click(cx.listener(|this, _, _, cx| {
                this.tasks.completed_open = !this.tasks.completed_open;
                cx.notify();
            }))
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(SUCCESS))
                    .child("Completed"),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(MUTED))
                    .child(count.to_string()),
            )
            .child(div().flex_1())
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(ACCENT_HOVER))
                    .child(if open { "Hide" } else { "Show" }),
            )
            .into_any_element()
    }
}

fn section_heading(group: DateGroup, count: usize) -> AnyElement {
    div()
        .flex_none()
        .px_4()
        .pt_4()
        .pb_1()
        .flex()
        .items_center()
        .gap_2()
        .text_sm()
        .font_weight(FontWeight::SEMIBOLD)
        .child(div().text_color(rgb(group.ink())).child(group.label()))
        .child(div().text_color(rgb(MUTED)).child(count.to_string()))
        .into_any_element()
}

pub(super) fn list_chip(
    id: impl Into<gpui::ElementId>,
    selected: bool,
    cx: &mut gpui::App,
) -> Button {
    // The Kit draws a custom fill faintly, and a selected button in its
    // full "active" color, which is how the chosen list stands out.
    let pressed: Hsla = if selected {
        rgb(BUTTON).into()
    } else {
        rgba(0xffffff24).into()
    };
    Button::new(id)
        .custom(
            ButtonCustomVariant::new(cx)
                .color(rgba(TINT).into())
                .foreground(rgb(if selected { TEXT } else { TEXT_SECONDARY }).into())
                .hover(rgba(TINT).into())
                .active(pressed),
        )
        .selected(selected)
        .h(px(CHIP))
        .px_3()
        .rounded(brick::CORNER)
        .flex_none()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(id: &str, date: &str, status: TaskStatus) -> Task {
        Task {
            id: id.into(),
            note_id: format!("tasks/{id}"),
            route: format!("/note/tasks/{id}"),
            title: id.into(),
            description: String::new(),
            status,
            target_date: date.into(),
            target_time: String::new(),
            estimate_minutes: 0,
            created_at: String::new(),
            completed_at: String::new(),
            sort_order: 0.,
            modified_at: String::new(),
            tags: Vec::new(),
            people: Vec::new(),
            subtasks: Vec::new(),
            ..Default::default()
        }
    }

    #[gpui::test]
    #[ignore = "release-mode phone task scrolling timing probe"]
    fn phone_scroll_draw_times(cx: &mut gpui::TestAppContext) {
        use castle_app::SessionLauncher;
        use castle_runtime::{LibrarySession, LibrarySessionOptions, RuntimeEvent};
        use std::{
            fs,
            path::Path,
            time::{Duration, Instant},
        };
        let directory = tempfile::tempdir().unwrap();
        let library = directory.path().join("library");
        let cache = directory.path().join("cache");
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        fs::create_dir_all(library.join("tasks")).unwrap();
        for index in 0..1000 {
            let text = format!(
                "---\ntype: task\nschema_version: 1\nid: task_{index}\ntitle: Follow up on item {index}\nstatus: todo\nsort_order: {index}\n---\n\n# Follow up\n"
            );
            fs::write(library.join(format!("tasks/{index}.md")), text).unwrap();
        }
        let (session, events) = LibrarySession::spawn(LibrarySessionOptions::new(
            crate::ui::import_test_project(&library),
            &repo,
            &cache,
        ));
        let ready = loop {
            let event = events.recv_timeout(Duration::from_secs(60)).unwrap();
            if let RuntimeEvent::LibraryReady { snapshot, .. } = &event {
                assert_eq!(snapshot.tasks.len(), 1000);
                break event;
            }
        };
        cx.update(crate::theme::init_kit);
        let (_, cx) = cx.add_window_view(|window, cx| {
            let app = cx.new(|cx| {
                let mut app = CastleApp::with_layout(
                    SessionLauncher::new(repo, &cache),
                    Ok(vec![]),
                    Ok(None),
                    crate::ui::form_factor::FormFactor::Phone,
                    cx,
                );
                app.library_chooser_visible = false;
                app.library_state.activate(session.epoch());
                app.library_state.apply(ready);
                app.tasks.group = TaskGroup::All;
                app
            });
            gpui_kit::base::Root::new(app, window, cx)
        });
        cx.update(|window, cx| {
            window.resize(gpui::size(px(390.), px(844.)));
            window.refresh();
            window.draw(cx).clear(cx);
        });
        let mut times = Vec::new();
        for i in 0..110 {
            let start = Instant::now();
            cx.simulate_event(gpui::ScrollEvent {
                position: gpui::point(px(180.), px(440.)),
                delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-60.))),
                ..Default::default()
            });
            cx.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            });
            if i >= 10 {
                times.push(start.elapsed().as_micros());
            }
        }
        times.sort_unstable();
        println!("TASK_BENCH p95={} max={} us", times[94], times[99]);
    }

    #[test]
    fn completion_anchors_the_next_task_in_the_original_section() {
        let task = |id: &str, group| ListRow::Task(id.into(), group);
        let before = [
            task("first", DateGroup::Today),
            task("second", DateGroup::Today),
        ];
        let after = [
            ListRow::Section(DateGroup::Today, 1),
            task("second", DateGroup::Today),
            ListRow::Completed(1, true),
            task("first", DateGroup::Completed),
        ];
        assert_eq!(surviving_anchor(&before, &after), Some(1));
    }

    fn shape(rows: &[PhoneRow<'_>]) -> Vec<String> {
        rows.iter()
            .map(|row| match row {
                PhoneRow::Header(group, count) => format!("{} {count}", group.label()),
                PhoneRow::Task(task) => task.id.clone(),
                PhoneRow::Completed { count, open } => format!("Completed {count} {open}"),
            })
            .collect()
    }

    #[test]
    fn completed_tasks_fold_into_one_row_until_opened() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 5).unwrap();
        let late = task("late", "2026-12-04", TaskStatus::Todo);
        let due = task("due", "2026-12-05", TaskStatus::InProgress);
        let done = task("done", "2026-12-05", TaskStatus::Done);
        let tasks = vec![&done, &due, &late];
        let none = HashMap::new();
        assert_eq!(
            shape(&phone_rows(tasks.clone(), today, &none, true, false)),
            [
                "Overdue 1",
                "late",
                "Due today 1",
                "due",
                "Completed 1 false"
            ]
        );
        assert_eq!(
            shape(&phone_rows(tasks.clone(), today, &none, true, true)),
            [
                "Overdue 1",
                "late",
                "Due today 1",
                "due",
                "Completed 1 true",
                "done"
            ]
        );
        assert_eq!(
            shape(&phone_rows(tasks, today, &none, false, true)),
            ["Overdue 1", "late", "Due today 1", "due"]
        );
    }

    #[test]
    fn a_task_just_completed_stays_in_its_section() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 5).unwrap();
        let first = task("first", "2026-12-05", TaskStatus::Done);
        let second = task("second", "2026-12-05", TaskStatus::Todo);
        let lingering = HashMap::from([("first".to_owned(), DateGroup::Today)]);
        assert_eq!(
            shape(&phone_rows(
                vec![&first, &second],
                today,
                &lingering,
                true,
                false
            )),
            ["Due today 2", "first", "second"]
        );
    }

    #[test]
    fn empty_lists_say_why() {
        assert_eq!(empty_message(&TaskGroup::Today, "").0, "Nothing due today");
        assert_eq!(
            empty_message(&TaskGroup::Custom("Home".into()), "").0,
            "Nothing to do in Home"
        );
        assert_eq!(
            empty_message(&TaskGroup::All, "milk").0,
            "No tasks match “milk”"
        );
    }
}
