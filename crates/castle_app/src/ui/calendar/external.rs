//! A device-local overlay for Calendar. The library, its routes and its sync
//! snapshots never contain the account list or any of the events.
mod native;
mod source;
#[cfg(test)]
mod tests;
mod view;

use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

use chrono::Days;
use gpui::{Subscription, Window};
pub(super) use source::Occurrence;
use source::{Access, Catalog};

use super::*;

pub(super) const SUPPORTED: bool = cfg!(any(test, target_vendor = "apple"));

pub(super) fn is_external(key: &str) -> bool {
    key.starts_with("device:")
}

#[derive(Default)]
pub(in crate::ui) struct Connections {
    path: Option<PathBuf>,
    ids: BTreeSet<String>,
    catalog: Catalog,
    focus: Option<gpui::FocusHandle>,
    setup: bool,
    error: Option<&'static str>,
    activation: Option<Subscription>,
    requested: Option<Coverage>,
    pending: Option<gpui::Task<()>>,
}

impl Connections {
    fn load(cache: &Path, project: &Path) -> Self {
        let identity = castle_runtime::source_revision(&format!("{:?}", project.as_os_str()));
        let path = cache.join("calendars").join(format!("{identity}.json"));
        let ids = fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        Self {
            path: Some(path),
            ids,
            ..Default::default()
        }
    }

    fn set_ids(&mut self, ids: BTreeSet<String>) -> anyhow::Result<()> {
        let path = self.path.as_ref().expect("loaded calendar preferences");
        let dir = path.parent().unwrap();
        fs::create_dir_all(dir)?;
        let file = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer(&file, &ids)?;
        file.persist(path)?;
        self.ids = ids;
        self.catalog
            .events
            .retain(|e| self.ids.contains(&e.calendar.id));
        self.pending = None;
        self.requested = None;
        Ok(())
    }

    pub(super) fn events(&self) -> &[Occurrence] {
        &self.catalog.events
    }

    fn missing(&self) -> bool {
        self.ids
            .iter()
            .any(|id| !self.catalog.calendars.iter().any(|c| &c.id == id))
    }

    pub(super) fn event(&self, key: &str) -> Option<&Occurrence> {
        self.events().iter().find(|event| event.key == key)
    }

    pub(super) fn invalidate(&mut self) {
        if self.pending.is_none() {
            self.requested = None;
        }
    }
}

/// A month with its adjacent weeks covers Day, Week and Month. Query distant
/// periods independently so jumping years never reads the intervening years.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Coverage {
    month: NaiveDate,
    year: bool,
    mini: NaiveDate,
    today: NaiveDate,
}

impl Coverage {
    fn new(calendar: &CalendarState) -> Self {
        Self {
            month: calendar.anchor.with_day(1).unwrap(),
            year: calendar.view == View::Year,
            mini: calendar.mini_month().with_day(1).unwrap(),
            today: Local::now().date_naive(),
        }
    }

    fn spans(self) -> Vec<[String; 2]> {
        let month = |day| {
            let days = month_days(day, true);
            (days[0], *days.last().unwrap())
        };
        let page = if self.year {
            (
                self.month.with_ordinal(1).unwrap(),
                self.month.with_month(12).unwrap().with_day(31).unwrap(),
            )
        } else {
            month(self.month)
        };
        let until = self.today + Days::new(model::UPCOMING_DAYS);
        let mut ranges = [page, month(self.mini), (self.today, until)];
        ranges.sort_unstable();
        let mut merged: Vec<(NaiveDate, NaiveDate)> = Vec::new();
        for (start, end) in ranges {
            if let Some((_, last)) = merged.last_mut()
                && start <= *last
            {
                *last = end.max(*last);
            } else {
                merged.push((start, end));
            }
        }
        merged
            .into_iter()
            .filter_map(|(start, end)| Some([start.to_string(), end.succ_opt()?.to_string()]))
            .collect()
    }
}

impl CastleApp {
    pub(in crate::ui) fn ensure_external_calendars(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !SUPPORTED {
            return;
        }
        if !matches!(self.route, Route::Calendar { .. }) || self.library_chooser_visible {
            self.connections.focus = None;
            self.connections.invalidate();
            return;
        }
        if self.backgrounded {
            self.connections.invalidate();
            return;
        }
        if self.connections.path.is_none() {
            let Some(library) = self.library_state.snapshot() else {
                return;
            };
            self.connections = Connections::load(self.launcher.cache_root(), &library.project_path);
        }
        if self.connections.focus.is_none() && self.connections.ids.is_empty() {
            return;
        }
        self.connections.activation.get_or_insert_with(|| {
            cx.observe_window_activation(window, |app, window, cx| {
                if window.is_window_active() {
                    app.connections.invalidate();
                    cx.notify();
                }
            })
        });
        if self.connections.requested != Some(Coverage::new(&self.calendar)) {
            self.read_calendars(false, cx);
        }
    }

    fn read_calendars(&mut self, prompt: bool, cx: &mut Context<Self>) {
        let coverage = Coverage::new(&self.calendar);
        let ids = self.connections.ids.clone();
        let reply = native::read(&ids, coverage.spans(), prompt);
        self.connections.requested = Some(coverage);
        // Dropping the previous GPUI task retires its receiver, including
        // when this window switches projects during a permission prompt.
        let background = cx.background_executor().clone();
        self.connections.pending = Some(cx.spawn(async move |this, cx| {
            let bytes = reply.recv().await.unwrap_or_default();
            let catalog = background
                .spawn(async move { Catalog::read(&bytes, &ids) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.connections.pending = None;
                app.connections.catalog = catalog;
                app.clear_missing_event();
                cx.notify();
            });
        }));
    }

    fn clear_missing_event(&mut self) {
        if self
            .calendar
            .selected_event
            .as_deref()
            .is_some_and(|id| is_external(id) && self.connections.event(id).is_none())
        {
            self.calendar.selected_event = None;
        }
    }

    fn select_calendars(&mut self, ids: BTreeSet<String>, cx: &mut Context<Self>) {
        self.connections.error = self
            .connections
            .set_ids(ids)
            .err()
            .map(|_| "Couldn’t save your calendar choices on this device.");
        self.clear_missing_event();
        cx.notify();
    }

    pub(super) fn show_calendars(&mut self, cx: &mut Context<Self>) {
        self.connections.focus = Some(cx.focus_handle());
        self.connections.setup = false;
        self.connections.invalidate();
        cx.notify();
    }
}
