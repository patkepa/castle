//! Presence never enters the library command queue. Both directions have a
//! single replaceable slot so slow links don't accumulate pointer samples.
use super::*;
use castle_runtime::{CloudRequest, LivePeer, LiveView, PresencePage};
use gpui::{App, Bounds, Pixels, Point, fill, point, size};
use std::time::{Duration, Instant};

const SAMPLE_INTERVAL: Duration = Duration::from_micros(16_667);
const HEARTBEAT: Duration = Duration::from_secs(3);

pub(super) struct Session {
    outgoing: async_channel::Sender<Option<LiveView>>,
    _incoming: Task<()>,
    _activation: gpui::Subscription,
    sample: Option<Task<()>>,
    last: Option<(Option<LiveView>, Instant)>,
    active: bool,
}

#[cfg(test)]
impl ProjectCloud {
    pub(in crate::ui) fn capture_presence(&mut self) -> async_channel::Receiver<Option<LiveView>> {
        self.simulate_linked_project();
        let (outgoing, samples) = async_channel::bounded(1);
        self.live = Some(Session {
            outgoing,
            _incoming: Task::ready(()),
            _activation: gpui::Subscription::new(|| {}),
            sample: None,
            last: None,
            active: true,
        });
        samples
    }
}

// Older servers reject the new requests. Leave revision sync running
// and probe for an upgrade infrequently. Avoid repeated Keychain reads
// during a network outage.
fn retry(error: &anyhow::Error, client: &mut Option<CloudClient>) {
    let seconds = match castle_runtime::cloud_response_status(error) {
        Some(400 | 404) => 60,
        Some(401 | 403) => {
            *client = None;
            15
        }
        _ => 2,
    };
    std::thread::sleep(Duration::from_secs(seconds));
}

fn publish(endpoint: String, project: String, outgoing: async_channel::Receiver<Option<LiveView>>) {
    let mut client = None;
    while !outgoing.is_closed() {
        let result = (|| -> anyhow::Result<()> {
            if client.is_none() {
                client = Some(CloudClient::saved(&endpoint)?);
            }
            let connection = client.as_ref().unwrap();
            if connection.publish_presence(&project, async || {
                let view = outgoing.recv().await.ok()?;
                (!outgoing.is_closed()).then_some(view)
            })? {
                return Ok(());
            }
            // An older host answered the handshake with an ordinary RPC.
            let session = uuid::Uuid::new_v4().simple().to_string();
            loop {
                let view = outgoing.recv_blocking();
                let switching = view.is_err() || outgoing.is_closed();
                connection.call::<bool>(&CloudRequest::Present {
                    project: project.clone(),
                    session: session.clone(),
                    view: if switching { None } else { view.ok().flatten() },
                })?;
                if switching {
                    return Ok(());
                }
            }
        })();
        if let Err(error) = result
            && !outgoing.is_closed()
        {
            retry(&error, &mut client);
        }
    }
}

fn listen(
    endpoint: String,
    project: String,
    incoming: async_channel::Sender<Option<Vec<LivePeer>>>,
) {
    let mut client = None;
    let deliver = |page: PresencePage| {
        let peers = page
            .peers
            .into_iter()
            .take(32)
            .filter(|peer| {
                peer.view.valid()
                    && peer.label.len() <= 256
                    && peer
                        .device
                        .as_ref()
                        .is_none_or(|name| name.len() <= 64 && !name.contains(char::is_control))
            })
            .collect();
        incoming.force_send(Some(peers)).is_ok()
    };
    while !incoming.is_closed() {
        let result = (|| -> anyhow::Result<()> {
            if client.is_none() {
                client = Some(CloudClient::saved(&endpoint)?);
            }
            let connection = client.as_ref().unwrap();
            if !connection.subscribe_presence(&project, deliver)? {
                let mut after = None;
                while !incoming.is_closed() {
                    let page: PresencePage = connection.call(&CloudRequest::WatchPresence {
                        project: project.clone(),
                        after,
                    })?;
                    after = Some(page.version);
                    deliver(page);
                }
            }
            Ok(())
        })();
        if let Err(error) = result {
            if incoming.force_send(None).is_err() {
                break;
            }
            retry(&error, &mut client);
        }
    }
}

