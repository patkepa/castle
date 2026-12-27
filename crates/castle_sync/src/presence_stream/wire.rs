//! castle-presence/2. These prost definitions are the schema. Keep tags and
//! enum values stable. Indices always refer to the preceding frame on this
//! ordered stream, never to a local UI sample or another subscriber.
use super::Snapshot;
use crate::{InkKind, LivePeer, LiveStroke, LiveView, NoteCaret, PresencePage};
use anyhow::{Context, Result, ensure};
use prost::{Message, Oneof};
use std::sync::Arc;

#[derive(Clone, Message)]
struct Page {
    // Includes zero so an empty project still has a nonempty frame.
    #[prost(uint64, required, tag = "1")]
    version: u64,
    #[prost(message, repeated, tag = "2")]
    peers: Vec<Peer>,
}

#[derive(Clone, Message)]
struct Peer {
    #[prost(oneof = "Identity", tags = "1, 2")]
    identity: Option<Identity>,
    /// Absent only for an unchanged peer.
    #[prost(message, optional, tag = "3")]
    view: Option<View>,
}

#[derive(Clone, Oneof)]
enum Identity {
    #[prost(message, tag = "1")]
    New(Device),
    #[prost(uint32, tag = "2")]
    Previous(u32),
}

#[derive(Clone, Message)]
struct Device {
    #[prost(string, tag = "1")]
    id: String,
    #[prost(string, tag = "2")]
    label: String,
    #[prost(string, optional, tag = "3")]
    device: Option<String>,
}

#[derive(Clone, Message)]
struct View {
    #[prost(oneof = "Kind", tags = "1, 2, 3")]
    kind: Option<Kind>,
}

#[derive(Clone, Oneof)]
enum Kind {
    #[prost(message, tag = "1")]
    Canvas(Canvas),
    #[prost(message, tag = "2")]
    Note(Note),
    #[prost(enumeration = "Location", tag = "3")]
    Location(i32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, prost::Enumeration)]
#[repr(i32)]
enum Location {
    Away = 0,
    Library = 1,
    Tasks = 2,
    Calendar = 3,
    Sheets = 4,
    People = 5,
    Project = 6,
}

#[derive(Clone, Message)]
struct Note {
    #[prost(string, tag = "1")]
    id: String,
    #[prost(message, optional, tag = "2")]
    caret: Option<Caret>,
}

#[derive(Clone, Message)]
struct Caret {
    #[prost(uint64, tag = "1")]
    block: u64,
    #[prost(message, optional, tag = "2")]
    cell: Option<Cell>,
    #[prost(uint64, tag = "3")]
    offset: u64,
    #[prost(bool, tag = "4")]
    upstream: bool,
}

#[derive(Clone, Message)]
struct Cell {
    #[prost(uint64, tag = "1")]
    row: u64,
    #[prost(uint64, tag = "2")]
    column: u64,
}

#[derive(Clone, Message)]
struct Canvas {
    /// Empty reuses the same board. A nonempty path starts a new baseline.
    #[prost(string, tag = "1")]
    path: String,
    #[prost(message, optional, tag = "2")]
    cursor: Option<Point>,
    /// Complete ordered list, including any previews kept after pen-up.
    #[prost(message, repeated, tag = "3")]
    ink: Vec<Stroke>,
    /// While drawing the last sample already carries the cursor position.
    #[prost(bool, tag = "4")]
    at_tip: bool,
}

#[derive(Clone, Message)]
struct Point {
    #[prost(double, tag = "1")]
    x: f64,
    #[prost(double, tag = "2")]
    y: f64,
}

#[derive(Clone, Message)]
struct Stroke {
    #[prost(oneof = "Source", tags = "1, 2")]
    source: Option<Source>,
    /// Retain this many points and nibs, then replace the entire suffix.
    #[prost(uint32, tag = "3")]
    keep: u32,
    /// Board samples are rounded to hundredths by the drawing tool.
    #[prost(sint64, repeated, packed = "true", tag = "4")]
    hundredths: Vec<i64>,
    #[prost(bytes, tag = "5")]
    nibs: Vec<u8>,
    /// Lossless fallback for coordinates outside that grid.
    #[prost(double, repeated, packed = "true", tag = "6")]
    exact: Vec<f64>,
}

