//! Wire types shared by replicas and the sync service.
mod canvas;
mod credentials;
mod drawings;
mod frontmatter;
mod pairing;
mod peer;
mod presence;
pub use canvas::merge_canvas;
pub use drawings::{drawing_identity, is_drawing};
pub use frontmatter::merge_markdown;
pub use pairing::{PAIRING_SECONDS, PairingDevice, PairingLink, PairingStatus};
pub use peer::{ALPN as IROH_ALPN, relay_mode as iroh_relay_mode};
pub use presence::{LivePeer, LiveView, NoteCaret, PresencePage};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Serialize, Deserialize, Eq, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Content {
    Directory,
    Text {
        source: String,
    },
    Binary {
        size: u64,
        digest: String,
        chunks: Vec<String>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, Eq, PartialEq)]
pub struct Entry {
    pub path: String,
    pub content: Content,
}

#[derive(Debug, Clone, Serialize, Deserialize, Eq, PartialEq)]
pub struct Change {
    pub operation: String,
    pub identity: String,
    pub parent: Option<String>,
    pub parent_pending: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolves: Option<String>,
    pub entry: Option<Entry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Eq, PartialEq)]
pub struct Revision {
    pub author: String,
    pub accepted_ns: i64,
    pub cursor: i64,
    pub change: Change,
    pub result: Option<Entry>,
    pub conflict: bool,
}

const MAX_DOCUMENT_BYTES: usize = 16 * 1024 * 1024;

pub fn path_key(path: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    path.nfc().collect::<String>().to_lowercase()
}

pub fn paths_collide(a: &str, a_dir: bool, b: &str, b_dir: bool) -> bool {
    fn child(path: &str, parent: &str) -> bool {
        path.strip_prefix(parent)
            .is_some_and(|suffix| suffix.starts_with('/'))
    }
    let (left, right) = (path_key(a), path_key(b));
    left == right
        || (child(&left, &right) && !(b_dir && child(a, b)))
        || (child(&right, &left) && !(a_dir && child(b, a)))
}

pub fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn field<T: Eq + Clone>(base: &T, local: &T, remote: &T) -> Option<T> {
    if base == local || local == remote {
        Some(remote.clone())
    } else if base == remote {
        Some(local.clone())
    } else {
        None
    }
}

#[derive(PartialEq)]
struct Edit<'a> {
    range: std::ops::Range<usize>,
    replacement: Vec<&'a str>,
}

fn edits<'a>(base: &[&str], changed: &[&'a str]) -> Vec<Edit<'a>> {
    similar::capture_diff_slices(similar::Algorithm::Myers, base, changed)
        .into_iter()
        .filter(|op| op.tag() != similar::DiffTag::Equal)
        .map(|op| Edit {
            range: op.old_range(),
            replacement: changed[op.new_range()].to_vec(),
        })
        .collect()
}

fn merge_lines(base: &str, local: &str, remote: &str, prefer_local: bool) -> Option<String> {
    let base: Vec<_> = base.split_inclusive('\n').collect();
    let local: Vec<_> = local.split_inclusive('\n').collect();
    let remote: Vec<_> = remote.split_inclusive('\n').collect();
    let mut changes = edits(&base, &local);
    for incoming in edits(&base, &remote) {
        if changes.contains(&incoming) {
            continue;
        }
        if changes.iter().any(|e| {
            e.range.start == incoming.range.start
                || (e.range.start < incoming.range.end && incoming.range.start < e.range.end)
        }) {
            if prefer_local {
                continue;
            }
            return None;
        }
        changes.push(incoming);
    }
    changes.sort_by_key(|e| e.range.start);
    let mut output = String::new();
    let mut cursor = 0;
    for edit in changes {
        output.extend(base[cursor..edit.range.start].iter().copied());
        output.extend(edit.replacement);
        cursor = edit.range.end;
    }
    output.extend(base[cursor..].iter().copied());
    Some(output)
}

// A line merge can splice coordinates (or any other structured value)
// from two independently valid documents. Inspect all three revisions,
// including before a rename or removal of the last widget.
fn structured_canvas(entries: [&Entry; 3]) -> bool {
    entries.iter().any(|entry| {
        entry
            .path
            .rsplit_once('.')
            .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("canvas"))
    }) && entries.iter().any(|entry| {
        let Content::Text { source } = &entry.content else {
            return false;
        };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(source) else {
            // Be conservative for malformed or unusually deeply nested data.
            return true;
        };
        value.get("edges").is_some()
            || value.get("castleDrawings").is_some()
            || value["nodes"].as_array().is_some_and(|nodes| {
                nodes.iter().any(|node| {
                    node.get("castleElement").is_some() || node.get("castleDrawings").is_some()
                })
            })
    })
}

