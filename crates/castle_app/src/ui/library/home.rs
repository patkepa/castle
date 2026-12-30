//! The home screen: the castle, how things stand, and a wall of the notes you
//! edited last.

mod greeting;

use std::{
    cell::RefCell,
    collections::HashMap,
    path::Path,
    rc::Rc,
    sync::{Arc, LazyLock},
};

use castle_runtime::{AppSnapshot, CatalogNote};
use chrono::Local;
use gpui::{
    AnyElement, Context, Div, FontWeight, ObjectFit, SharedString, Stateful, Window, div, img,
    prelude::*, px, relative, rgb,
};
use regex::Regex;

use super::view::ENTRY;
use crate::{
    route::Route,
    theme::*,
    ui::{
        CastleApp,
        brick::{GAP, GROUND, INK, Place, SOFT_INK},
        media::image_decode::local_image_source,
        notes::inline_image_path,
        preview::opening,
        sentence::OPENING,
    },
};
pub(in crate::ui) use greeting::edited;
use greeting::greeting;

#[derive(Default)]
pub(in crate::ui) struct HomeState {
    /// Where the middle of each stone was in its course when last drawn, as a
    /// share of the course's width.
    wall: RefCell<Vec<Vec<f32>>>,
    /// What the stones show of each note, looked up once per edit.
    faces: RefCell<HashMap<String, (String, Rc<Face>)>>,
}

/// What a stone shows of its note besides the title.
struct Face {
    opening: Option<SharedString>,
    picture: Option<Arc<Path>>,
}

impl HomeState {
    /// How many notes the wall shows.
    pub(super) fn stones(&self) -> usize {
        self.wall.borrow().iter().map(Vec::len).sum()
    }

    /// The stone above or below another one, or nothing at the end of the wall.
    fn beside(&self, stone: usize, up: bool) -> Option<usize> {
        let wall = self.wall.borrow();
        let mut first = 0;
        for (row, course) in wall.iter().enumerate() {
            if let Some(center) = course.get(stone - first) {
                let (first, next) = if up {
                    let next = wall.get(row.checked_sub(1)?)?;
                    (first - next.len(), next)
                } else {
                    (first + course.len(), wall.get(row + 1)?)
                };
                let away = |other: &f32| (other - center).abs();
                return next
                    .iter()
                    .enumerate()
                    .min_by(|(_, a), (_, b)| away(a).total_cmp(&away(b)))
                    .map(|(index, _)| first + index);
            }
            first += course.len();
        }
        None
    }
}

/// A row of stones in the wall.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Course {
    height: f32,
    /// How many stones it holds, and the least room each of them needs.
    stones: usize,
    narrowest: f32,
    kind: Kind,
}

/// How much of a note its stone shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Kind {
    /// Its title, some of its text, a picture and when it was edited.
    Large,
    /// The same with a single line of text.
    Medium,
    /// Its title and when it was edited.
    Small,
    Title,
    /// Its title, quieter.
    Quiet,
}

const COURSES: [Course; 5] = [
    Course {
        height: 172.,
        stones: 3,
        narrowest: 210.,
        kind: Kind::Large,
    },
    Course {
        height: 104.,
        stones: 4,
        narrowest: 180.,
        kind: Kind::Medium,
    },
    Course {
        height: 62.,
        stones: 5,
        narrowest: 150.,
        kind: Kind::Small,
    },
    Course {
        height: 44.,
        stones: 6,
        narrowest: 130.,
        kind: Kind::Title,
    },
    Course {
        height: 38.,
        stones: 6,
        narrowest: 130.,
        kind: Kind::Quiet,
    },
];

const MAX_SKY: f32 = 200.;
const GREETING_INSET: f32 = 10.;

/// Leave space for the tools and three lines of greeting, even on a short page.
fn sky_height(height: f32) -> f32 {
    (height * 0.22).round().clamp(144., MAX_SKY)
}

