//! Library and note paths. Each menu browses the level of its button.

use std::{f32::consts::PI, time::Duration};

use castle_runtime::{AppSnapshot, locale_compare};
use gpui::{
    AnimationExt, AnimationPhase, ClickEvent, Context, DismissEvent, Entity, FocusHandle,
    Focusable, FontWeight, MouseButton, Role, ScrollHandle, SpringAnimation, Subscription, Task,
    Transformation, Window, div, prelude::*, px, radians, rgb,
};
use gpui_kit::{
    base::Popup,
    component::{
        Icon, Selectable, Side,
        menu::{PopupMenu, PopupMenuItem},
    },
};

use super::{
    CastleApp,
    controls::toolbar_button,
    icons::icon,
    library::{note_directory, title_case},
    motion, notes,
};
use crate::{route::Route, theme::*};

pub(super) struct BreadcrumbMenu {
    level: usize,
    popup: Entity<PopupMenu>,
    return_focus: FocusHandle,
    _dismissed: Subscription,
    _blur: Subscription,
    hover: Option<(usize, Task<()>)>,
}

#[derive(Clone)]
struct Crumb {
    label: String,
    route: Route,
}

impl Crumb {
    fn new(label: impl Into<String>, route: Route) -> Self {
        Self {
            label: label.into(),
            route,
        }
    }
}

fn path(library: &AppSnapshot, route: &Route) -> Vec<Crumb> {
    if let Route::Note(id) = route {
        let Some(note) = notes::reader_note(library, id) else {
            return Vec::new();
        };
        let parent = Route::browse(&note.section, note_directory(note));
        let mut path = path(library, &parent);
        path.push(Crumb::new(&note.title, route.clone()));
        return path;
    }
    let Route::Library {
        section: Some(section),
        directory,
    } = route
    else {
        return vec![Crumb::new(route.label(), route.clone())];
    };
    let label = library
        .section(section)
        .map_or_else(|| title_case(section), |s| s.label.clone());
    let mut path = vec![
        Crumb::new("Library", Route::library_root()),
        Crumb::new(label, Route::browse(section, Vec::new())),
    ];
    for (index, name) in directory.iter().enumerate() {
        path.push(Crumb::new(
            title_case(name),
            Route::browse(section, directory[..=index].to_vec()),
        ));
    }
    path
}

/// Read the directory index only when a menu opens. A filter on the page
/// doesn't hide destinations at this or any other level.
fn siblings(library: &AppSnapshot, path: &[Crumb], level: usize) -> (String, Vec<Crumb>) {
    let parent = &path[level.saturating_sub(1)];
    let Route::Library {
        section: Some(section),
        directory,
    } = &parent.route
    else {
        let mut sections = library
            .sections
            .iter()
            .map(|section| Crumb::new(&section.label, Route::browse(&section.id, Vec::new())))
            .collect::<Vec<_>>();
        sections.sort_by(|a, b| locale_compare(&a.label, &b.label));
        return ("Collections".into(), sections);
    };

    let mut entries = Vec::new();
    let heading = if path[level].route.is_note() {
        format!("Notes in {}", parent.label)
    } else {
        for index in library.folders_in_directory(section, directory) {
            let folder = &library.folders[index].directory;
            entries.push(Crumb::new(
                title_case(&folder[directory.len()]),
                Route::browse(section, folder.clone()),
            ));
        }
        entries.sort_by(|a, b| locale_compare(&a.label, &b.label));
        format!("In {}", parent.label)
    };
    let first_note = entries.len();
    for index in library.notes_in_directory(section, directory) {
        let note = &library.notes[index];
        entries.push(Crumb::new(&note.title, Route::Note(note.id.clone())));
    }
    // Built-in Markdown help is available before it has a file in Notes.
    let here = &path[level];
    if let Route::Note(id) = &here.route
        && library.note_by_id(id).is_none()
    {
        entries.push(here.clone());
    }
    entries[first_note..].sort_by(|a, b| locale_compare(&a.label, &b.label));
    (heading, entries)
}