fn reconcile_drawing(
    base: &Option<Entry>,
    local: &Option<Entry>,
    remote: &Option<Entry>,
) -> Option<Entry> {
    let (local, remote) = match (local, remote) {
        (Some(local), Some(remote)) => (local, remote),
        // Its file was removed while something was drawn on it.
        (Some(entry), None) | (None, Some(entry)) => return Some(entry.clone()),
        (None, None) => return None,
    };
    let text = |entry: &Entry| match &entry.content {
        Content::Text { source } => Some(source.clone()),
        _ => None,
    };
    let base = base.as_ref().and_then(text);
    let source = drawings::merge(base.as_deref(), &text(local)?, &text(remote)?)?;
    (local.path == remote.path && source.len() <= MAX_DOCUMENT_BYTES).then(|| Entry {
        path: remote.path.clone(),
        content: Content::Text { source },
    })
}

/// Outer None indicates an unresolved conflict. Inner None is an agreed deletion.
pub fn reconcile(
    base: &Option<Entry>,
    local: &Option<Entry>,
    remote: &Option<Entry>,
) -> Option<Option<Entry>> {
    if let Some(value) = field(base, local, remote) {
        return Some(value);
    }
    if let Some(entry) = local.as_ref().or(remote.as_ref())
        && is_drawing(&entry.path)
    {
        return reconcile_drawing(base, local, remote).map(Some);
    }
    let (b, l, r) = (base.as_ref()?, local.as_ref()?, remote.as_ref()?);
    let path = field(&b.path, &l.path, &r.path)?;
    let content = if let Some(value) = field(&b.content, &l.content, &r.content) {
        value
    } else if let (
        Content::Text { source: before },
        Content::Text { source: mine },
        Content::Text { source: theirs },
    ) = (&b.content, &l.content, &r.content)
    {
        let source = if structured_canvas([b, l, r]) {
            canvas::reconcile(before, mine, theirs)?
        } else if path.ends_with(".md") {
            merge_markdown(before, mine, theirs)?
        } else {
            frontmatter::merge(before, mine, theirs, false)?
        };
        if source.len() > MAX_DOCUMENT_BYTES {
            return None;
        }
        Content::Text { source }
    } else {
        return None;
    };
    Some(Some(Entry { path, content }))
}

