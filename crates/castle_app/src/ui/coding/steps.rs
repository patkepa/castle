//! How a turn reads. While it runs, steps fold as they finish. Once it ends,
//! its answer stays in view and the work behind it folds into one line.
use std::{collections::HashSet, ops::Range, path::Path};

use castle_runtime::coding::{Content, Item, Step, StepKind, StepStatus};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Block {
    /// Shown as it is: an answer, a correction, or a lone step.
    Item(usize),
    /// Several items behind one line.
    Work(Range<usize>),
}

/// Something in a turn that opens and closes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Fold {
    /// The group holding this item. Groups grow, so any item stands for its own.
    Work(usize),
    Step(usize),
    Diff,
    Plan,
}

fn blank(item: &Item) -> bool {
    matches!(&item.content, Content::Message(text) | Content::Progress(text) if text.is_empty())
}

pub(super) fn running(item: &Item) -> bool {
    let step = item.content.step();
    step.is_some_and(|step| step.status == StepStatus::Running)
}

fn sidebar_file<'a>(name: &'a str, checkout: Option<&Path>) -> Option<&'a str> {
    let path = Path::new(name);
    let relative = checkout
        .and_then(|root| path.strip_prefix(root).ok())
        .unwrap_or(path);
    // Leave room for the verb and elapsed time on the same line.
    if relative.is_absolute() || relative.starts_with("..") || relative.as_os_str().len() > 18 {
        path.file_name()?.to_str()
    } else {
        relative.to_str().filter(|name| !name.is_empty())
    }
}

/// Keep command arguments, queries and absolute paths out of the sidebar.
pub(super) fn current(items: &[Item], checkout: Option<&Path>) -> Option<String> {
    let step = items
        .iter()
        .rev()
        .filter_map(|item| item.content.step())
        .find(|step| step.status == StepStatus::Running)?;
    Some(match step.kind {
        StepKind::Edit if step.name.contains(", ") => "Editing files".into(),
        StepKind::Edit => format!("Editing {}", sidebar_file(step.name, checkout)?),
        StepKind::Explore => match step.name.strip_prefix("Read ") {
            Some(path) => format!("Reading {}", sidebar_file(path, checkout)?),
            None => "Exploring the project".into(),
        },
        StepKind::Command => "Running a command".into(),
        StepKind::Web if step.name.starts_with("http") => "Reading a web page".into(),
        StepKind::Web => "Searching the web".into(),
        StepKind::Tool => "Using a tool".into(),
        StepKind::Agent => "Working with another agent".into(),
    })
}

fn fold(items: &[Item], range: Range<usize>, blocks: &mut Vec<Block>) {
    let shown: Vec<_> = range.filter(|&i| !blank(&items[i])).collect();
    let (Some(first), Some(last)) = (shown.first(), shown.last()) else {
        return;
    };
    let work = shown.iter().any(|&i| items[i].content.step().is_some());
    if work && shown.len() > 1 {
        blocks.push(Block::Work(*first..last + 1));
    } else {
        blocks.extend(shown.into_iter().map(Block::Item));
    }
}

/// Steps still running in a `live` turn are left out. They show where the
/// reply will appear.
pub(super) fn layout(items: &[Item], live: bool, stopped: bool) -> Vec<Block> {
    let mut blocks = vec![];
    let mut start = 0;
    if live {
        for (i, item) in items.iter().enumerate() {
            let step = item.content.step().is_some();
            if blank(item) || (step && !running(item)) {
                continue;
            }
            fold(items, start..i, &mut blocks);
            if !step {
                blocks.push(Block::Item(i));
            }
            start = i + 1;
        }
        fold(items, start..items.len(), &mut blocks);
        return blocks;
    }
    let corrections = items
        .iter()
        .enumerate()
        .filter(|(_, item)| matches!(item.content, Content::User(_)))
        .map(|(i, _)| i);
    for end in corrections.chain([items.len()]) {
        let answer = (start..end)
            .rev()
            .find(|&i| matches!(&items[i].content, Content::Message(text) if !text.is_empty()));
        if let Some(answer) = answer {
            fold(items, start..answer, &mut blocks);
            blocks.push(Block::Item(answer));
            start = answer + 1;
        }
        // An interrupted turn may have commentary after its last full answer.
        if stopped && let Some(i) = (start..end).rev().find(|&i| {
            matches!(&items[i].content, Content::Progress(text) if !text.trim().is_empty())
        }) {
            fold(items, start..i, &mut blocks);
            blocks.push(Block::Item(i));
            start = i + 1;
        }
        fold(items, start..end, &mut blocks);
        if end < items.len() {
            blocks.push(Block::Item(end));
        }
        start = end + 1;
    }
    blocks
}

