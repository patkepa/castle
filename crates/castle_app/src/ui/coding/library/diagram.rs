//! Describe the graph and draw the same cards. A file card supplies its
//! displayed title only. Never fetch embeds, URLs or custom widget data.
use super::*;
use crate::ui::{canvas::geometry::Rect, ink::Mark, media::svg};
use castle_runtime::{CanvasNode, CanvasNodeKind, JsonCanvas};
use std::fmt::Write;

fn label<'a>(library: &'a AppSnapshot, node: &'a CanvasNode) -> &'a str {
    match node.kind {
        CanvasNodeKind::Group => node.text("label").unwrap_or("Group"),
        CanvasNodeKind::Text => node.text("text").unwrap_or_default(),
        CanvasNodeKind::Link => node.text("url").unwrap_or_default(),
        CanvasNodeKind::File => {
            let path = node.text("file").unwrap_or_default();
            library
                .note_by_source(path.trim_start_matches('/'))
                .map(|n| n.title.as_str())
                .unwrap_or_else(|| path.rsplit(['/', '\\']).next().unwrap_or("File"))
        }
    }
}

fn caption(text: &str, width: i64) -> String {
    let line = text
        .trim_start_matches(['#', ' ', '\n'])
        .lines()
        .next()
        .unwrap_or_default();
    let mut chars = line.chars().filter(|ch| !ch.is_control());
    let mut text = chars
        .by_ref()
        .take((width / 9).clamp(1, 80) as usize)
        .collect::<String>();
    if chars.next().is_some() {
        text.push('…');
    }
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn port(r: Rect, side: Option<&str>, other: Rect) -> (i64, i64) {
    let (x, y) = (r.x + r.width / 2, r.y + r.height / 2);
    let dx = other.x + other.width / 2 - x;
    let dy = other.y + other.height / 2 - y;
    match side {
        Some("top") => (x, r.y),
        Some("bottom") => (x, r.y + r.height),
        Some("left") => (r.x, y),
        Some("right") => (r.x + r.width, y),
        _ if dx.abs() >= dy.abs() => (x + dx.signum() * (r.width / 2), y),
        _ => (x, y + dy.signum() * (r.height / 2)),
    }
}

pub(super) fn snapshot(
    library: &AppSnapshot,
    board: &str,
    data: JsonCanvas,
    selection: bool,
    picture: bool,
) -> Result<CastleContext> {
    let mut title = board_title(board);
    // Keep the attachment ID used by existing chat drafts.
    let mut key = format!("Managed({board:?})");
    if selection {
        ensure!(!data.nodes.is_empty(), "Select the cards again.");
        write!(title, " · {} selected", data.nodes.len()).unwrap();
        write!(
            key,
            "{:?}",
            data.nodes.iter().map(|n| &n.id).collect::<Vec<_>>()
        )
        .unwrap();
    }
    let ink = data
        .extensions
        .get("castleDrawings")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
        .filter_map(Mark::read)
        .collect::<Vec<_>>();
    let bounds = data
        .nodes
        .iter()
        .map(Rect::from)
        .chain(ink.iter().map(Mark::bounds))
        .reduce(Rect::union)
        .context("The canvas is empty.")?;
    let x = bounds.x - 32;
    let y = bounds.y - 32;
    let w = bounds.width + 64;
    let h = bounds.height + 64;
    let scale = (1536. / w.max(h) as f64).min(2.);
    let mut svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{}" height="{}" viewBox="{x} {y} {w} {h}" font-family="Helvetica, sans-serif" font-size="15"><rect x="{x}" y="{y}" width="{w}" height="{h}" fill="#f3f5f8"/><defs><marker id="end" markerWidth="7" markerHeight="7" refX="7" refY="3" orient="auto-start-reverse"><path fill="#354a70" d="M0 0 L7 3 L0 6 Z"/></marker></defs>"##,
        (w as f64 * scale).max(1.),
        (h as f64 * scale).max(1.)
    );
    let mut text = format!(
        "{} cards, {} connections. Bounds are x, y, width, height. File cards are references only.\n",
        data.nodes.len(),
        data.edges.len()
    );
    let by_id = data
        .nodes
        .iter()
        .enumerate()
        .map(|(i, n)| (n.id.as_str(), (i + 1, Rect::from(n))))
        .collect::<HashMap<_, _>>();
    let groups = data
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| n.kind == CanvasNodeKind::Group)
        .map(|(i, n)| (i + 1, Rect::from(n)))
        .collect::<Vec<_>>();
    // Draw frames behind their contents, even if they were added last.
    for group in [true, false] {
        for (i, node) in data
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| (n.kind == CanvasNodeKind::Group) == group)
        {
            let num = i + 1;
            let name = label(library, node);
            let r = Rect::from(node);
            let Rect {
                x,
                y,
                width,
                height,
            } = r;
            write!(text, "#{num} {:?} [{x}, {y}, {width}, {height}]", node.kind).unwrap();
            for &(id, frame) in &groups {
                if id != num && frame.contains(r) {
                    write!(text, " in group #{id}").unwrap();
                }
            }
            writeln!(text, " {name}").unwrap();
            ensure!(
                text.len() <= snapshot::MAX_BYTES,
                "This canvas exceeds 32 KB of text. Select fewer cards."
            );
            if !picture {
                continue;
            }
            let fill = if group { "#e1e9f4" } else { "#ffffff" };
            let line = caption(name, width - 58);
            write!(svg, r##"<rect x="{x}" y="{y}" width="{width}" height="{height}" rx="7" fill="{fill}" stroke="#798baa" stroke-width="2"/><text x="{}" y="{}" fill="#192c49">#{num} {line}</text>"##,x+9,y+22.min(height/2+5)).unwrap();
            for stroke in node
                .properties
                .get("castleDrawings")
                .and_then(|v| v.as_array())
                .into_iter()
                .flatten()
            {
                if stroke.get("anchor").is_none_or(|a| a["type"] == "card")
                    && let Some(mark) = Mark::read(stroke)
                {
                    let mark = mark.moved(|(a, b)| (x as f64 + a, y as f64 + b));
                    mark.write_svg(&mut svg);
                }
            }
        }
    }
    for edge in &data.edges {
        let (from, a) = by_id[edge.from_node.as_str()];
        let (to, b) = by_id[edge.to_node.as_str()];
        let value = |field: &str| edge.properties.get(field).and_then(|v| v.as_str());
        let left = value("fromEnd") == Some("arrow");
        let right = value("toEnd") != Some("none");
        let direction = match (left, right) {
            (true, true) => "↔",
            (true, false) => "←",
            (false, true) => "→",
            _ => "—",
        };
        let name = value("label").unwrap_or_default();
        writeln!(text, "#{from} {direction} #{to} {name}").unwrap();
        ensure!(
            text.len() <= snapshot::MAX_BYTES,
            "This canvas exceeds 32 KB of text. Select fewer cards."
        );
        if !picture {
            continue;
        }
        let (x1, y1) = port(a, value("fromSide"), b);
        let (x2, y2) = port(b, value("toSide"), a);
        let start = if left { "url(#end)" } else { "none" };
        let end = if right { "url(#end)" } else { "none" };
        write!(svg, r##"<path d="M{x1} {y1} L{x2} {y2}" stroke="#354a70" stroke-width="3" marker-start="{start}" marker-end="{end}"/><text x="{}" y="{}" text-anchor="middle" fill="#20375a" stroke="#f3f5f8" stroke-width="5" paint-order="stroke">{}</text>"##, (x1+x2)/2,(y1+y2)/2-5,caption(name,240)).unwrap();
    }
    let context = snapshot::build(library, &key, ContextKind::Canvas, &title, text);
    if !picture {
        ensure!(
            !data.nodes.is_empty(),
            "Choose a canvas with cards. Drawings stay on this device."
        );
        return Ok(context);
    }
    for stroke in ink {
        stroke.write_svg(&mut svg);
    }
    svg.push_str("</svg>");
    let picture = svg::diagram_png(&svg)?;
    Ok(context.with_diagram(&picture))
}