#[derive(Clone, Oneof)]
enum Source {
    #[prost(message, tag = "1")]
    New(Style),
    #[prost(uint32, tag = "2")]
    Previous(u32),
}

#[derive(Clone, Message)]
struct Style {
    #[prost(string, tag = "1")]
    id: String,
    #[prost(enumeration = "InkKind", required, tag = "2")]
    kind: i32,
    #[prost(uint32, tag = "3")]
    color: u32,
    #[prost(double, tag = "4")]
    width: f64,
}

impl Stroke {
    fn delta(mark: &Arc<LiveStroke>, previous: &[Arc<LiveStroke>]) -> Self {
        let base = previous.iter().enumerate().find(|(_, old)| {
            old.id == mark.id
                && old.kind == mark.kind
                && old.color == mark.color
                && old.width == mark.width
                && old.nibs.is_empty() == mark.nibs.is_empty()
        });
        let (source, keep) = if let Some((index, old)) = base {
            // UIKit can revise earlier pressure estimates. Match both
            // channels so a correction replaces the right part of the line.
            let keep = if Arc::ptr_eq(old, mark) {
                mark.points.len()
            } else {
                (0..old.points.len().min(mark.points.len()))
                    .take_while(|&i| {
                        old.points[i] == mark.points[i] && old.nibs.get(i) == mark.nibs.get(i)
                    })
                    .count()
            };
            (Source::Previous(index as u32), keep)
        } else {
            (
                Source::New(Style {
                    id: mark.id.clone(),
                    kind: mark.kind as i32,
                    color: mark.color,
                    width: mark.width,
                }),
                0,
            )
        };
        let xy = mark.points[keep..].iter().flat_map(|&(x, y)| [x, y]);
        let compact: Option<Vec<_>> = xy.clone().map(LiveStroke::hundredths).collect();
        let (hundredths, exact) = match compact {
            Some(data) => (data, Vec::new()),
            None => (Vec::new(), xy.collect()),
        };
        Self {
            source: Some(source),
            keep: keep as u32,
            hundredths,
            exact,
            nibs: mark
                .nibs
                .get(keep..)
                .unwrap_or_default()
                .as_flattened()
                .to_vec(),
        }
    }

    fn apply(self, previous: &[Arc<LiveStroke>]) -> Result<Arc<LiveStroke>> {
        let keep = self.keep as usize;
        ensure!(
            self.exact.is_empty() || self.hundredths.is_empty(),
            "Ambiguous stroke coordinates"
        );
        let len = self.hundredths.len() + self.exact.len();
        ensure!(
            len.is_multiple_of(2)
                && keep <= LiveStroke::MAX_POINTS
                && keep + len / 2 <= LiveStroke::MAX_POINTS,
            "Invalid point count"
        );
        ensure!(
            self.nibs.is_empty() || self.nibs.len() == len,
            "Invalid nib count"
        );
        let count = keep + len / 2;
        let mut mark = match self.source.context("Missing stroke source")? {
            Source::New(style) => {
                ensure!(keep == 0, "New stroke cannot retain points");
                LiveStroke {
                    id: style.id,
                    kind: InkKind::try_from(style.kind)?,
                    color: style.color,
                    width: style.width,
                    points: Vec::with_capacity(count),
                    nibs: Vec::with_capacity(self.nibs.len() / 2),
                }
            }
            Source::Previous(index) => {
                let old = previous
                    .get(index as usize)
                    .context("Missing previous stroke")?;
                ensure!(keep <= old.points.len(), "Missing stroke prefix");
                if keep == old.points.len() && len == 0 {
                    return Ok(old.clone());
                }
                let mut points = Vec::with_capacity(count);
                points.extend_from_slice(&old.points[..keep]);
                let mut nibs = Vec::new();
                if !old.nibs.is_empty() {
                    nibs.reserve_exact(count);
                    nibs.extend_from_slice(&old.nibs[..keep]);
                }
                LiveStroke {
                    id: old.id.clone(),
                    kind: old.kind,
                    color: old.color,
                    width: old.width,
                    points,
                    nibs,
                }
            }
        };
        mark.points.extend(
            self.hundredths
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&[x, y]| (x as f64 / 100., y as f64 / 100.)),
        );
        mark.points
            .extend(self.exact.as_chunks::<2>().0.iter().map(|&[x, y]| (x, y)));
        mark.nibs.extend_from_slice(self.nibs.as_chunks::<2>().0);
        Ok(Arc::new(mark))
    }
}