impl CastleApp {
    // Keep an up-to-date snapshot for navigation, but don't redraw another
    // editor at pointer frequency just because a peer is sketching elsewhere.
    fn update_peers(&mut self, peers: Vec<LivePeer>, cx: &mut Context<Self>) {
        let old = &self.project_cloud.peers;
        if old.len() != peers.len()
            || old.iter().zip(&peers).any(|(before, after)| {
                if before.id != after.id
                    || before.label != after.label
                    || before.device != after.device
                {
                    return true;
                }
                match (&before.view, &after.view) {
                    (LiveView::Canvas { path, .. }, LiveView::Canvas { path: new, .. })
                        if path == new && !self.showing_shared_canvas(path) =>
                    {
                        false
                    }
                    (a, b) => a != b,
                }
            })
        {
            cx.notify();
        }
        self.project_cloud.peers = peers;
    }

    pub(in crate::ui) fn observe_presence(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let cloud = &mut self.project_cloud;
        let (Some(endpoint), Some(project)) = (&cloud.status.endpoint, &cloud.status.project)
        else {
            return;
        };
        if cloud.live.is_none() {
            let (send, outgoing) = async_channel::bounded(1);
            let (incoming, receive) = async_channel::bounded(1);
            let (server, id) = (endpoint.clone(), project.clone());
            let writer = std::thread::Builder::new()
                .name("castle-presence-send".into())
                .spawn(move || publish(server, id, outgoing));
            let (server, id) = (endpoint.clone(), project.clone());
            let reader = std::thread::Builder::new()
                .name("castle-presence-watch".into())
                .spawn(move || listen(server, id, incoming));
            if writer.is_err() || reader.is_err() {
                return;
            }
            let epoch = self.library_state.active_epoch();
            cloud.live = Some(Session {
                outgoing: send,
                _incoming: cx.spawn(async move |this, cx| {
                    let mut interrupted = false;
                    while let Ok(page) = receive.recv().await {
                        let recovered = interrupted && page.is_some();
                        interrupted = page.is_none();
                        let peers = page.unwrap_or_default();
                        if !matches!(
                            this.update(cx, |app, cx| {
                                if app.library_state.active_epoch() != epoch {
                                    return false;
                                }
                                if recovered
                                    && app.project_cloud.status.offline
                                    && let Some(client) = &app.client
                                {
                                    let _ = client.reconnect_cloud();
                                }
                                app.update_peers(peers, cx);
                                true
                            }),
                            Ok(true)
                        ) {
                            break;
                        }
                    }
                }),
                _activation: cx.observe_window_activation(window, |app, window, cx| {
                    if let Some(session) = &mut app.project_cloud.live {
                        session.active = window.is_window_active();
                        if session.active
                            && let Some(client) = &app.client
                        {
                            let _ = client.reconnect_cloud();
                        }
                        app.schedule_presence(cx);
                    }
                }),
                active: window.is_window_active(),
                sample: None,
                last: None,
            });
        }
        self.schedule_presence(cx);
    }

    /// Send the first movement immediately. Within a frame, read the newest
    /// state once, after input dispatch has updated the drawing gesture.
    pub(in crate::ui) fn schedule_presence(&mut self, cx: &mut Context<Self>) {
        let Some(session) = &mut self.project_cloud.live else {
            return;
        };
        if session.sample.is_some() {
            return;
        }
        let executor = cx.background_executor();
        let wait = session.last.as_ref().and_then(|(_, sent)| {
            let elapsed = executor.now().saturating_duration_since(*sent);
            (elapsed < SAMPLE_INTERVAL).then(|| executor.timer(SAMPLE_INTERVAL - elapsed))
        });
        session.sample = Some(cx.spawn(async move |this, cx| {
            if let Some(wait) = wait {
                wait.await;
            }
            let _ = this.update(cx, |app, cx| {
                let active = app.project_cloud.live.as_ref().is_some_and(|s| s.active);
                let view = if !active {
                    None
                } else if app.cloud.is_some() {
                    Some(LiveView::Project)
                } else {
                    (!app.library_chooser_visible).then(|| app.live_view(cx))
                };
                let Some(session) = &mut app.project_cloud.live else {
                    return;
                };
                session.sample = None;
                let now = cx.background_executor().now();
                if let Some((last, sent)) = &session.last
                    && last == &view
                    && now.duration_since(*sent) < HEARTBEAT
                {
                    return;
                }
                let _ = session.outgoing.force_send(view.clone());
                session.last = Some((view, now));
            });
        }));
    }