impl CastleApp {
    pub(super) fn render_breadcrumb(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let row = div()
            .id("breadcrumbs")
            .role(Role::Navigation)
            .aria_label("Breadcrumbs")
            .min_w_0()
            .overflow_hidden()
            .whitespace_nowrap()
            .flex()
            .items_center()
            .gap(px(2.))
            .text_sm()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rgb(TEXT));
        let Some(library) = self.library_state.snapshot() else {
            return row;
        };
        if !self.route.is_note() && !self.route.is_library() {
            return row.child(self.route.label());
        }
        let path = path(library, &self.route);
        // Record sources have a direct link to the app that owns them.
        if let [app, note] = path.as_slice()
            && !app.route.is_library()
        {
            let parent = app.route.clone();
            return row
                .child(
                    toolbar_button("breadcrumb-app")
                        .label(app.label.clone())
                        .text_color(rgb(MUTED))
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.navigate(parent.clone(), cx)),
                        ),
                )
                .child(icon("chevron-right", 10, MUTED))
                .child(div().truncate().child(note.label.clone()));
        }

        // Reveal the tail on navigation and resize. Leave manual scrolling
        // alone while the user is browsing a long path.
        let key = format!(
            "breadcrumb-scroll-{:?}-{}",
            self.route,
            self.page_width(window)
        );
        let scroll = window.use_keyed_state(key, cx, |_, _| {
            let scroll = ScrollHandle::new();
            scroll.scroll_to_item(path.len().saturating_sub(1));
            scroll
        });
        row.overflow_x_scroll()
            .track_scroll(scroll.read(cx))
            .children(
                path.into_iter()
                    .enumerate()
                    .map(|(level, crumb)| self.breadcrumb_button(level, crumb, cx)),
            )
    }

    fn breadcrumb_button(&self, level: usize, crumb: Crumb, cx: &mut Context<Self>) -> Popup {
        let menu = self
            .breadcrumb_menu
            .as_ref()
            .filter(|menu| menu.level == level);
        let open = menu.is_some();
        let current = crumb.route == self.route;
        // Keep enough of long names visible to tell adjacent levels apart.
        let min_width = match (current, crumb.label.chars().count()) {
            (true, 9..) => 128.,
            (false, 9..) => 84.,
            _ => 60.,
        };
        let button = toolbar_button(("breadcrumb", level))
            .debug_selector(move || format!("breadcrumb-{level}"))
            .px(px(6.))
            .flex_grow(1.)
            .min_w_0()
            .flex_shrink(1.)
            .rounded(px(6.))
            .label(crumb.label.clone())
            .accessibility_label(format!("Browse {}", crumb.label))
            .aria_expanded(open)
            .open(open)
            .text_color(rgb(if open {
                ACCENT_HOVER
            } else if current {
                TEXT
            } else {
                MUTED
            }))
            .when(open, |button| button.bg(rgb(ACTIVE)))
            .when(self.breadcrumb_menu.is_none(), |button| {
                if current {
                    button.tooltip(crumb.label)
                } else {
                    button.tooltip(format!("Shift-click to open {}", crumb.label))
                }
            })
            .child(caret(current, open))
            // Like Kit's dropdowns, open on press. The menu handles an
            // outside press on its own trigger by dismissing itself.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| {
                    if !event.modifiers.shift && !open {
                        this.open_breadcrumb(level, window, cx);
                    }
                }),
            )
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                if event.modifiers().shift {
                    this.navigate(crumb.route.clone(), cx);
                } else if !matches!(event, ClickEvent::Mouse(_)) {
                    this.open_breadcrumb(level, window, cx);
                }
            }));
        Popup::new(("breadcrumb-popup", level), button)
            .flex()
            .min_w(px(min_width))
            .max_w(px(if current { 360. } else { 162. }))
            .offset(px(6.))
            .on_hover(cx.listener(move |this, hovered, window, cx| {
                this.hover_breadcrumb(level, *hovered, window, cx)
            }))
            .when_some(menu, |popup, menu| {
                popup.content(motion::popover(
                    "breadcrumb-in",
                    div().child(menu.popup.clone()),
                ))
            })
    }

    fn hover_breadcrumb(
        &mut self,
        level: usize,
        hovered: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(menu) = &mut self.breadcrumb_menu else {
            return;
        };
        if !hovered {
            if menu
                .hover
                .as_ref()
                .is_some_and(|(target, _)| *target == level)
            {
                menu.hover = None;
            }
        } else if level != menu.level {
            // Allow diagonal travel from the trigger into its dropdown.
            let delay = cx.background_executor().timer(Duration::from_millis(130));
            menu.hover = Some((
                level,
                cx.spawn_in(window, async move |this, cx| {
                    delay.await;
                    let _ = this.update_in(cx, |this, window, cx| {
                        this.open_breadcrumb(level, window, cx)
                    });
                }),
            ));
        }
    }

    fn open_breadcrumb(&mut self, level: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(library) = self.library_state.snapshot() else {
            return;
        };
        let path = path(library, &self.route);
        let Some(crumb) = path.get(level) else { return };
        let (heading, entries) = siblings(library, &path, level);
        // The root and the collection both show the collection list.
        let active = path.get(level.max(1));
        let return_focus = self
            .breadcrumb_menu
            .as_ref()
            .map(|menu| menu.return_focus.clone())
            .or_else(|| window.focused(cx))
            .unwrap_or_else(|| self.shell_focus.clone());
        let app = cx.weak_entity();
        let item = |label: String, route: Route, glyph: &'static str, checked: bool| {
            let app = app.clone();
            PopupMenuItem::new(label)
                .icon(Icon::default().path(glyph).text_color(rgb(if checked {
                    ACCENT_HOVER
                } else {
                    MUTED
                })))
                .checked(checked)
                .on_click(move |_, window, cx| {
                    let _ = app.update(cx, |this, cx| {
                        if this.route != route {
                            this.focus_shell(window, cx);
                            this.navigate(route.clone(), cx);
                        }
                    });
                })
        };
        let popup = PopupMenu::build(window, cx, |menu, _, _| {
            let mut menu = menu
                .action_context(return_focus.clone())
                .accessibility_label(heading.clone())
                .accessibility_id("breadcrumb-menu")
                .check_side(Side::Right)
                .scrollable(true)
                .min_w(px(224.))
                .max_w(px(360.));
            if crumb.route != self.route {
                menu = menu
                    .item(item(
                        format!("Open {}", crumb.label),
                        crumb.route.clone(),
                        "16/arrow-top-right",
                        false,
                    ))
                    .separator();
            }
            menu = menu.label(heading);
            for entry in entries {
                let checked = active.is_some_and(|here| here.route == entry.route);
                let glyph = if entry.route.is_note() {
                    "16/document"
                } else if checked {
                    "16/folder-open"
                } else {
                    "16/folder-close"
                };
                menu = menu.item(item(entry.label, entry.route, glyph, checked));
            }
            menu
        });
        let focus = popup.focus_handle(cx);
        let dismissed = cx.subscribe(&popup, |this, _, _: &DismissEvent, cx| {
            this.breadcrumb_menu = None;
            cx.notify();
        });
        let blur = cx.on_blur(&focus, window, |this, _, cx| {
            this.breadcrumb_menu = None;
            cx.notify();
        });
        self.breadcrumb_menu = Some(BreadcrumbMenu {
            level,
            popup,
            return_focus,
            _dismissed: dismissed,
            _blur: blur,
            hover: None,
        });
        focus.focus(window, cx);
        cx.notify();
    }
}

fn caret(current: bool, open: bool) -> impl IntoElement {
    let (name, turn) = if current {
        ("chevron-down", PI)
    } else {
        ("chevron-right", PI / 2.)
    };
    icon(name, 10, MUTED).with_spring(
        "breadcrumb-caret",
        SpringAnimation::new(motion::POPOVER).to(open),
        move |glyph, phase: AnimationPhase| {
            glyph
                .text_color(phase.interpolate_clamped(rgb(MUTED), rgb(ACCENT_HOVER)))
                .with_transformation(Transformation::rotate(radians(phase.0 * turn)))
        },
    )
}