impl View {
    fn delta(view: Option<&LiveView>, previous: Option<&LiveView>) -> Self {
        let kind = match view {
            Some(LiveView::Canvas { path, cursor, ink }) => {
                let (path, old) = match previous {
                    Some(LiveView::Canvas {
                        path: same, ink, ..
                    }) if same == path => (String::new(), ink.as_slice()),
                    _ => (path.clone(), &[][..]),
                };
                let tip = ink.last().and_then(|s| s.points.last());
                let at_tip = cursor.is_some() && cursor.as_ref() == tip;
                Kind::Canvas(Canvas {
                    path,
                    at_tip,
                    cursor: cursor.filter(|_| !at_tip).map(|(x, y)| Point { x, y }),
                    ink: ink.iter().map(|mark| Stroke::delta(mark, old)).collect(),
                })
            }
            Some(LiveView::Note { id, caret }) => Kind::Note(Note {
                id: id.clone(),
                caret: caret.map(|c| Caret {
                    block: c.block as u64,
                    cell: c.cell.map(|(row, column)| Cell {
                        row: row as u64,
                        column: column as u64,
                    }),
                    offset: c.offset as u64,
                    upstream: c.upstream,
                }),
            }),
            Some(LiveView::Library) => Kind::Location(Location::Library as i32),
            Some(LiveView::Tasks) => Kind::Location(Location::Tasks as i32),
            Some(LiveView::Calendar) => Kind::Location(Location::Calendar as i32),
            Some(LiveView::Sheets) => Kind::Location(Location::Sheets as i32),
            Some(LiveView::People) => Kind::Location(Location::People as i32),
            Some(LiveView::Project) => Kind::Location(Location::Project as i32),
            None => Kind::Location(Location::Away as i32),
        };
        Self { kind: Some(kind) }
    }

    fn apply(self, previous: Option<&LiveView>) -> Result<Option<LiveView>> {
        let view = match self.kind.context("Missing view")? {
            Kind::Canvas(board) => {
                ensure!(
                    board.ink.len() <= LiveStroke::MAX_STROKES,
                    "Too many strokes"
                );
                let (path, old) = if board.path.is_empty() {
                    let Some(LiveView::Canvas { path, ink, .. }) = previous else {
                        anyhow::bail!("Missing previous canvas")
                    };
                    (path.clone(), ink.as_slice())
                } else {
                    (board.path, &[][..])
                };
                let ink = board
                    .ink
                    .into_iter()
                    .map(|stroke| stroke.apply(old))
                    .collect::<Result<Vec<_>>>()?;
                let cursor = if board.at_tip {
                    ensure!(board.cursor.is_none(), "Ambiguous cursor position");
                    Some(
                        *ink.last()
                            .and_then(|s| s.points.last())
                            .context("Missing pen tip")?,
                    )
                } else {
                    board.cursor.map(|p| (p.x, p.y))
                };
                LiveView::Canvas { path, cursor, ink }
            }
            Kind::Note(note) => LiveView::Note {
                id: note.id,
                caret: note
                    .caret
                    .map(|c| -> Result<_> {
                        Ok(NoteCaret {
                            block: c.block.try_into()?,
                            cell: match c.cell {
                                Some(cell) => Some((cell.row.try_into()?, cell.column.try_into()?)),
                                None => None,
                            },
                            offset: c.offset.try_into()?,
                            upstream: c.upstream,
                        })
                    })
                    .transpose()?,
            },
            Kind::Location(n) => match Location::try_from(n)? {
                Location::Away => return Ok(None),
                Location::Library => LiveView::Library,
                Location::Tasks => LiveView::Tasks,
                Location::Calendar => LiveView::Calendar,
                Location::Sheets => LiveView::Sheets,
                Location::People => LiveView::People,
                Location::Project => LiveView::Project,
            },
        };
        ensure!(view.valid(), "Invalid presence view");
        Ok(Some(view))
    }
}

