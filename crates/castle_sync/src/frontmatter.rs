use serde_yaml::Mapping;

/// Split frontmatter only at a complete delimiter line, preserving the original
/// spelling and newline style whenever the ordinary line merge succeeds.
fn split(source: &str) -> Option<(&str, &str, &str)> {
    let mut lines = source.split_inclusive('\n');
    let open = lines.next()?;
    if open.trim_end_matches(['\r', '\n']) != "---" {
        return None;
    }
    let mut end = open.len();
    for line in lines {
        if line.trim_end_matches(['\r', '\n']) == "---" {
            return Some((&source[open.len()..end], &source[end + line.len()..], open));
        }
        end += line.len();
    }
    None
}

pub(super) fn merge(base: &str, local: &str, remote: &str, prefer_local: bool) -> Option<String> {
    let parsed = (split(base), split(local), split(remote));
    let (Some((bh, bb, opening)), Some((lh, lb, _)), Some((rh, rb, _))) = parsed else {
        return super::merge_lines(base, local, remote, prefer_local);
    };
    let (b, l, r) = (
        serde_yaml::from_str::<Mapping>(bh).ok()?,
        serde_yaml::from_str::<Mapping>(lh).ok()?,
        serde_yaml::from_str::<Mapping>(rh).ok()?,
    );
    let mut merged = Mapping::new();
    for key in b.keys().chain(l.keys()).chain(r.keys()) {
        if let Some(value) = super::field(&b.get(key), &l.get(key), &r.get(key))
            .or_else(|| prefer_local.then(|| l.get(key)))?
        {
            merged.insert(key.clone(), value.clone());
        }
    }
    // Both sides may be valid individually while their combination isn't.
    // On review take the whole affected pair from the chosen side, keeping
    // independent edits such as the title from the other side.
    if merged.get("type").and_then(|v| v.as_str()) == Some("task") {
        for (dependent, required, valid) in [
            ("due_time", "due_date", merged.contains_key("due_date")),
            ("recurrence", "due_date", merged.contains_key("due_date")),
            (
                "reminder_minutes",
                "due_date",
                merged.contains_key("due_date"),
            ),
            (
                "completed_at",
                "status",
                merged.get("status").and_then(|v| v.as_str()) == Some("done"),
            ),
        ] {
            if merged.contains_key(dependent) && !valid {
                if !prefer_local {
                    return None;
                }
                for key in [dependent, required] {
                    if let Some(value) = l.get(key) {
                        merged.insert(key.into(), value.clone());
                    } else {
                        merged.remove(key);
                    }
                }
            }
        }
    }
    let body = super::merge_lines(bb, lb, rb, prefer_local)?;
    let header = match super::merge_lines(bh, lh, rh, prefer_local) {
        Some(text) if serde_yaml::from_str::<Mapping>(&text).ok().as_ref() == Some(&merged) => text,
        _ => {
            // A reserialized header cannot preserve comments. Keep both versions
            // for review in that case.
            if [bh, lh, rh].iter().any(|text| text.contains('#')) {
                return None;
            }
            // The core reader treats a bare YYYY-MM-DD as a timestamp.
            // YAML serialization can lose the quotes on a date-only string.
            let yaml = serde_yaml::to_string(&merged).ok()?;
            let yaml = yaml
                .split_inclusive('\n')
                .map(|line| {
                    if let Some((key, value)) = line.trim_end().split_once(": ")
                        && value.len() == 10
                        && value.as_bytes()[4] == b'-'
                        && value.as_bytes()[7] == b'-'
                        && value.bytes().all(|b| b.is_ascii_digit() || b == b'-')
                        && merged.get(key).and_then(|v| v.as_str()) == Some(value)
                    {
                        return format!("{key}: \"{value}\"\n");
                    }
                    line.to_owned()
                })
                .collect::<String>();
            if opening.ends_with("\r\n") {
                yaml.replace('\n', "\r\n")
            } else {
                yaml
            }
        }
    };
    Some(format!("{opening}{header}{opening}{body}"))
}
pub(super) fn task_id(source: &str) -> Option<String> {
    let (header, _, _) = split(source)?;
    let fields = serde_yaml::from_str::<Mapping>(header).ok()?;
    (fields.get("type")?.as_str()? == "task")
        .then(|| fields.get("id")?.as_str().map(str::to_owned))?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resolving_a_time_without_a_date_uses_the_chosen_schedule() {
        let base = "---\ntype: task\nid: a\nstatus: todo\ndue_date: '2026-12-23'\n---\n";
        let cleared = base.replace("due_date: '2026-12-23'\n", "description: updated\n");
        let timed = base.replace("status: todo", "status: todo\ndue_time: '09:00'");
        for (first, second) in [(&cleared, &timed), (&timed, &cleared)] {
            assert!(merge(base, first, second, false).is_none());
            let chosen = merge(base, first, second, true).unwrap();
            assert_eq!(chosen.contains("due_time:"), first == &timed);
            assert_eq!(chosen.contains("due_date:"), first == &timed);
            assert!(!chosen.contains("due_date: 2026"));
            assert!(chosen.contains("description: updated"));
        }
    }
    #[test]
    fn chosen_conflict_value_retains_changes_to_other_fields() {
        let base = "---\ntype: task\nid: a\nstatus: todo\ndescription: first\n---\n";
        let local = base.replace("todo", "done").replace("first", "revised");
        let remote = base
            .replace("todo", "blocked")
            .replace("id: a", "id: a\nestimate_minutes: 20");
        assert!(merge(base, &local, &remote, false).is_none());
        let resolved = merge(base, &local, &remote, true).unwrap();
        assert!(resolved.contains("status: done"));
        assert!(resolved.contains("description: revised"));
        assert!(resolved.contains("estimate_minutes: 20"));
    }
}