fn count(number: usize, one: &str, many: &str) -> String {
    match number {
        1 => format!("1 {one}"),
        _ => format!("{number} {many}"),
    }
}

/// What a group of steps did, and which actions were declined or stopped.
/// Commands can exit unsuccessfully during normal exploration.
pub(super) fn summary(items: &[Item]) -> (String, String) {
    let steps: Vec<_> = items
        .iter()
        .filter_map(|item| item.content.step())
        .collect();
    let of = |kind| {
        let ran = move |step: &&Step<'_>| step.kind == kind && step.status != StepStatus::Declined;
        steps.iter().filter(ran)
    };
    let mut parts = vec![];
    let files: HashSet<_> = of(StepKind::Edit)
        .filter(|step| step.status == StepStatus::Done)
        .flat_map(|step| step.name.split(", "))
        .collect();
    if !files.is_empty() {
        parts.push(format!("edited {}", count(files.len(), "file", "files")));
    }
    let commands = of(StepKind::Command).count();
    if commands > 0 {
        parts.push(format!("ran {}", count(commands, "command", "commands")));
    }
    if of(StepKind::Explore).next().is_some() {
        parts.push("explored the project".into());
    }
    if of(StepKind::Web).next().is_some() {
        parts.push("searched the web".into());
    }
    if of(StepKind::Agent).next().is_some() {
        parts.push("used subagents".into());
    }
    let tools: HashSet<_> = of(StepKind::Tool).map(|step| step.name).collect();
    if !tools.is_empty() {
        parts.push(format!("used {}", count(tools.len(), "tool", "tools")));
    }
    if parts.is_empty() {
        parts.push(count(steps.len(), "step", "steps"));
    }
    let mut text = parts.join(", ");
    text[..1].make_ascii_uppercase();

    let with = |status| steps.iter().filter(move |step| step.status == status);
    // A step can't outlast its turn.
    let stopped = with(StepStatus::Stopped).count() + with(StepStatus::Running).count();
    let problems = [
        (with(StepStatus::Declined).count(), "declined"),
        (stopped, "stopped"),
    ]
    .into_iter()
    .filter(|(number, _)| *number > 0)
    .map(|(number, word)| format!("{number} {word}"))
    .collect::<Vec<_>>()
    .join(", ");
    (text, problems)
}

/// What a step did, and with what.
pub(super) fn parts<'a>(step: &Step<'a>) -> (&'static str, &'a str) {
    let running = step.status == StepStatus::Running;
    let web = step.name.starts_with("http");
    if step.kind == StepKind::Explore {
        let found = step.name.split_once(' ').and_then(|(word, what)| {
            let verb = match (word, running) {
                ("Read", false) => "Read",
                ("Read", true) => "Reading",
                ("Find", false) => "Looked for",
                ("Find", true) => "Looking for",
                ("Search", false) => "Searched for",
                ("Search", true) => "Searching for",
                _ => return None,
            };
            Some((verb, what))
        });
        // Any other is a command that only looked at something.
        let ran = if running { "Running" } else { "Ran" };
        return found.unwrap_or((ran, step.name));
    }
    let verb = match (step.kind, step.status) {
        (_, StepStatus::Declined) | (StepKind::Explore | StepKind::Agent, _) => "",
        (StepKind::Edit, StepStatus::Running) => "Editing",
        (StepKind::Edit, StepStatus::Done) => "Edited",
        (StepKind::Edit, _) => "Edit",
        (StepKind::Command, StepStatus::Running) => "Running",
        (StepKind::Command, _) => "Ran",
        (StepKind::Web, StepStatus::Running) if web => "Reading",
        (StepKind::Web, _) if web => "Read",
        (StepKind::Web, StepStatus::Running) => "Searching the web for",
        (StepKind::Web, _) => "Searched the web for",
        (StepKind::Tool, StepStatus::Running) => "Using",
        (StepKind::Tool, _) => "Used",
    };
    (verb, step.name)
}

pub(super) fn title(step: &Step) -> String {
    match parts(step) {
        ("", what) => what.into(),
        (verb, what) => format!("{verb} {what}"),
    }
}

pub(super) fn duration(seconds: u64) -> String {
    match seconds {
        0..60 => format!("{seconds} s"),
        60..3600 => format!("{} min {} s", seconds / 60, seconds % 60),
        _ => format!("{} h {} min", seconds / 3600, seconds / 60 % 60),
    }
}

