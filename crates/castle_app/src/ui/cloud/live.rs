//! Presence never enters the library command queue. Both directions have a
//! single replaceable slot so slow links don't accumulate pointer samples.
use super::*;
use crate::ui::brick::{GUEST, mark};
use castle_runtime::{CloudRequest, LivePeer, LiveView, PresencePage};
use gpui::App;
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
            .take(PresencePage::MAX_PEERS)
            .filter(|peer| peer.valid_identity() && peer.view.valid())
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
}

impl ProjectCloud {
    fn sync_label(&self) -> &'static str {
        self.label().unwrap_or("Not connected")
    }

    pub(in crate::ui) fn sync_description(&self) -> String {
        std::iter::once(self.sync_label().to_owned())
            .chain(self.peers.iter().map(describe))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Keep connection problems visible even when someone else is here.
    pub(in crate::ui) fn presence_badge(&self) -> Div {
        let tone = self.status.tone;
        let attention = matches!(tone, StatusTone::Danger | StatusTone::Waiting);
        let peers: &[LivePeer] = if attention { &[] } else { &self.peers };
        let summary = match peers {
            [] if self.sync_label() == "Offline · saved on device" => {
                "Offline · saved locally".into()
            }
            [] => self.sync_label().to_owned(),
            [peer] if !peer.label.is_empty() => peer.label.clone(),
            peers => format!("{} here", peers.len()),
        };
        div()
            .debug_selector(|| "live-peers".into())
            .flex()
            .flex_1()
            .justify_end()
            .items_center()
            .min_w_0()
            .gap(px(6.))
            .when(self.linked() && peers.is_empty(), |badge| {
                badge.child(mark(tone == StatusTone::Progress, tone.ink(false)))
            })
            .children(peers.iter().take(3).map(|_| {
                div()
                    .flex_none()
                    .size(px(8.))
                    .rounded(px(2.))
                    .bg(rgb(GUEST))
            }))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(UI_SIZE))
                    .text_color(rgb(if attention { tone.ink(false) } else { MUTED }))
                    .child(summary),
            )
    }
}

pub(super) fn place(peer: &LivePeer) -> String {
    match &peer.view {
        LiveView::Note { id, .. } => id.rsplit('/').next().unwrap_or("Note"),
        LiveView::Canvas { path, .. } => return crate::ui::canvas::board_title(path),
        LiveView::Library => "Library",
        LiveView::Tasks => "Tasks",
        LiveView::Calendar => "Calendar",
        LiveView::People => "People",
        LiveView::Sheets => "Sheets",
        LiveView::Project => "Project",
    }
    .to_owned()
}

pub(super) fn describe(peer: &LivePeer) -> String {
    match &peer.device {
        Some(kind) => format!("{} · {kind} · {}", peer.label, place(peer)),
        None => format!("{} · {}", peer.label, place(peer)),
    }
}
