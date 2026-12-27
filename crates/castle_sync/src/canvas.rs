//! Reconcile JSON Canvas by identity, never by individual coordinates.
//! Cards, edges and strokes are atomic. Card ink has its own identities.
use serde_json::Value;
use std::collections::{HashMap, HashSet};

const INK: &str = "castleDrawings";

fn take(object: &mut Value, key: &str) -> Option<Vec<Value>> {
    match object.as_object_mut()?.remove(key) {
        Some(Value::Array(items)) => Some(items),
        None => Some(Vec::new()),
        _ => None,
    }
}

fn id(item: &Value) -> Option<&str> {
    item.get("id")?.as_str().filter(|s| !s.is_empty())
}

fn index(items: &[Value]) -> Option<HashMap<&str, &Value>> {
    let mut by_id = HashMap::new();
    for item in items {
        if by_id.insert(id(item)?, item).is_some() {
            return None;
        }
    }
    Some(by_id)
}

fn items([base, local, remote]: [Vec<Value>; 3], cards: bool) -> Option<Vec<Value>> {
    if local == base {
        return Some(remote);
    }
    if remote == base || local == remote {
        return Some(local);
    }
    let (b, l, r) = (index(&base)?, index(&local)?, index(&remote)?);
    // Keep the accepted stacking order, then append independent additions.
    // Ask for review if either side also restacked existing objects.
    for (side, present) in [(&local, &l), (&remote, &r)] {
        let surviving = base
            .iter()
            .filter_map(id)
            .filter(|key| present.contains_key(key));
        let existing = side.iter().filter_map(id).filter(|key| b.contains_key(key));
        if !surviving.eq(existing) {
            return None;
        }
    }
    let mut merged = Vec::new();
    let additions = local
        .iter()
        .filter_map(id)
        .filter(|key| !r.contains_key(key));
    for key in remote.iter().filter_map(id).chain(additions) {
        let (old, mine, theirs) = (
            b.get(key).copied(),
            l.get(key).copied(),
            r.get(key).copied(),
        );
        if let Some(agreed) = super::field(&old, &mine, &theirs) {
            merged.extend(agreed.cloned());
        } else if cards {
            merged.push(with_ink([old?.clone(), mine?.clone(), theirs?.clone()])?);
        } else {
            return None;
        }
    }
    Some(merged)
}

fn with_ink(mut versions: [Value; 3]) -> Option<Value> {
    let [base, local, remote] = &mut versions;
    let strokes = items(
        [take(base, INK)?, take(local, INK)?, take(remote, INK)?],
        false,
    )?;
    let mut merged = super::field(base, local, remote)?;
    if !strokes.is_empty() {
        merged[INK] = Value::Array(strokes);
    }
    Some(merged)
}

/// Used at the server and to rebase an open board's unsaved edits.
pub fn merge_canvas(mut base: Value, mut local: Value, mut remote: Value) -> Option<Value> {
    let mut collection = |key| {
        Some([
            take(&mut base, key)?,
            take(&mut local, key)?,
            take(&mut remote, key)?,
        ])
    };
    let nodes = items(collection("nodes")?, true)?;
    let edges = items(collection("edges")?, false)?;
    if nodes.len() + edges.len() > 10_000 {
        return None;
    }
    let ids = nodes.iter().map(id).collect::<Option<HashSet<_>>>()?;
    if ids.len() != nodes.len() || index(&edges)?.len() != edges.len() {
        return None;
    }
    for edge in &edges {
        for key in ["fromNode", "toNode"] {
            if !ids.contains(edge[key].as_str()?) {
                return None;
            }
        }
    }
    let mut merged = with_ink([base, local, remote])?;
    merged["nodes"] = Value::Array(nodes);
    merged["edges"] = Value::Array(edges);
    Some(merged)
}

pub(super) fn reconcile(base: &str, local: &str, remote: &str) -> Option<String> {
    let merged = merge_canvas(
        serde_json::from_str(base).ok()?,
        serde_json::from_str(local).ok()?,
        serde_json::from_str(remote).ok()?,
    )?;
    let text = format!("{}\n", serde_json::to_string_pretty(&merged).ok()?);
    (text.len() <= 8 * 1024 * 1024).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn concurrent_ink_keeps_both_additions_and_an_erasure_on_cards_and_boards() {
        let board = |strokes: Value| {
            json!({
                "nodes": [{"id":"a","castleElement":{"version":1},"castleDrawings":strokes}],
                "edges": [], "castleDrawings":strokes, "metadata":"intact"
            })
        };
        let old = board(json!([{"id":"erased"}]));
        let local = board(json!([{"id":"local"}]));
        let remote = board(json!([{"id":"erased"},{"id":"remote"}]));
        assert_eq!(
            merge_canvas(old, local, remote),
            Some(board(json!([{"id":"remote"},{"id":"local"}])))
        );
    }

    #[test]
    fn concurrent_card_changes_preserve_units_and_dangling_edges_require_review() {
        let base = json!({"nodes":[{"id":"a","x":1,"y":1},{"id":"b"}],"edges":[]});
        let mut local = base.clone();
        local["nodes"][0]["x"] = json!(2);
        let mut remote = base.clone();
        remote["nodes"][0]["y"] = json!(3);
        assert!(merge_canvas(base.clone(), local.clone(), remote).is_none());
        let mut remote = base.clone();
        remote["nodes"][1]["text"] = json!("hello");
        let merged = merge_canvas(base.clone(), local, remote).unwrap();
        assert_eq!(merged["nodes"][0]["x"], 2);
        assert_eq!(merged["nodes"][1]["text"], "hello");
        let mut local = base.clone();
        local["nodes"].as_array_mut().unwrap().pop();
        let mut remote = base.clone();
        remote["edges"] = json!([{"id":"edge","fromNode":"a","toNode":"b"}]);
        assert!(merge_canvas(base, local, remote).is_none());
    }
}