/// On taller pages, use the extra room for more notes with excerpts before
/// switching to compact titles.
fn courses(width: f32, height: f32) -> Vec<Course> {
    let room = height - sky_height(height);
    let [large, medium, small, title, quiet] = COURSES;
    let standard: f32 = COURSES.iter().map(|course| course.height + GAP).sum();
    let extra = ((room - standard).max(0.) / (medium.height + GAP)) as usize;
    let mut used = 0.;
    let mut wall = Vec::new();
    for mut course in std::iter::once(large)
        .chain(std::iter::repeat_n(medium, 1 + extra))
        .chain([small, title, quiet])
        // A short, zoomed-in window may only have room for compact notes.
        .skip_while(|course| course.height + GAP > room)
    {
        used += course.height + GAP;
        if used > room {
            break;
        }
        let fit = ((width + GAP) / (course.narrowest + GAP)) as usize;
        course.stones = course.stones.min(fit.max(1));
        wall.push(course);
    }
    wall
}

/// Longer titles get wider stones, so the joints of two courses never line up.
pub(super) fn weight(kind: Kind, index: usize, title: &str) -> f32 {
    match kind {
        Kind::Large => [1.25, 1.5, 1.05][index % 3],
        _ => (title.chars().count() as f32 + 8.).sqrt(),
    }
}

/// A place in a course for a stone of this weight.
pub(super) fn weighted(stone: impl IntoElement, weight: f32) -> Div {
    let mut place = div().h_full().min_w_0().flex_basis(px(0.)).child(stone);
    place.style().flex_grow = Some(weight);
    place
}

impl Face {
    fn of(library: &AppSnapshot, note: &CatalogNote) -> Self {
        static IMAGE: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"!\[[^\]\n]*\]\(<?([^)\s>]+)").unwrap());
        let content = library
            .note_content(&note.id)
            .map_or("", |note| note.content.as_str());
        let picture = IMAGE
            .captures_iter(content)
            .find_map(|found| inline_image_path(library, &note.id, found.get(1)?.as_str()));
        Self {
            opening: opening(content).map(Into::into),
            picture: picture.map(Into::into),
        }
    }
}

impl CastleApp {
    pub(super) fn home_castle(&self, restless: bool) -> Div {
        div()
            .absolute()
            .bottom_0()
            .right_0()
            .h_full()
            .max_h(px(MAX_SKY))
            .w(relative(0.60))
            .child(self.brick.keep(restless))
    }

    /// Whether this page is the home screen. The phone lists the collections there.
    pub(in crate::ui) fn shows_home(&self) -> bool {
        self.route == Route::library_root() && !self.on_phone()
    }

    pub(super) fn render_home(
        &self,
        library: &Arc<AppSnapshot>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let now = Local::now();
        let height = f32::from(window.viewport_size().height) - self.top_bar_height() - GAP;
        let width = self.page_width(window) - 2. * GAP;
        let wall = courses(width, height);
        let notes = library.recent_notes(wall.iter().map(|course| course.stones).sum());
        let coming = self.next_event(library, now.naive_local());
        let waiting = self.agents_waiting();
        let greeting = greeting(now.naive_local(), coming.as_ref(), &library.tasks, waiting);
        let restless = waiting > 0 || greeting.text().contains(" late");
        let sky_height = sky_height(height);
        // A long greeting scrolls in whole lines of space below the tools.
        let room = sky_height - f32::from(self.metrics().course) - GREETING_INSET;
        let lines = (room / OPENING.line).floor();
        let sky = div()
            .debug_selector(|| "home-sky".into())
            .relative()
            .h(px(sky_height))
            .flex()
            .flex_col()
            .items_start()
            .min_h_0()
            .overflow_hidden()
            .child(self.home_castle(restless))
            .child(self.home_tools(cx).flex_none())
            .child(
                div()
                    .id("home-greeting")
                    .mt_auto()
                    .mb(px(GREETING_INSET))
                    .max_h(px(lines * OPENING.line))
                    .overflow_y_scroll()
                    .pl(px(22.))
                    .w(relative(0.56))
                    .max_w(px(640.))
                    .child(self.sentence("greeting", &greeting, OPENING, cx)),
            );
        let mut notes = notes.into_iter().enumerate();
        let mut positions = Vec::new();
        let mut courses = Vec::new();
        for course in wall {
            if notes.len() == 0 {
                break;
            }
            let mut weights = Vec::new();
            let mut row = div()
                .h(px(course.height))
                .max_h(px(course.height + 32.))
                .flex_grow(1.)
                .flex_shrink_0()
                .flex()
                .gap(px(GAP));
            for (index, note) in notes.by_ref().take(course.stones) {
                let stone = self.note_stone(library, note, index, course.kind, now, cx);
                let weight = weight(course.kind, index, &note.title);
                weights.push(weight);
                row = row.child(weighted(stone, weight));
            }
            positions.push(centers(&weights));
            courses.push(row);
        }
        *self.home.wall.borrow_mut() = positions;
        div()
            .id("library-page")
            .min_h_0()
            .flex_1()
            .flex()
            .flex_col()
            .gap(px(GAP))
            .overflow_hidden()
            .bg(rgb(GROUND))
            .map(|page| self.library_context_target(page, self.route.clone(), true, cx))
            .child(sky)
            .children(courses)
    }

