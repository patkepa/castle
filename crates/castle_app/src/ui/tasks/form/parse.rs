//! Reads a due date, time and tags from what is typed in the quick entry
//! sheet, as in "Call the bank tomorrow 9am #errands".
//!
//! Tags may stand anywhere. Dates and times are read only from the end of
//! the title, so "Plan Monday standup" keeps its Monday while "Plan standup
//! monday" is due on Monday. The title always keeps at least one word.

use chrono::{Datelike, Duration, NaiveDate, NaiveTime, Weekday};

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Parsed {
    pub(super) title: String,
    pub(super) date: Option<NaiveDate>,
    /// As HH:MM.
    pub(super) time: Option<String>,
    pub(super) tags: Vec<String>,
}

impl Parsed {
    /// Whether anything besides the title was read.
    pub(super) fn found(&self) -> bool {
        self.date.is_some() || self.time.is_some() || !self.tags.is_empty()
    }
}

/// Words that may join a date or time to the title: "due friday at 5pm".
const JOINERS: [&str; 4] = ["at", "on", "by", "due"];

pub(super) fn parse_quick(text: &str, today: NaiveDate) -> Parsed {
    let mut parsed = Parsed::default();
    let mut words = Vec::new();
    for word in text.split_whitespace() {
        match word.strip_prefix('#').map(trim_punctuation) {
            Some(tag) if !tag.is_empty() => {
                if !parsed
                    .tags
                    .iter()
                    .any(|known| known.eq_ignore_ascii_case(tag))
                {
                    parsed.tags.push(tag.to_owned());
                }
            }
            _ => words.push(word),
        }
    }
    loop {
        let lower = words
            .iter()
            .map(|word| trim_punctuation(word).to_lowercase())
            .collect::<Vec<_>>();
        let found = (1..=3).rev().find_map(|count| {
            // Something must stay behind as the title.
            if count >= words.len() {
                return None;
            }
            let tail = lower[lower.len() - count..].join(" ");
            read_when(&tail, today, &parsed).map(|when| (count, when))
        });
        let Some((count, (date, time))) = found else {
            break;
        };
        words.truncate(words.len() - count);
        parsed.date = parsed.date.or(date);
        parsed.time = parsed.time.or(time);
        while words.len() > 1
            && JOINERS.contains(
                &trim_punctuation(words[words.len() - 1])
                    .to_lowercase()
                    .as_str(),
            )
        {
            words.pop();
        }
    }
    parsed.title = words.join(" ");
    parsed
}

fn trim_punctuation(word: &str) -> &str {
    word.trim_end_matches([',', '.', ';', '!', '?'])
}

/// A date, a time or both, read from `phrase`, if it names one the task
/// does not have yet.
fn read_when(
    phrase: &str,
    today: NaiveDate,
    parsed: &Parsed,
) -> Option<(Option<NaiveDate>, Option<String>)> {
    if parsed.date.is_none() {
        if let Some(date) = read_date(phrase, today) {
            return Some((Some(date), None));
        }
        if phrase == "tonight" {
            return Some((
                Some(today),
                parsed.time.is_none().then(|| "20:00".to_owned()),
            ));
        }
    }
    if parsed.time.is_none()
        && let Some(time) = read_time(phrase)
    {
        return Some((None, Some(time)));
    }
    None
}

fn read_date(phrase: &str, today: NaiveDate) -> Option<NaiveDate> {
    let words = phrase.split(' ').collect::<Vec<_>>();
    match words.as_slice() {
        ["today" | "tod"] => Some(today),
        ["tomorrow" | "tmr" | "tmrw"] => Some(today + Duration::days(1)),
        ["weekend"] | ["this", "weekend"] => Some(next_weekday(today, Weekday::Sat)),
        ["next", "week"] => Some(next_weekday(today, Weekday::Mon)),
        ["next", "month"] => {
            let first = today.with_day(1)?;
            first.checked_add_months(chrono::Months::new(1))
        }
        ["next" | "this", day] | [day] => weekday(day).map(|day| next_weekday(today, day)),
        ["in", count, unit] => {
            let count = count
                .parse::<i64>()
                .ok()
                .filter(|count| (1..=365).contains(count))?;
            let days = match *unit {
                "day" | "days" => count,
                "week" | "weeks" => count * 7,
                _ => return None,
            };
            Some(today + Duration::days(days))
        }
        [first, second] => {
            let (day, month) = match (first.parse::<u32>(), second.parse::<u32>()) {
                (Ok(day), Err(_)) => (day, month(second)?),
                (Err(_), Ok(day)) => (day, month(first)?),
                _ => return None,
            };
            // The next such day, this year or next.
            let this_year = NaiveDate::from_ymd_opt(today.year(), month, day)?;
            if this_year >= today {
                Some(this_year)
            } else {
                NaiveDate::from_ymd_opt(today.year() + 1, month, day)
            }
        }
        _ => None,
    }
}

