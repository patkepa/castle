//! What a note says about itself below its title.

use castle_runtime::CatalogNote;
use chrono::{DateTime, Local};

use crate::{
    route::Route,
    ui::sentence::{Sentence, Target, count, day},
};

/// When it was last edited, where it is, how long it is and its tags.
pub(super) fn sentence(note: &CatalogNote, tags: &[String], now: DateTime<Local>) -> Sentence {
    let edited = DateTime::parse_from_rfc3339(&note.modified_at);
    let edited = edited.map(|time| time.with_timezone(&Local));
    let place = Target::Route(Route::browse(&note.section, Vec::new()));
    let sentence = match edited {
        Ok(time) => {
            let (date, today) = (time.date_naive(), now.date_naive());
            let clock = match (today - date).num_days() {
                0..=1 => time.format(" at %-H:%M").to_string(),
                _ => String::new(),
            };
            Sentence::new(format!("Edited {}{clock} in", day(date, today)))
        }
        Err(_) => Sentence::new("In"),
    };
    let sentence = sentence.name(note.section_label.clone(), place).words(".");
    let words = (note.word_count > 0).then(|| count(note.word_count as i64, "One word", "words"));
    let tags = tags.iter().map(|tag| tag.trim_start_matches('#'));
    let tags = tags.collect::<Vec<_>>();
    let sentence = match (words, tags.is_empty()) {
        (None, true) => return sentence,
        (Some(words), true) => return sentence.words(format!("{words}.")),
        (Some(words), false) => sentence.words(format!("{words}, tagged")),
        (None, false) => sentence.words("It’s tagged"),
    };
    sentence.strong_list(&tags).words(".")
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn note(modified_at: DateTime<Local>, word_count: usize) -> CatalogNote {
        serde_json::from_value(serde_json::json!({
            "id": "notes/walk", "section": "notes", "sectionLabel": "Notes",
            "relativePath": "walk.md", "sourceFile": "notes/walk.md", "route": "/notes/walk",
            "title": "Walk", "excerpt": "", "tags": [], "aliases": [], "status": "",
            "avatarUrl": "", "modifiedAt": modified_at.to_rfc3339(), "contentPath": "",
            "wordCount": word_count, "readingMinutes": 1, "pinned": false,
        }))
        .unwrap()
    }

    fn time(day: u32, hour: u32) -> DateTime<Local> {
        Local.with_ymd_and_hms(2026, 9, day, hour, 2, 0).unwrap()
    }

    #[test]
    fn it_says_when_a_note_was_edited_and_what_is_in_it() {
        let tags = ["design", "#atlas", "decisions"].map(str::to_owned);
        let text = |edited, words, tags| sentence(&note(edited, words), tags, time(4, 18)).text();
        assert_eq!(
            text(time(4, 14), 138, &tags),
            "Edited today at 14:02 in Notes. 138 words, tagged design, atlas and decisions."
        );
        assert_eq!(
            text(time(3, 9), 1, &[]),
            "Edited yesterday at 9:02 in Notes. One word."
        );
        assert_eq!(
            text(time(1, 9), 0, &tags[..1]),
            "Edited on Tuesday in Notes. It’s tagged design."
        );
    }
}