    /// Goes to the course above or below. Above the wall is the castle.
    pub(super) fn step_on_wall(&mut self, direction: isize, cx: &mut Context<Self>) {
        self.library_selection = match self.library_selection {
            None if direction > 0 => (self.home.stones() > 0).then_some(0),
            None => None,
            Some(stone) => match self.home.beside(stone, direction < 0) {
                None if direction > 0 => Some(stone),
                beside => beside,
            },
        };
        cx.notify();
    }

    fn note_face(&self, library: &AppSnapshot, note: &CatalogNote) -> Rc<Face> {
        let mut faces = self.home.faces.borrow_mut();
        match faces.get(&note.id) {
            Some((edited, face)) if *edited == note.modified_at => face.clone(),
            _ => {
                let face = Rc::new(Face::of(library, note));
                let known = (note.modified_at.clone(), face.clone());
                faces.insert(note.id.clone(), known);
                face
            }
        }
    }

    /// The buttons other pages have in the row above them.
    fn home_tools(&self, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .gap(px(GAP))
            .child(
                self.on_stone(self.render_route_history_buttons(cx))
                    .px(px(7.)),
            )
            .children(self.library_add_menu(cx).map(|menu| self.on_stone(menu)))
    }

    /// A note as a stone of the wall.
    pub(super) fn note_stone(
        &self,
        library: &AppSnapshot,
        note: &CatalogNote,
        index: usize,
        kind: Kind,
        now: chrono::DateTime<Local>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let place = Place::Note(note.id.clone().into());
        let on_white = self.brick.is_on(&place);
        let color = |dark: u32, white: u32| rgb(if on_white { white } else { dark });
        let (inset_x, inset_top, inset_bottom) = match kind {
            Kind::Large => (18., 16., 14.),
            Kind::Medium => (15., 13., 12.),
            _ => (14., 11., 10.),
        };
        let (title_font, title_size, title_line) = match kind {
            Kind::Large => (HEAD_FONT, 19., 24.),
            Kind::Medium => (HEAD_FONT, 15., 20.),
            _ => (UI_FONT, UI_SIZE, UI_LINE),
        };
        let face =
            matches!(kind, Kind::Large | Kind::Medium).then(|| self.note_face(library, note));
        let picture = face.as_ref().and_then(|face| face.picture.clone());
        // Beside a picture there is only room for the title.
        let tall = kind == Kind::Large || picture.is_some();
        let title = div()
            .font_family(title_font)
            .text_size(px(title_size))
            .line_height(px(title_line))
            .text_color(match kind {
                Kind::Quiet => color(QUIET, INK),
                _ => color(TEXT, INK),
            })
            .when(matches!(kind, Kind::Small | Kind::Title), |title| {
                title.font_weight(FontWeight::SEMIBOLD)
            })
            .when(kind == Kind::Quiet, |title| {
                title.font_weight(FontWeight::MEDIUM)
            })
            .map(|title| match tall {
                true => title.line_clamp(2).text_ellipsis(),
                false => title.truncate(),
            })
            .child(note.title.clone());
        let face = face.filter(|_| kind == Kind::Large || picture.is_none());
        let excerpt = face.as_ref().and_then(|face| face.opening.clone());
        let text = div()
            .min_w_0()
            .flex_1()
            .h_full()
            .flex()
            .flex_col()
            .px(px(inset_x))
            .pt(px(inset_top))
            .pb(px(inset_bottom))
            .when(matches!(kind, Kind::Title | Kind::Quiet), |text| {
                text.py_0().justify_center()
            })
            .child(title)
            .when_some(excerpt, |text, excerpt| {
                text.child(
                    div()
                        .mt(px(if kind == Kind::Large { 5. } else { 3. }))
                        .text_size(px(13.))
                        .line_height(px(if kind == Kind::Large { 20. } else { 19. }))
                        .text_color(color(QUIET, SOFT_INK))
                        .map(|text| match kind {
                            Kind::Large => text.line_clamp(3).text_ellipsis(),
                            _ => text.truncate(),
                        })
                        .child(excerpt),
                )
            })
            .when(!matches!(kind, Kind::Title | Kind::Quiet), |text| {
                text.child(
                    div()
                        .figures()
                        .mt_auto()
                        .text_size(px(12.5))
                        .line_height(px(17.))
                        .text_color(color(MUTED, SOFT_INK))
                        .child(edited(note, now)),
                )
            });
        let id = format!("note-tile-{}", note.id);
        let content = div()
            .size_full()
            .flex()
            .child(text)
            .children(picture.map(|picture| photo(picture, on_white)));
        let destination = Route::Note(note.id.clone());
        self.entry_stone(id, &note.title, place, index, 0., destination, content, cx)
    }
}