/// The time an agent gave a step, such as `0.4s`.
pub(super) fn step_time(time: &str) -> String {
    let seconds = time.trim_end_matches('s');
    match seconds.parse::<f64>() {
        Ok(seconds) if seconds >= 10. => duration(seconds.round() as u64),
        _ => format!("{seconds} s"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(content: Content) -> Item {
        let id = String::new();
        Item { id, content }
    }

    fn step(kind: StepKind, label: &str) -> Item {
        item(Content::Activity {
            kind,
            label: label.into(),
            detail: String::new(),
            diff: kind == StepKind::Edit,
        })
    }

    fn say(text: &str) -> Item {
        item(Content::Message(text.into()))
    }

    #[test]
    fn sidebar_shows_the_latest_live_step_without_command_arguments() {
        let current_in_repo = |items: &[Item]| current(items, Some(Path::new("/repo")));
        let items = [
            step(StepKind::Explore, "Running · Read /repo/README.md"),
            step(StepKind::Edit, "Done · old.rs"),
            step(StepKind::Edit, "Running · /repo/src/export.rs"),
            step(StepKind::Command, "Running · echo private"),
        ];
        assert_eq!(current_in_repo(&items[1..2]), None);
        assert_eq!(
            current_in_repo(&items[..2]).as_deref(),
            Some("Reading README.md")
        );
        assert_eq!(
            current_in_repo(&items[..3]).as_deref(),
            Some("Editing src/export.rs")
        );
        assert_eq!(
            current_in_repo(&items).as_deref(),
            Some("Running a command")
        );
        assert_eq!(sidebar_file("/outside/file.rs", None), Some("file.rs"));
    }

    #[test]
    fn a_finished_turn_keeps_its_answers_and_corrections_in_view() {
        let items = [
            say("I'll look."),
            step(StepKind::Explore, "Done · Read a.rs"),
            step(StepKind::Edit, "Done · a.rs"),
            say("Halfway."),
            item(Content::User("Use b.rs".into())),
            step(StepKind::Edit, "Done · b.rs"),
            say(""),
            say("Done."),
            step(StepKind::Command, "Done · 1.0s · git status"),
            step(StepKind::Command, "Done · 1.0s · git diff"),
        ];
        assert_eq!(
            layout(&items, false, false),
            [
                Block::Work(0..3),
                Block::Item(3),
                Block::Item(4),
                Block::Item(5),
                Block::Item(7),
                Block::Work(8..10),
            ]
        );
        assert_eq!(
            layout(&[say("One."), say("Two.")], false, false),
            [Block::Item(0), Block::Item(1)]
        );
        assert_eq!(layout(&[], false, false), []);
    }

    #[test]
    fn stopping_keeps_the_latest_commentary_outside_folded_work() {
        let items = [
            item(Content::Progress("Looking".into())),
            step(StepKind::Explore, "Done · Read a.rs"),
            item(Content::Progress("Found the issue".into())),
            step(StepKind::Command, "Running · cargo test"),
            say(""),
        ];
        assert_eq!(
            layout(&items, false, true),
            [Block::Work(0..2), Block::Item(2), Block::Item(3)]
        );
        assert_eq!(layout(&items, false, false), [Block::Work(0..4)]);
    }

    #[test]
    fn a_live_turn_folds_only_finished_steps() {
        let items = [
            say("I'll look."),
            step(StepKind::Explore, "Done · Read a.rs"),
            say(""),
            step(StepKind::Explore, "Done · Read b.rs"),
            say("Found it."),
            step(StepKind::Command, "Running · cargo test"),
            step(StepKind::Edit, "Done · a.rs"),
        ];
        assert_eq!(
            layout(&items, true, false),
            [
                Block::Item(0),
                Block::Work(1..4),
                Block::Item(4),
                Block::Item(6),
            ]
        );
    }

    #[test]
    fn a_summary_omits_failed_counts_and_only_counts_successful_edits() {
        let items = [
            step(StepKind::Edit, "Done · a.rs, b.rs"),
            step(StepKind::Edit, "Done · a.rs"),
            step(StepKind::Edit, "Failed · c.rs"),
            step(StepKind::Command, "Failed · 2.0s · cargo test"),
            step(StepKind::Command, "Declined · rm -r target"),
            step(StepKind::Command, "Running · sleep 20"),
            step(StepKind::Explore, "Done · Read a.rs"),
        ];
        assert_eq!(
            summary(&items),
            (
                "Edited 2 files, ran 2 commands, explored the project".into(),
                "1 declined, 1 stopped".into()
            )
        );
        assert_eq!(
            summary(&items[2..4]),
            ("Ran 1 command".into(), String::new())
        );
        assert_eq!(
            summary(&items[4..5]),
            ("1 step".into(), "1 declined".into())
        );
        assert_eq!(
            summary(&[step(StepKind::Web, "Search · gpui")]).0,
            "Searched the web"
        );
    }

    #[test]
    fn durations_read_in_their_two_largest_units() {
        for (seconds, expected) in [
            (0, "0 s"),
            (59, "59 s"),
            (134, "2 min 14 s"),
            (3780, "1 h 3 min"),
        ] {
            assert_eq!(duration(seconds), expected);
        }
    }
}