/// Apply the user's choice to overlapping edits, retaining independent edits
/// from the other version when both versions still describe a text entry.
pub fn resolve_overlap(
    base: &Option<Entry>,
    preferred: Option<Entry>,
    other: Option<Entry>,
) -> Option<Entry> {
    let (Some(b), Some(p), Some(o)) = (base, preferred.as_ref(), other.as_ref()) else {
        return preferred;
    };
    if structured_canvas([b, p, o]) {
        return preferred;
    }
    if let (
        Content::Text { source: btext },
        Content::Text { source: ptext },
        Content::Text { source: otext },
    ) = (&b.content, &p.content, &o.content)
        && let Some(source) = frontmatter::merge(btext, ptext, otext, true)
        && source.len() <= MAX_DOCUMENT_BYTES
    {
        return Some(Entry {
            // The other path may be the very reason for the conflict.
            path: p.path.clone(),
            content: Content::Text { source },
        });
    }
    preferred
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejecting_a_rename_keeps_the_shared_path() {
        let note = |path: &str| {
            Some(Entry {
                path: path.into(),
                content: Content::Text {
                    source: "text".into(),
                },
            })
        };
        let base = note("notes/a.md");
        assert_eq!(
            resolve_overlap(&base, base.clone(), note("notes/b.md")),
            base
        );
    }
    #[test]
    fn structured_canvas_conflicts_keep_the_selected_coordinates_together() {
        let source = serde_json::to_string_pretty(&serde_json::json!({
            "nodes":[{"id":"a","type":"text","text":"Locations","castleElement":{"kind":"castle.map","version":1,"data":{"pins":[{"latitude":52.23,"longitude":21.01}]}}}]
        })).unwrap();
        let entry = |source: String| {
            Some(Entry {
                path: "canvas/sites.CANVAS".into(),
                content: Content::Text { source },
            })
        };
        let base = entry(source.clone());
        let local = entry(source.replace("52.23", "52.25"));
        let remote = entry(source.replace("21.01", "21.07"));
        assert_eq!(reconcile(&base, &local, &remote), None);
        assert_eq!(resolve_overlap(&base, local.clone(), remote.clone()), local);
        assert_eq!(
            resolve_overlap(&base, remote.clone(), local.clone()),
            remote
        );
        assert_eq!(reconcile(&base, &local, &base), Some(local.clone()));
        assert_eq!(reconcile(&base, &remote, &remote), Some(remote.clone()));
        let mut renamed = remote.clone().unwrap();
        renamed.path = "notes/old.txt".into();
        assert_eq!(reconcile(&base, &local, &Some(renamed)), None);
        let plain = source.replace("castleElement", "other");
        let left = entry(plain.replace("52.23", "52.25"));
        let right = entry(plain.replace("21.01", "21.07"));
        assert_eq!(reconcile(&base, &left, &right), None);
        assert_eq!(
            reconcile(&entry(plain.clone()), &left, &right),
            Some(entry(
                plain.replace("52.23", "52.25").replace("21.01", "21.07")
            ))
        );
    }

    #[test]
    fn oversized_merge_requires_review_and_resolution_keeps_the_chosen_version() {
        let doc = |source: String| {
            Some(Entry {
                path: "note.md".into(),
                content: Content::Text { source },
            })
        };
        let base = doc("first\nmiddle\nlast".into());
        let block = "x".repeat(MAX_DOCUMENT_BYTES / 2);
        let local = doc(format!("{block}\nmiddle\nlast"));
        let remote = doc(format!("first\nmiddle\n{block}"));
        assert_eq!(reconcile(&base, &local, &remote), None);
        assert_eq!(resolve_overlap(&base, local.clone(), remote), local);
    }

    #[test]
    fn offline_task_edits_merge_and_overlaps_require_review() {
        let base = "---\ntype: task\nstatus: todo\ndescription: first\n---\n";
        let a = base.replace("todo", "done");
        let b = base.replace("first", "revised");
        assert_eq!(
            merge_lines(base, &a, &b, false),
            Some(a.replace("first", "revised"))
        );
        assert_eq!(
            merge_lines(base, &a, &base.replace("todo", "blocked"), false),
            None
        );
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    SignIn {
        ticket: String,
        device: String,
    },
    StartPairing,
    CheckPairing {
        id: String,
    },
    PairDevice {
        id: String,
        device: String,
    },
    ApprovePairing {
        id: String,
        code: String,
    },
    CancelPairing {
        id: String,
    },
    Projects,
    Conflicts {
        project: String,
        after: i64,
        revisions_only: bool,
    },
    Resolve {
        project: String,
        conflict: String,
        head: String,
        operation: String,
        use_incoming: bool,
        #[serde(default)]
        rename_to: Option<String>,
    },
    Members {
        project: String,
    },
    SetRole {
        project: String,
        account: String,
        role: String,
    },
    RemoveMember {
        project: String,
        account: String,
    },
    Create {
        project: String,
        name: String,
    },
    Push {
        project: String,
        change: Change,
    },
    Watch {
        project: String,
        after: i64,
    },
    Present {
        project: String,
        session: String,
        view: Option<LiveView>,
    },
    WatchPresence {
        project: String,
        after: Option<u64>,
    },
    History {
        project: String,
        before: Option<i64>,
    },
    Pull {
        project: String,
        after: i64,
    },
    SnapshotPage {
        project: String,
        through: Option<i64>,
        after: i64,
    },
    Snapshot {
        project: String,
    },
    PutChunk {
        project: String,
        digest: String,
        data: String,
    },
    GetChunk {
        project: String,
        digest: String,
    },
    MissingChunks {
        project: String,
        digests: Vec<String>,
    },
    Invite {
        project: String,
        role: String,
    },
    Accept {
        ticket: String,
    },
    Devices,
    Revoke {
        device: String,
    },
}

pub fn valid_id(value: &str, len: usize) -> bool {
    value.len() == len
        && value
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

pub fn validate_change(change: &Change) -> anyhow::Result<()> {
    use anyhow::ensure;
    ensure!(
        valid_id(&change.identity, 32)
            && valid_id(&change.operation, 32)
            && change.parent.as_ref().is_none_or(|p| valid_id(p, 32)),
        "Invalid identity"
    );
    if let Some(entry) = &change.entry {
        ensure!(
            entry.path.len() <= 4096
                && entry.path.split('/').all(|segment| !segment.is_empty()
                    && segment != "."
                    && segment != ".."
                    && !segment.contains(['\\', ':', '\0'])),
            "Invalid path"
        );
        match &entry.content {
            Content::Binary {
                size,
                digest,
                chunks,
            } => ensure!(
                valid_id(digest, 64)
                    && size.div_ceil(1024 * 1024) == chunks.len() as u64
                    && chunks.iter().all(|s| valid_id(s, 64)),
                "Invalid attachment manifest"
            ),
            Content::Text { source } => {
                ensure!(source.len() <= MAX_DOCUMENT_BYTES, "Document too large")
            }
            Content::Directory => (),
        }
    }
    Ok(())
}

enum Transport {
    Http(ureq::Agent),
    Iroh(iroh::EndpointId),
}

pub struct Client {
    endpoint: String,
    credential: String,
    transport: Transport,
}
pub fn is_unauthorized(error: &anyhow::Error) -> bool {
    matches!(
        error.downcast_ref::<ureq::Error>(),
        Some(ureq::Error::StatusCode(401))
    )
}
/// An editor can lose write access while retaining permission to pull.
pub fn is_forbidden(error: &anyhow::Error) -> bool {
    matches!(
        error.downcast_ref::<ureq::Error>(),
        Some(ureq::Error::StatusCode(403))
    )
}
/// The server understood the request and refuses it.
pub fn is_rejected(error: &anyhow::Error) -> bool {
    matches!(
        error.downcast_ref::<ureq::Error>(),
        Some(ureq::Error::StatusCode(400))
    )
}
impl Client {
    pub fn new(endpoint: &str, credential: String) -> anyhow::Result<Self> {
        if endpoint.starts_with("iroh://") {
            return Ok(Self {
                endpoint: endpoint.into(),
                credential,
                transport: Transport::Iroh(peer::parse(endpoint)?),
            });
        }
        let url = url::Url::parse(endpoint)?;
        anyhow::ensure!(
            url.username().is_empty()
                && url.password().is_none()
                && url.query().is_none()
                && url.fragment().is_none()
                && (url.scheme() == "https"
                    || (url.scheme() == "http"
                        && matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]")))),
            "Choose an HTTPS server or a local test server"
        );
        let mut agent = ureq::Agent::config_builder();
        // Device builds for a private HTTPS development server may pin its own CA.
        // Scope that trust to the configured endpoint.
        if option_env!("CASTLE_LOCAL_TLS_ENDPOINT") == Some(url.as_str().trim_end_matches('/'))
            && let Some(pem) = option_env!("CASTLE_LOCAL_TLS_CA_PEM")
        {
            let cert = ureq::tls::Certificate::from_pem(pem.as_bytes())?;
            agent = agent.tls_config(
                ureq::tls::TlsConfig::builder()
                    .root_certs([cert].into())
                    .build(),
            );
        }
        Ok(Self {
            endpoint: url.as_str().trim_end_matches('/').to_owned(),
            credential,
            transport: Transport::Http(
                agent
                    .max_redirects(0)
                    .timeout_resolve(Some(std::time::Duration::from_secs(8)))
                    .timeout_connect(Some(std::time::Duration::from_secs(10)))
                    .timeout_global(Some(std::time::Duration::from_secs(60)))
                    .build()
                    .into(),
            ),
        })
    }
    pub fn network_change() {
        peer::network_change();
    }
    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }
    pub fn call<T: serde::de::DeserializeOwned>(&self, request: &Request) -> anyhow::Result<T> {
        let (timeout, limit) = match request {
            Request::StartPairing
            | Request::PairDevice { .. }
            | Request::CheckPairing { .. }
            | Request::ApprovePairing { .. }
            | Request::CancelPairing { .. } => (15, 4096),
            Request::Present { .. } | Request::WatchPresence { .. } => (12, 2 * 1024 * 1024),
            _ => (60, 256 * 1024 * 1024),
        };
        let data = serde_json::to_vec(request)?;
        let agent = match &self.transport {
            Transport::Iroh(id) => {
                let body = peer::call(
                    *id,
                    &self.credential,
                    data,
                    std::time::Duration::from_secs(timeout),
                    limit,
                )?;
                return Ok(serde_json::from_slice(&body)?);
            }
            Transport::Http(agent) => agent,
        };
        let mut req = agent
            .post(format!("{}/v1/sync", self.endpoint))
            .header("content-type", "application/json");
        if !self.credential.is_empty() {
            req = req.header("authorization", format!("Bearer {}", self.credential));
        }
        if timeout < 60 {
            req = req
                .config()
                .timeout_global(Some(std::time::Duration::from_secs(12)))
                .build();
        }
        let mut response = req.send(data)?;
        anyhow::ensure!(response.status().is_success(), "Unexpected server response");
        Ok(serde_json::from_reader(
            response
                .body_mut()
                .with_config()
                .limit(limit as u64)
                .reader(),
        )?)
    }
}

impl Client {
    /// Retrieve the device credential for exactly this server.
    pub fn saved(endpoint: &str) -> anyhow::Result<Self> {
        let client = Self::new(endpoint, String::new())?;
        let secret = credentials::load(client.endpoint())?;
        Self::new(client.endpoint(), secret)
    }
    pub fn save_device(&self) -> anyhow::Result<()> {
        anyhow::ensure!(valid_id(&self.credential, 64), "Invalid device credential");
        credentials::save(self.endpoint(), &self.credential)
    }
    pub fn sign_in(endpoint: &str, ticket: String, device: String) -> anyhow::Result<Self> {
        #[derive(Deserialize)]
        struct Session {
            token: String,
        }
        let mut client = Self::new(endpoint, String::new())?;
        let session: Session = client.call(&Request::SignIn { ticket, device })?;
        client.credential = session.token;
        client.save_device()?;
        Ok(client)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryItem {
    pub cursor: i64,
    pub path: Option<String>,
    pub author: String,
    pub accepted_ns: i64,
    pub conflict: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryPage {
    pub items: Vec<HistoryItem>,
    pub more: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DeviceInfo {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub current: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MemberInfo {
    pub account: String,
    pub role: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProjectInfo {
    pub id: String,
    pub name: String,
    pub role: String,
}
impl Client {
    pub fn projects(&self) -> anyhow::Result<Vec<ProjectInfo>> {
        self.call(&Request::Projects)
    }
    pub fn replica_path(&self, project: &str) -> anyhow::Result<std::path::PathBuf> {
        anyhow::ensure!(valid_id(project, 32), "Invalid project ID");
        let home =
            std::env::home_dir().ok_or_else(|| anyhow::anyhow!("Missing device home directory"))?;
        #[cfg(target_vendor = "apple")]
        let root = home.join("Library/Application Support/Castle");
        #[cfg(not(target_vendor = "apple"))]
        let root = home.join(".local/share/castle");
        let folder = root.join("Cloud").join(digest(self.endpoint.as_bytes()));
        std::fs::create_dir_all(&folder)?;
        Ok(folder.join(format!("{project}.castle")))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConflictPage<T> {
    pub items: Vec<T>,
    pub more: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConflictReview {
    #[serde(default)]
    pub recovery_path: Option<String>,
    pub current: Option<Entry>,
    pub head: String,
    pub cursor: i64,
    pub change: Change,
    pub task: Option<String>,
}
impl Client {
    pub fn conflict_page(
        &self,
        project: &str,
        after: i64,
    ) -> anyhow::Result<ConflictPage<ConflictReview>> {
        let page: ConflictPage<ConflictReview> = self.call(&Request::Conflicts {
            project: project.into(),
            after,
            revisions_only: false,
        })?;
        anyhow::ensure!(
            page.items.first().map_or(!page.more, |r| r.cursor > after)
                && page.items.windows(2).all(|p| p[0].cursor < p[1].cursor),
            "Invalid conflict page"
        );
        Ok(page)
    }
    pub fn conflicts(&self, project: &str) -> anyhow::Result<Vec<ConflictReview>> {
        let mut reviews = Vec::new();
        let mut after = 0;
        loop {
            let page = self.conflict_page(project, after)?;
            reviews.extend(page.items);
            if !page.more {
                return Ok(reviews);
            }
            after = reviews.last().unwrap().cursor;
        }
    }
    pub fn resolve(
        &self,
        project: &str,
        review: &ConflictReview,
        use_incoming: bool,
    ) -> anyhow::Result<Revision> {
        self.resolve_as(
            project,
            review,
            use_incoming,
            if use_incoming {
                review.recovery_path.clone()
            } else {
                None
            },
        )
    }
    pub fn resolve_as(
        &self,
        project: &str,
        review: &ConflictReview,
        use_incoming: bool,
        rename_to: Option<String>,
    ) -> anyhow::Result<Revision> {
        self.call(&Request::Resolve {
            project: project.into(),
            conflict: review.change.operation.clone(),
            head: review.head.clone(),
            operation: uuid::Uuid::new_v4().simple().to_string(),
            use_incoming,
            rename_to,
        })
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct SnapshotPage {
    pub through: i64,
    pub revisions: Vec<Revision>,
}

impl Entry {
    pub fn task_id(&self) -> Option<String> {
        let Content::Text { source } = &self.content else {
            return None;
        };
        frontmatter::task_id(source)
    }
}
impl Revision {
    pub fn task_id(&self) -> Option<String> {
        self.change
            .entry
            .as_ref()
            .and_then(Entry::task_id)
            .or_else(|| self.result.as_ref().and_then(Entry::task_id))
    }
}
