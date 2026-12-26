//! Drawing files merge stroke by stroke, and their path says which they are.

use crate::digest;
use serde_json::{Map, Value};

const FOLDER: &str = "castle-drawings";

pub fn is_drawing(path: &str) -> bool {
    path.strip_prefix(FOLDER)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// Two devices that start the same drawing file offline have to mean the same
/// entry, so its identity is not random like that of other files.
pub fn drawing_identity(path: &str) -> Option<String> {
    is_drawing(path).then(|| {
        let mut identity = digest(path.as_bytes());
        identity.truncate(32);
        identity
    })
}

fn parse(source: &str) -> Option<Map<String, Value>> {
    match serde_json::from_str(source).ok()? {
        Value::Object(page) if page.get("strokes").is_some_and(Value::is_array) => Some(page),
        _ => None,
    }
}

fn strokes(page: &mut Map<String, Value>) -> Vec<Value> {
    match page.remove("strokes") {
        Some(Value::Array(strokes)) => strokes,
        _ => Vec::new(),
    }
}

/// Keeps what either side has drawn. A stroke that one side erased is gone,
/// and one that both have changed is as the local side has it.
pub(crate) fn merge(base: Option<&str>, local: &str, remote: &str) -> Option<String> {
    let mut base = base.map_or_else(|| Some(Map::new()), parse)?;
    let (mut local, mut remote) = (parse(local)?, parse(remote)?);
    let [old, ours, theirs] = [&mut base, &mut local, &mut remote].map(strokes);
    fn find<'a>(strokes: &'a [Value], stroke: &Value) -> Option<&'a Value> {
        strokes.iter().find(|other| match stroke.get("id") {
            Some(id) => other.get("id") == Some(id),
            None => *other == stroke,
        })
    }
    let mut merged = Vec::new();
    for stroke in &theirs {
        match (find(&old, stroke), find(&ours, stroke)) {
            (Some(_), None) => {}
            (Some(before), Some(mine)) if mine != before => merged.push(mine.clone()),
            _ => merged.push(stroke.clone()),
        }
    }
    let added = ours
        .into_iter()
        .filter(|stroke| find(&old, stroke).is_none() && find(&theirs, stroke).is_none());
    merged.extend(added);
    for (key, value) in local {
        if base.get(&key) != Some(&value) {
            remote.insert(key, value);
        }
    }
    remote.insert("strokes".into(), Value::Array(merged));
    Some(format!(
        "{}\n",
        serde_json::to_string_pretty(&Value::Object(remote)).ok()?
    ))
}

#[cfg(test)]
mod tests {
    use crate::{Content, Entry, reconcile};
    use serde_json::{Value, json};

    fn stroke(id: &str, points: &str) -> Value {
        json!({"id": id, "points": points})
    }

    fn page(strokes: &[Value]) -> Option<Entry> {
        let source = json!({"strokes": strokes});
        text("castle-drawings/calendar/2026-12.json", source.to_string())
    }

    fn text(path: &str, source: String) -> Option<Entry> {
        Some(Entry {
            path: path.into(),
            content: Content::Text { source },
        })
    }

    fn strokes(entry: Option<Option<Entry>>) -> Vec<Value> {
        let Content::Text { source } = entry.unwrap().unwrap().content else {
            panic!("not text");
        };
        let page: Value = serde_json::from_str(&source).unwrap();
        page["strokes"].as_array().unwrap().clone()
    }

    #[test]
    fn strokes_added_on_both_sides_are_kept_and_erasing_wins() {
        let [a, b, c, d] = ["a", "b", "c", "d"].map(|id| stroke(id, "0,0"));
        let moved = stroke("a", "9,9");
        let base = page(&[a.clone(), b.clone()]);
        let local = page(&[a.clone(), b.clone(), c.clone()]);
        let remote = page(&[b.clone(), d.clone()]);
        let kept = [b.clone(), d.clone(), c.clone()];
        assert_eq!(strokes(reconcile(&base, &local, &remote)), kept);
        // Erased on one device and moved on the other.
        let local = page(&[moved.clone(), b.clone()]);
        assert_eq!(strokes(reconcile(&base, &local, &remote)), [b.clone(), d]);
        // Moved on one device while the other draws.
        let remote = page(&[a, b.clone(), c.clone()]);
        assert_eq!(strokes(reconcile(&base, &local, &remote)), [moved, b, c]);
    }

    #[test]
    fn a_file_started_on_both_devices_holds_both_drawings() {
        let (a, b) = (stroke("a", "0,0"), stroke("b", "1,1"));
        let merged = reconcile(
            &None,
            &page(std::slice::from_ref(&b)),
            &page(std::slice::from_ref(&a)),
        );
        assert_eq!(strokes(merged), [a, b]);
    }

    #[test]
    fn a_drawing_made_while_its_file_was_removed_is_kept() {
        let base = page(&[stroke("a", "0,0")]);
        let drawn = page(&[stroke("a", "0,0"), stroke("b", "1,1")]);
        assert_eq!(reconcile(&base, &drawn, &None), Some(drawn.clone()));
        assert_eq!(reconcile(&base, &None, &drawn), Some(drawn));
    }

    #[test]
    fn other_files_and_damaged_drawings_still_ask() {
        let note = |source: &str| text("notes/a.md", source.into());
        assert_eq!(reconcile(&None, &note("a"), &note("b")), None);
        let damaged = text("castle-drawings/calendar/2026-12.json", "{".into());
        assert_eq!(reconcile(&None, &damaged, &page(&[])), None);
    }
}