    fn live_view(&self, cx: &App) -> LiveView {
        match &self.route {
            Route::Canvas => self.canvas_presence(cx).unwrap_or(LiveView::Project),
            Route::Note(id) => LiveView::Note {
                id: id.clone(),
                caret: self
                    .open_note
                    .as_ref()
                    .and_then(|note| note.live_caret(id, cx)),
            },
            Route::Library { .. } => LiveView::Library,
            Route::Tasks => LiveView::Tasks,
            Route::Calendar { .. } => LiveView::Calendar,
            Route::Sheet(_) | Route::SheetLibrary(_) => LiveView::Sheets,
            Route::RelationshipGraph => LiveView::People,
            _ => LiveView::Project,
        }
    }

    pub(in crate::ui) fn presence_badge(&self, cx: &mut Context<Self>) -> AnyElement {
        let peers = &self.project_cloud.peers;
        let description = if peers.is_empty() {
            format!(
                "Sync & devices · {}",
                self.project_cloud.label().unwrap_or("Set up sync")
            )
        } else {
            peers.iter().map(describe).collect::<Vec<_>>().join("\n")
        };
        let summary = match peers.as_slice() {
            [] if self.project_cloud.status.offline => "Offline".into(),
            [] => "Sync".into(),
            [peer] if peer.label.chars().count() > 12 => {
                format!("{}…", peer.label.chars().take(11).collect::<String>())
            }
            [peer] if (1..=12).contains(&peer.label.chars().count()) => peer.label.clone(),
            _ => format!("{} here", peers.len()),
        };
        Button::new("live-peers")
            .ghost()
            .accessibility_label(description.clone())
            .tooltip(description)
            .h(px(if self.on_tablet() { 44. } else { 28. }))
            .px_2()
            .when(peers.is_empty(), |button| {
                button.child(icon(
                    "globe-network",
                    16,
                    if self.project_cloud.status.offline || self.project_cloud.status.conflicts {
                        WAITING
                    } else if self.project_cloud.linked() {
                        ACCENT_HOVER
                    } else {
                        MUTED
                    },
                ))
            })
            .children(
                peers
                    .iter()
                    .take(3)
                    .map(|p| div().size(px(8.)).rounded_full().bg(rgb(peer_color(p)))),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(TEXT))
                    .child(summary),
            )
            .on_click(cx.listener(|app, _, _, cx| app.show_cloud(cx)))
            .into_any_element()
    }
}

pub(super) fn place(peer: &LivePeer) -> &str {
    match &peer.view {
        LiveView::Note { id, .. } => id.rsplit('/').next().unwrap_or("Note"),
        LiveView::Canvas { path, .. } => path.strip_suffix(".canvas").unwrap_or(path),
        LiveView::Library => "Library",
        LiveView::Tasks => "Tasks",
        LiveView::Calendar => "Calendar",
        LiveView::People => "People",
        LiveView::Sheets => "Sheets",
        LiveView::Project => "Project",
    }
}

pub(super) fn describe(peer: &LivePeer) -> String {
    match &peer.device {
        Some(kind) => format!("{} · {kind} · {}", peer.label, place(peer)),
        None => format!("{} · {}", peer.label, place(peer)),
    }
}

pub(in crate::ui) fn peer_color(peer: &LivePeer) -> u32 {
    const COLORS: [u32; 6] = [0x73ddbd, 0x78baff, 0xffae76, 0xcda0ff, 0xff93ad, 0xe7d36e];
    let hash = peer
        .id
        .bytes()
        .fold(0usize, |n, b| n.wrapping_mul(31).wrapping_add(b as usize));
    COLORS[hash % COLORS.len()]
}

/// Painted directly so a collaborator's name cannot intercept a tap.
pub(in crate::ui) fn paint_label(
    label: &str,
    color: u32,
    mut at: Point<Pixels>,
    area: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let text = label.chars().take(20).collect::<String>();
    let mut run = gpui::TextStyle::default().to_run(text.len());
    run.color = rgb(CANVAS).into();
    run.font.weight = FontWeight::SEMIBOLD;
    let line = window
        .text_system()
        .shape_line(text.into(), px(11.), &[run], None);
    let extent = size(line.width + px(12.), px(18.));
    at.x = at.x.min(area.right() - extent.width).max(area.left());
    at.y = at.y.min(area.bottom() - extent.height).max(area.top());
    let bounds = Bounds::new(at, extent);
    window.paint_quad(fill(bounds, rgb(color)).corner_radii(px(4.)));
    let _ = line.paint(
        at + point(px(6.), px(0.)),
        px(18.),
        gpui::TextAlign::Left,
        None,
        window,
        cx,
    );
}
