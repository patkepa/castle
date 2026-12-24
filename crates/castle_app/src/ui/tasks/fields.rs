//! Small edits to one of a task's fields, shared by the iPhone task screen
//! and the cards on a canvas.

use castle_runtime::{TaskCommand, TaskFields};
use chrono::{Local, NaiveDate};
use gpui::Context;

use super::{
    CastleApp,
    form::{fields_from_task, parse::read_time},
};

pub(in crate::ui) const ESTIMATES: [i64; 6] = [15, 30, 45, 60, 120, 240];

/// "30 min", "1 h" or "1 h 30 min"; "None" for no estimate.
pub(in crate::ui) fn estimate_label(minutes: i64) -> String {
    match (minutes / 60, minutes % 60) {
        _ if minutes <= 0 => "None".into(),
        (0, minutes) => format!("{minutes} min"),
        (hours, 0) => format!("{hours} h"),
        (hours, minutes) => format!("{hours} h {minutes} min"),
    }
}

/// Reads "90", "45m", "3h", "1.5 h" or "1h 30m" as minutes. A bare number is
/// minutes, as in the task form, and empty text is no estimate.
pub(in crate::ui) fn read_estimate(text: &str) -> Option<i64> {
    let text = text.trim().to_lowercase().replace(' ', "");
    if text.is_empty() {
        return Some(0);
    }
    let minutes = |text: &str| {
        let digits = text
            .strip_suffix("min")
            .or_else(|| text.strip_suffix('m'))
            .unwrap_or(text);
        digits.parse::<u32>().ok().map(f64::from)
    };
    let total = match text.split_once('h') {
        Some((hours, rest)) => {
            let hours = hours
                .parse::<f64>()
                .ok()
                .filter(|hours| hours.is_finite() && *hours >= 0.)?;
            hours * 60. + if rest.is_empty() { 0. } else { minutes(rest)? }
        }
        None => minutes(&text)?,
    };
    // Ten years is past any plan and well inside what a task can hold.
    (total <= 5_256_000.).then_some(total.round() as i64)
}

/// Reads a due time such as "14:30" or "2pm" as HH:MM; empty text is no time.
pub(in crate::ui) fn read_due_time(text: &str) -> Option<String> {
    let text = text.trim().to_lowercase();
    if text.is_empty() {
        return Some(String::new());
    }
    read_time(&text)
}

/// Sets the due date. Without one, its time, repeat and reminder go too.
pub(in crate::ui) fn set_due(fields: &mut TaskFields, date: Option<NaiveDate>) {
    match date {
        Some(date) => fields.target_date = date.format("%Y-%m-%d").to_string(),
        None => {
            fields.target_date.clear();
            fields.target_time.clear();
            fields.recurrence = None;
            fields.reminder_minutes = None;
        }
    }
}

/// Sets the due time. A time needs a day, so an undated task becomes today's.
pub(in crate::ui) fn set_due_time(fields: &mut TaskFields, time: String) {
    if fields.target_date.is_empty() && !time.is_empty() {
        set_due(fields, Some(Local::now().date_naive()));
    }
    fields.target_time = time;
}

impl CastleApp {
    /// Whether a task can take an edit now: no save, form or draft of it is
    /// under way.
    pub(in crate::ui) fn task_editable(&self, task_id: &str) -> bool {
        self.client.is_some()
            && !self.tasks_busy(task_id)
            && !self.task_form_edits(task_id)
            && !self.tasks.drafts.contains_key(task_id)
    }

    /// Changes some of a task's fields and saves it, unless nothing changed.
    pub(in crate::ui) fn edit_task_fields(
        &mut self,
        task_id: &str,
        edit: impl FnOnce(&mut TaskFields),
        cx: &mut Context<Self>,
    ) {
        let Some(task) = self
            .library_state
            .snapshot()
            .and_then(|library| library.tasks.iter().find(|task| task.id == task_id))
        else {
            return;
        };
        let current = fields_from_task(task);
        let mut fields = current.clone();
        edit(&mut fields);
        if fields != current {
            self.mutate_task(task_id.to_owned(), TaskCommand::Update { fields }, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn estimates_read_in_hours_and_minutes() {
        assert_eq!(estimate_label(0), "None");
        assert_eq!(estimate_label(45), "45 min");
        assert_eq!(estimate_label(120), "2 h");
        assert_eq!(estimate_label(90), "1 h 30 min");
    }

    #[test]
    fn typed_estimates_take_hours_minutes_or_both() {
        for (text, minutes) in [
            ("90", 90),
            ("45m", 45),
            ("20 min", 20),
            ("3h", 180),
            ("1.5 h", 90),
            ("1h 30m", 90),
            ("1 h 30 min", 90),
            ("1h30", 90),
            ("", 0),
        ] {
            assert_eq!(read_estimate(text), Some(minutes), "{text:?}");
        }
        for text in ["soon", "-5", "h", "1h later", "infh", "1e99h"] {
            assert_eq!(read_estimate(text), None, "{text:?}");
        }
    }

    #[test]
    fn a_due_time_dates_an_undated_task_and_goes_with_the_date() {
        let mut fields = TaskFields::default();
        set_due_time(&mut fields, "09:00".into());
        assert_eq!(
            fields.target_date,
            Local::now().date_naive().format("%Y-%m-%d").to_string()
        );
        fields.reminder_minutes = Some(15);
        set_due(&mut fields, None);
        assert_eq!(fields, TaskFields::default());
        assert_eq!(read_due_time("2pm").as_deref(), Some("14:00"));
        assert_eq!(read_due_time("").as_deref(), Some(""));
        assert_eq!(read_due_time("later"), None);
    }
}
