use serde_yaml::Mapping;

/// Shared by the service and a note with uncommitted typing. If the normal
/// line merge cannot separate two edits, accept disjoint spans of a line
/// in the body only. Never combine fragments of a frontmatter field.
pub fn merge_markdown(base: &str, local: &str, remote: &str) -> Option<String> {
    let merged = merge(base, local, remote, false).or_else(|| {
        let body = |s: &str| split(s).map_or(0, |(_, body, _)| s.len() - body.len());
        let start = body(base);
        if [local, remote]
            .iter()
            .any(|text| body(text) != start || !text.starts_with(&base[..start]))
        {
            return None;
        }
        let edit = |s: &str| {
            let prefix = base
                .bytes()
                .zip(s.bytes())
                .take_while(|(a, b)| a == b)
                .count();
            let from = base.floor_char_boundary(prefix);
            let suffix = base[from..]
                .bytes()
                .rev()
                .zip(s[from..].bytes().rev())
                .take_while(|(a, b)| a == b)
                .count();
            let to = base.ceil_char_boundary(base.len() - suffix);
            (from, to, s[from..s.len() - (base.len() - to)].to_owned())
        };
        let mut edits = [edit(local), edit(remote)];
        edits.sort_by_key(|e| e.0);
        let [(a, b, first), (c, d, second)] = edits;
        if a < start
            || b >= c
            || base[a..d].contains('\n')
            || first.contains('\n')
            || second.contains('\n')
        {
            return None;
        }
        Some(format!(
            "{}{first}{}{second}{}",
            &base[..a],
            &base[b..c],
            &base[d..]
        ))
    })?;
    (merged.len() <= super::MAX_DOCUMENT_BYTES).then_some(merged)
}

#[test]
fn shared_paragraph_combines_separate_utf8_edits_and_rejects_overlap() {
    assert_eq!(
        merge_markdown("Łódź on Monday", "Gdańsk on Monday", "Łódź on Friday").as_deref(),
        Some("Gdańsk on Friday")
    );
    assert_eq!(merge_markdown("hi", "hi!", "hi?"), None);
    assert_eq!(
        merge_markdown(
            "---\ntitle: abcd\n---\n",
            "---\ntitle: Abcd\n---\n",
            "---\ntitle: abcD\n---\n"
        ),
        None
    );
}

/// Split frontmatter only at a complete delimiter line, preserving the original
/// spelling and newline style whenever the ordinary line merge succeeds.
fn split(source: &str) -> Option<(&str, &str, &str)> {
    let mut lines = source.split_inclusive('\n');
    let open = lines.next()?;
    if open
        .trim_start_matches('\u{feff}')
        .trim_end_matches(['\r', '\n'])
        != "---"
    {
        return None;
    }
    let mut end = open.len();
    for line in lines {
        if matches!(line.trim_end_matches(['\r', '\n']), "---" | "...") {
            return Some((&source[open.len()..end], &source[end + line.len()..], open));
        }
        end += line.len();
    }
    None
}

fn valid_schedule(fields: &Mapping) -> bool {
    let value = |key: &str| {
        fields
            .get(key)
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
    };
    castle_contracts::validate_calendar_schedule(
        value("date"),
        value("start"),
        value("end"),
        value("end_date"),
        value("recurrence"),
        value("repeat_until"),
    )
    .is_ok()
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
    let kind = merged.get("type").and_then(|v| v.as_str());
    if kind == Some("calendar_event") && !valid_schedule(&merged) {
        if !prefer_local || !valid_schedule(&l) {
            return None;
        }
        for key in [
            "date",
            "start",
            "end",
            "end_date",
            "recurrence",
            "repeat_until",
            "timezone",
        ] {
            if let Some(value) = l.get(key) {
                merged.insert(key.into(), value.clone());
            } else {
                merged.remove(key);
            }
        }
    } else if kind == Some("task") {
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
    let closing = opening.trim_start_matches('\u{feff}');
    Some(format!("{opening}{header}{closing}{body}"))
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
    fn incompatible_calendar_edits_require_a_schedule_choice() {
        let base = "---\ntype: calendar_event\ndate: '2026-03-01'\nstart: '09:00'\nend: '11:00'\nrecurrence: weekly\n---\n# Event\n";
        for (one, two) in [
            (
                base.replace("09:00", "10:00"),
                base.replace("11:00", "10:00"),
            ),
            (
                base.replace("03-01", "03-03"),
                base.replace("end:", "end_date: '2026-03-02'\nend:"),
            ),
            (
                base.replace("end: '11:00'\n", ""),
                base.replace("end:", "end_date: '2026-03-02'\nend:"),
            ),
            (
                base.replace("recurrence: weekly\n", ""),
                base.replace("end:", "repeat_until: '2026-03-02'\nend:"),
            ),
            (
                base.replace("03-01", "03-03"),
                base.replace("end:", "repeat_until: '2026-03-02'\nend:"),
            ),
        ] {
            let two = two.replace("# Event", "# Revised");
            assert!(merge(base, &one, &two, false).is_none());
            for (chosen, other) in [(&one, &two), (&two, &one)] {
                let result = merge(base, chosen, other, true).unwrap();
                let header =
                    |s: &str| serde_yaml::from_str::<Mapping>(split(s).unwrap().0).unwrap();
                assert_eq!(header(&result), header(chosen));
                assert!(result.ends_with("# Revised\n"));
            }
        }
        let overnight = base.replace("11:00", "01:00");
        let later = base.replace("09:00", "10:00");
        assert!(merge(base, &later, &overnight, false).is_some());
    }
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