impl Snapshot for Option<LiveView> {
    const LIMIT: usize = super::VIEW_LIMIT;

    fn protobuf(&self, previous: Option<&Self>) -> Vec<u8> {
        View::delta(self.as_ref(), previous.and_then(Option::as_ref)).encode_to_vec()
    }

    fn from_protobuf(bytes: &[u8], previous: Option<&Self>) -> Result<Self> {
        View::decode(bytes)?.apply(previous.and_then(Option::as_ref))
    }
}

impl Peer {
    fn delta(peer: &LivePeer, previous: &[LivePeer]) -> Self {
        if let Some((i, old)) = previous.iter().enumerate().find(|(_, old)| {
            old.id == peer.id && old.label == peer.label && old.device == peer.device
        }) {
            Self {
                identity: Some(Identity::Previous(i as u32)),
                view: (old.view != peer.view)
                    .then(|| View::delta(Some(&peer.view), Some(&old.view))),
            }
        } else {
            Self {
                identity: Some(Identity::New(Device {
                    id: peer.id.clone(),
                    label: peer.label.clone(),
                    device: peer.device.clone(),
                })),
                view: Some(View::delta(Some(&peer.view), None)),
            }
        }
    }

    fn apply(self, previous: &[LivePeer]) -> Result<LivePeer> {
        match self.identity.context("Missing peer identity")? {
            Identity::New(device) => {
                let view = self
                    .view
                    .context("Missing peer view")?
                    .apply(None)?
                    .context("Absent peer")?;
                let peer = LivePeer {
                    id: device.id,
                    label: device.label,
                    device: device.device,
                    view,
                };
                ensure!(peer.valid_identity(), "Invalid peer identity");
                Ok(peer)
            }
            Identity::Previous(i) => {
                let mut peer = previous
                    .get(i as usize)
                    .context("Missing previous peer")?
                    .clone();
                if let Some(view) = self.view {
                    peer.view = view.apply(Some(&peer.view))?.context("Absent peer")?;
                }
                Ok(peer)
            }
        }
    }
}

impl Snapshot for PresencePage {
    const LIMIT: usize = super::PAGE_LIMIT;

    fn protobuf(&self, previous: Option<&Self>) -> Vec<u8> {
        let old = previous.map_or(&[][..], |p| p.peers.as_slice());
        Page {
            version: self.version,
            peers: self
                .peers
                .iter()
                .map(|peer| Peer::delta(peer, old))
                .collect(),
        }
        .encode_to_vec()
    }

    fn from_protobuf(bytes: &[u8], previous: Option<&Self>) -> Result<Self> {
        let page = Page::decode(bytes)?;
        ensure!(page.peers.len() <= Self::MAX_PEERS, "Too many peers");
        let old = previous.map_or(&[][..], |p| p.peers.as_slice());
        let mut peers = Vec::with_capacity(page.peers.len());
        for update in page.peers {
            let peer = update.apply(old)?;
            ensure!(
                !peers.iter().any(|p: &LivePeer| p.id == peer.id),
                "Duplicate peer"
            );
            peers.push(peer);
        }
        Ok(Self {
            version: page.version,
            peers,
        })
    }
}
