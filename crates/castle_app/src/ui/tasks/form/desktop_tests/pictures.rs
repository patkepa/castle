// TEMPORARY, never to be kept: renders the real window offscreen to look at it.
use super::*;
use crate::ui::form_factor::FormFactor;
use gpui::{AnyWindowHandle, HeadlessAppContext, MouseButton, point};
use std::sync::Arc;
use crate::route::Route;

struct Stage {
    cx: HeadlessAppContext,
    window: AnyWindowHandle,
    app: Entity<CastleApp>,
    out: std::path::PathBuf,
}

impl Stage {
    fn with<R>(&mut self, f: impl FnOnce(&mut gpui::Window, &mut gpui::App) -> R) -> R {
        let result = self.cx.update_window(self.window, |_, window, cx| f(window, cx)).unwrap();
        self.cx.run_until_parked();
        result
    }
    fn frame(&mut self, ms: u64) -> usize {
        self.cx.advance_clock(Duration::from_millis(ms));
        let count = self.with(|window, cx| window.simulate_next_frame(cx));
        self.with(|window, cx| window.render_frame(cx));
        count
    }
    fn settle(&mut self) { for _ in 0..450 { if self.frame(16) == 0 { break; } } }
    fn shoot(&mut self, name: &str) {
        self.with(|window, cx| window.render_frame(cx));
        let image = self.cx.capture_screenshot(self.window).unwrap();
        image.save(self.out.join(format!("{name}.png"))).unwrap();
    }
    // Rows are not findable by id, so go by their checkbox.
    fn row(&mut self, task: &str) -> gpui::Point<gpui::Pixels> {
        let id = gpui::ElementId::Name(format!("complete-{task}").into());
        self.with(|window, _| window.find(id).bounds().center()) + point(px(220.), px(0.))
    }
    fn mouse(&mut self, position: gpui::Point<gpui::Pixels>, button: Option<MouseButton>) {
        self.with(|window, cx| { window.dispatch_event(gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent { position, pressed_button: button, modifiers: Default::default() }), cx); });
    }
    fn press(&mut self, position: gpui::Point<gpui::Pixels>) {
        self.with(|window, cx| { window.dispatch_event(gpui::PlatformInput::MouseDown(gpui::MouseDownEvent { position, button: MouseButton::Left, modifiers: Default::default(), click_count: 1, first_mouse: false }), cx); });
    }
    fn click_row(&mut self, task: &str) {
        let position = self.row(task);
        self.mouse(position, None);
        self.press(position);
        self.with(|window, cx| { window.dispatch_event(gpui::PlatformInput::MouseUp(gpui::MouseUpEvent { position, button: MouseButton::Left, modifiers: Default::default(), click_count: 1 }), cx); });
    }
    fn click(&mut self, id: impl Into<gpui::ElementId>) {
        let id = id.into();
        self.with(|window, cx| match window.try_find(id.clone()) {
            Some(_) => window.click(id, cx),
            None => eprintln!("NO SUCH BUTTON {id:?}"),
        });
    }
}


/// Moves the sample's dates so that 3 September 2026 becomes today.
fn shift_dates(folder: &Path) {
    let by = chrono::Local::now().date_naive() - chrono::NaiveDate::from_ymd_opt(2026, 9, 3).unwrap();
    let mut folders = vec![folder.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() { folders.push(path); continue; }
            if path.extension().is_none_or(|kind| kind != "md") { continue; }
            let text = fs::read_to_string(&path).unwrap();
            let mut out = String::new();
            let mut rest = text.as_str();
            while let Some(at) = rest.find("2026-") {
                out.push_str(&rest[..at]);
                let day = rest.get(at..at + 10).and_then(|day| day.parse::<chrono::NaiveDate>().ok());
                match day {
                    Some(day) => { out.push_str(&(day + by).to_string()); rest = &rest[at + 10..]; }
                    None => { out.push_str("2026-"); rest = &rest[at + 5..]; }
                }
            }
            out.push_str(rest);
            fs::write(&path, out).unwrap();
        }
    }
}