/// A picture at the right of its stone. It is gray until the stone is pointed at.
fn photo(picture: Arc<Path>, colored: bool) -> Div {
    let image = |gray: bool| {
        img(local_image_source(picture.clone()))
            .size_full()
            .object_fit(ObjectFit::Cover)
            .grayscale(gray)
    };
    div()
        .relative()
        .flex_none()
        .h_full()
        .w(relative(0.44))
        .overflow_hidden()
        .child(image(!colored).when(!colored, |image| image.opacity(0.8)))
        .when(!colored, |photo| {
            photo.child(
                div()
                    .absolute()
                    .inset_0()
                    .opacity(0.)
                    .group_hover(ENTRY, |style| style.opacity(1.))
                    .child(image(false)),
            )
        })
}

/// The middle of each stone in a course, as a share of the course's width.
fn centers(weights: &[f32]) -> Vec<f32> {
    let total: f32 = weights.iter().sum();
    let mut left = 0.;
    weights
        .iter()
        .map(|weight| {
            let center = (left + weight / 2.) / total;
            left += weight;
            center
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn up_and_down_lead_to_the_closest_stone_of_the_next_course() {
        let home = HomeState::default();
        *home.wall.borrow_mut() = vec![centers(&[1., 1.]), centers(&[1., 1., 1., 1.])];
        assert_eq!(home.stones(), 6);
        assert_eq!(home.beside(1, false), Some(4));
        assert_eq!(home.beside(2, true), Some(0));
        assert_eq!(home.beside(5, true), Some(1));
        assert_eq!((home.beside(0, true), home.beside(5, false)), (None, None));
    }

    #[test]
    fn the_castle_stays_compact_and_the_wall_fits_the_page() {
        for height in [420., 560., 660., 740., 807., 1_066.] {
            let wall = courses(1_194., height);
            let used: f32 = wall.iter().map(|course| course.height + GAP).sum();
            assert!((144.0..=200.0).contains(&sky_height(height)));
            assert!(used + sky_height(height) <= height, "{height}: {used}");
        }
        let rows = |height| courses(1_194., height).len();
        assert_eq!([rows(427.), rows(600.), rows(807.)], [2, 5, 6]);
    }

    #[test]
    fn short_pages_start_with_the_largest_note_that_fits() {
        let wall = courses(420., 269.);
        assert_eq!(wall.len(), 1);
        assert_eq!(wall[0].kind, Kind::Medium);
        assert_eq!(wall[0].stones, 2);
    }

    #[test]
    fn narrow_walls_have_fewer_stones_and_tall_walls_show_more_excerpts() {
        let counts = |width, height| {
            courses(width, height)
                .into_iter()
                .map(|course| course.stones)
                .collect::<Vec<_>>()
        };
        assert_eq!(counts(1_194., 600.), [3, 4, 5, 6, 6]);
        assert_eq!(counts(500., 600.), [2, 2, 3, 3, 3]);
        assert_eq!(counts(1_194., 829.), [3, 4, 4, 5, 6, 6]);
        assert_eq!(counts(1_194., 1_000.), [3, 4, 4, 4, 4, 5, 6, 6]);
    }
}
