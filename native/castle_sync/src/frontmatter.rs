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

pub(super) fn merge(base: &str, local: &str, remote: &str) -> Option<String> {
    let parsed = (split(base), split(local), split(remote));
    let (Some((bh, bb, opening)), Some((lh, lb, _)), Some((rh, rb, _))) = parsed else {
        return super::merge_text(base, local, remote);
    };
    let (b, l, r) = (
        serde_yaml::from_str::<Mapping>(bh).ok()?,
        serde_yaml::from_str::<Mapping>(lh).ok()?,
        serde_yaml::from_str::<Mapping>(rh).ok()?,
    );
    let mut merged = Mapping::new();
    for key in b.keys().chain(l.keys()).chain(r.keys()) {
        if let Some(value) = super::field(&b.get(key), &l.get(key), &r.get(key))? {
            merged.insert(key.clone(), value.clone());
        }
    }
    let body = super::merge_text(bb, lb, rb)?;
    let header = match super::merge_text(bh, lh, rh) {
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