#[test]
#[ignore = "temporary"]
fn pictures() {
    let out = std::path::PathBuf::from(std::env::var("PICTURES").unwrap());
    fs::create_dir_all(&out).unwrap();
    let only = std::env::var("ONLY").unwrap_or_default();
    let wants = |name: &str| (only.is_empty() && std::env::var("SHOTS").is_err()) || only.split(',').any(|part| !part.is_empty() && name.contains(part));
    let size = |name: &str, or: f32| std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(or);
    let temp = tempfile::tempdir().unwrap();
    let library = temp.path().join("library");
    let cache = temp.path().join("cache");
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    assert!(std::process::Command::new("cp").arg("-R").arg(repo.join("examples/library")).arg(&library).status().unwrap().success());
    if std::env::var("SHIFT").is_ok() { shift_dates(&library); }
    let project = crate::ui::import_test_project(&library);
    let (session, events) = LibrarySession::spawn(LibrarySessionOptions::new(&project, &repo, &cache));
    let ready = loop {
        let event = events.recv_timeout(Duration::from_secs(60)).unwrap();
        if matches!(event, RuntimeEvent::LibraryReady { .. }) { break event; }
    };
    let fonts = Arc::new(gpui_apple::AppleTextSystem::new());
    let raster: Arc<dyn gpui::PlatformTextSystem> = fonts.clone();
    let mut cx = HeadlessAppContext::with_platform(fonts, Arc::new(crate::ui::icons::IconAssets), || {
        Ok(Some(Box::new(gpui_apple::metal_renderer::MetalHeadlessRenderer::new()?)))
    });
    cx.update(|cx| cx.set_global(crate::ui::CanvasTextRaster::new(raster)));
    cx.update(crate::theme::init_kit);
    cx.update(crate::ui::bind_keys);
    let mut content = None;
    let layout = match std::env::var("LAYOUT").as_deref() { Ok("tablet") => FormFactor::Tablet, Ok("phone") => FormFactor::Phone, _ => FormFactor::Desktop };
    let window = cx.open_window(gpui::size(px(size("W", 1440.)), px(size("H", 858.))), |window, cx| {
        let app = cx.new(|cx| {
            let mut app = CastleApp::with_layout(SessionLauncher::new(&repo, &cache), Ok(vec![]), Ok(None), layout, cx);
            app.library_chooser_visible = false;
            app.library_state.activate(session.epoch());
            app.library_state.apply(ready);
            app.client = Some(session.client());
            app.focus_shell(window, cx);
            app
        });
        content = Some(app.clone());
        cx.new(|cx| gpui_kit::base::Root::new(app, window, cx))
    }).unwrap();
    let mut stage = Stage { cx, window: window.into(), app: content.unwrap(), out };
    stage.settle();
    let day = chrono::NaiveDate::from_ymd_opt(2026, 9, 3);
    let routes: Vec<(&str, Route)> = vec![
        ("home", Route::library_root()),
        ("wiki", Route::browse("wiki", vec![])),
        ("note", Route::Note("notes/design_principles".into())),
        ("tasks", Route::Tasks),
        ("people", Route::RelationshipGraph),
        ("calendar", Route::Calendar { date: day, event: None }),
        ("canvas", Route::Canvas),
        ("agents", Route::Code),
        ("insights", Route::KnowledgeInsights),
    ];
    for (name, route) in routes {
        if !wants(name) { continue; }
        let app = stage.app.clone();
        stage.with(|_, cx| app.update(cx, |app, cx| app.navigate(route, cx)));
        stage.settle();
        while let Ok(event) = events.recv_timeout(Duration::from_millis(250)) {
            stage.with(|_, cx| app.update(cx, |app, cx| { app.library_state.apply(event); cx.notify(); }));
        }
        stage.settle();
        stage.shoot(name);
    }
    if wants("board") || wants("waiting") {
        let app = stage.app.clone();
        stage.with(|_, cx| app.update(cx, |app, cx| app.navigate(Route::Tasks, cx)));
        stage.settle();
        if wants("waiting") {
            stage.click_row("task_synthesize_interviews");
            stage.settle();
            stage.shoot("waiting");
        }
        if wants("board") {
            stage.with(|_, cx| app.update(cx, |app, cx| {
                let mut preferences = app.library_state.preferences().clone();
                preferences.task_view_mode = castle_runtime::TaskViewMode::Kanban;
                app.library_state.apply(RuntimeEvent::ViewPreferencesChanged { epoch: session.epoch(), preferences: Ok(preferences) });
                cx.notify();
            }));
            stage.settle();
            stage.shoot("board");
        }
    }
    for name in only.split(',').filter(|name| name.contains('/')) {
        let app = stage.app.clone();
        let (route, picture) = match name.strip_prefix("event/") {
            Some(event) => (Route::Calendar { date: day, event: Some(event.into()) }, event.replace('/', "-")),
            None => (Route::Note(name.into()), name.replace('/', "-")),
        };
        stage.with(|_, cx| app.update(cx, |app, cx| app.navigate(route, cx)));
        stage.settle();
        while let Ok(event) = events.recv_timeout(Duration::from_millis(250)) {
            stage.with(|_, cx| app.update(cx, |app, cx| { app.library_state.apply(event); cx.notify(); }));
        }
        stage.settle();
        if let Ok(ids) = std::env::var("CLICK") {
            for id in ids.split(',') {
                stage.click(gpui::ElementId::Name(id.to_owned().into()));
                stage.settle();
            }
        }
        stage.shoot(&picture);
    }
    if wants("search") {
        let app = stage.app.clone();
        stage.with(|window, cx| app.update(cx, |app, cx| app.toggle_search_palette(&crate::ui::actions::ToggleSearchPalette, window, cx)));
        stage.settle();
        stage.shoot("search");
        stage.with(|window, cx| app.update(cx, |app, cx| app.toggle_search_palette(&crate::ui::actions::ToggleSearchPalette, window, cx)));
        stage.settle();
    }
    if wants("settings") {
        stage.click("castle-settings");
        stage.settle();
        stage.shoot("settings");
    }
    // SHOTS="name=page@click@click;…"
    for shot in std::env::var("SHOTS").unwrap_or_default().split(';').filter(|shot| !shot.is_empty()) {
        let (name, steps) = shot.split_once('=').unwrap();
        let mut steps = steps.split('@');
        let route = match steps.next().unwrap() {
            "home" => Route::library_root(),
            "tasks" => Route::Tasks,
            "people" => Route::RelationshipGraph,
            "calendar" => Route::Calendar { date: day, event: None },
            "today" => Route::Calendar { date: Some(chrono::Local::now().date_naive()), event: None },
            "canvas" => Route::Canvas,
            "agents" => Route::Code,
            "insights" => Route::KnowledgeInsights,
            note => Route::Note(note.into()),
        };
        let app = stage.app.clone();
        stage.with(|_, cx| app.update(cx, |app, cx| app.navigate(route, cx)));
        stage.settle();
        while let Ok(event) = events.recv_timeout(Duration::from_millis(250)) {
            stage.with(|_, cx| app.update(cx, |app, cx| { app.library_state.apply(event); cx.notify(); }));
        }
        stage.settle();
        for id in steps {
            if let Some(spot) = id.strip_prefix("move:") {
                let (x, y) = spot.split_once(':').unwrap();
                stage.mouse(point(px(x.parse().unwrap()), px(y.parse().unwrap())), None);
            } else if let Some(point) = id.strip_prefix("over:") {
                let position = stage.with(|window, _| window.find(gpui::ElementId::Name(point.to_owned().into())).bounds().center());
                stage.mouse(position, None);
            } else if let Some(spot) = id.strip_prefix("at:") {
                let (x, y) = spot.split_once(':').unwrap();
                let position = point(px(x.parse().unwrap()), px(y.parse().unwrap()));
                stage.mouse(position, None);
                stage.press(position);
                stage.with(|window, cx| { window.dispatch_event(gpui::PlatformInput::MouseUp(gpui::MouseUpEvent { position, button: MouseButton::Left, modifiers: Default::default(), click_count: 1 }), cx); });
            } else {
                stage.click(gpui::ElementId::Name(id.to_owned().into()));
            }
            stage.settle();
        }
        stage.shoot(name);
    }
    drop(stage);
    session.shutdown();
}