/// "9am", "9:30pm", "9 pm", "14:00", "noon" or "midnight", as HH:MM.
pub(in crate::ui::tasks) fn read_time(phrase: &str) -> Option<String> {
    let time = match phrase {
        "noon" | "midday" => NaiveTime::from_hms_opt(12, 0, 0)?,
        "midnight" => NaiveTime::from_hms_opt(0, 0, 0)?,
        _ => {
            let compact = phrase.replace(' ', "");
            let (clock, half) = match compact.strip_suffix("am") {
                Some(clock) => (clock, Some(false)),
                None => match compact.strip_suffix("pm") {
                    Some(clock) => (clock, Some(true)),
                    None => (compact.as_str(), None),
                },
            };
            let (hour, minute) = match clock.split_once(':') {
                Some((hour, minute)) if minute.len() == 2 => {
                    (hour.parse::<u32>().ok()?, minute.parse::<u32>().ok()?)
                }
                Some(_) => return None,
                // A bare number is a time only with am or pm.
                None if half.is_some() => (clock.parse::<u32>().ok()?, 0),
                None => return None,
            };
            let hour = match half {
                Some(_) if !(1..=12).contains(&hour) => return None,
                Some(false) => hour % 12,
                Some(true) => hour % 12 + 12,
                None => hour,
            };
            NaiveTime::from_hms_opt(hour, minute, 0)?
        }
    };
    Some(time.format("%H:%M").to_string())
}

fn weekday(word: &str) -> Option<Weekday> {
    Some(match word {
        "monday" | "mon" => Weekday::Mon,
        "tuesday" | "tue" | "tues" => Weekday::Tue,
        "wednesday" | "wed" => Weekday::Wed,
        "thursday" | "thu" | "thur" | "thurs" => Weekday::Thu,
        "friday" | "fri" => Weekday::Fri,
        "saturday" | "sat" => Weekday::Sat,
        "sunday" | "sun" => Weekday::Sun,
        _ => return None,
    })
}

fn month(word: &str) -> Option<u32> {
    const MONTHS: [&str; 12] = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    let short = word.get(..3)?;
    let index = MONTHS.iter().position(|month| *month == short)?;
    // The whole word must be a spelling of that month: "mar" or "march",
    // not "mark".
    const FULL: [&str; 12] = [
        "january",
        "february",
        "march",
        "april",
        "may",
        "june",
        "july",
        "august",
        "september",
        "october",
        "november",
        "december",
    ];
    (FULL[index].starts_with(word) || word == "sept").then_some(index as u32 + 1)
}

/// The next `day` after today: Monday on a Monday is a week away.
fn next_weekday(today: NaiveDate, day: Weekday) -> NaiveDate {
    let ahead = (7 + i64::from(day.num_days_from_monday())
        - i64::from(today.weekday().num_days_from_monday()))
        % 7;
    today + Duration::days(if ahead == 0 { 7 } else { ahead })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Saturday.
    fn today() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, 5).unwrap()
    }

    fn date(month: u32, day: u32) -> Option<NaiveDate> {
        NaiveDate::from_ymd_opt(2026, month, day)
    }

    #[test]
    fn reads_a_trailing_day_time_and_tags() {
        let parsed = parse_quick("Call the bank tomorrow 9am #errands", today());
        assert_eq!(
            parsed,
            Parsed {
                title: "Call the bank".into(),
                date: date(12, 6),
                time: Some("09:00".into()),
                tags: vec!["errands".into()],
            }
        );
    }

    #[test]
    fn joining_words_go_with_the_date() {
        let parsed = parse_quick("Send report due friday at 5:30 pm", today());
        assert_eq!(parsed.title, "Send report");
        assert_eq!(parsed.date, date(12, 11));
        assert_eq!(parsed.time.as_deref(), Some("17:30"));
    }

    #[test]
    fn a_date_inside_the_title_stays() {
        let parsed = parse_quick("Plan Monday standup", today());
        assert_eq!(parsed.title, "Plan Monday standup");
        assert!(!parsed.found());
    }

    #[test]
    fn the_title_keeps_at_least_one_word() {
        let parsed = parse_quick("Tomorrow", today());
        assert_eq!(parsed.title, "Tomorrow");
        assert_eq!(parsed.date, None);
    }

    #[test]
    fn reads_relative_and_calendar_dates() {
        let on = |text: &str| parse_quick(&format!("Task {text}"), today()).date;
        assert_eq!(on("saturday"), date(12, 12));
        assert_eq!(on("next week"), date(12, 7));
        assert_eq!(on("in 3 days"), date(12, 8));
        assert_eq!(on("in 2 weeks"), date(12, 19));
        assert_eq!(on("24 dec"), date(12, 24));
        assert_eq!(on("march 3"), NaiveDate::from_ymd_opt(2027, 3, 3));
        assert_eq!(on("next month"), NaiveDate::from_ymd_opt(2027, 1, 1));
        assert_eq!(on("mark 3"), None);
    }

    #[test]
    fn reads_clock_times_and_leaves_bare_numbers() {
        let at = |text: &str| parse_quick(&format!("Task {text}"), today()).time;
        assert_eq!(at("14:00").as_deref(), Some("14:00"));
        assert_eq!(at("12am").as_deref(), Some("00:00"));
        assert_eq!(at("noon").as_deref(), Some("12:00"));
        assert_eq!(at("13pm"), None);
        assert_eq!(parse_quick("Read 1984", today()).title, "Read 1984");
        let tonight = parse_quick("Movie tonight", today());
        assert_eq!(
            (tonight.date, tonight.time.as_deref()),
            (date(12, 5), Some("20:00"))
        );
    }
}
