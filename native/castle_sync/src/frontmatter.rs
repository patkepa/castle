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
    let body = super::merge_lines(bb, lb, rb, prefer_local)?;
    let header = match super::merge_lines(bh, lh, rh, prefer_local) {
        Some(text) if serde_yaml::from_str::<Mapping>(&text).ok().as_ref() == Some(&merged) => text,
        _ => {
            // A reserialized header cannot preserve comments. Keep both versions
            // for review in that case.
            if [bh, lh, rh].iter().any(|text| text.contains('#')) {
                return None;
            }
            let yaml = serde_yaml::to_string(&merged).ok()?;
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
