//! Each Iroh stream starts with an HTTP sync request. Live presence can
//! upgrade its own streams without blocking uploads or revision watches.
use std::{sync::OnceLock, time::Duration};

use super::presence_stream;
use anyhow::{Context, Result, ensure};
use http_body_util::{BodyExt, Full, Limited};
use hyper::{Request, body::Bytes};
use hyper_util::rt::TokioIo;
use iroh::{
    Endpoint, EndpointId, RelayMode,
    address_lookup::{DnsAddressLookup, PkarrResolver},
    endpoint::{Connection, presets},
};
use tokio::{
    io::{AsyncRead, AsyncWrite, DuplexStream},
    runtime::Runtime,
    sync::mpsc,
    sync::{Mutex, OnceCell},
};

pub const ALPN: &[u8] = b"castle/sync/2";
pub const SYNC_PATH: &str = "/v2/sync";
pub const CHUNK_PREFIX: &str = "/v2/chunks/";

/// Phone builds can select dedicated home relays. A server may also
/// override the build default without changing its ID or any pairing link.
pub fn relay_mode(override_urls: Option<&str>) -> Result<RelayMode> {
    let Some(urls) = override_urls.or(option_env!("CASTLE_IROH_RELAYS")) else {
        return Ok(RelayMode::Default);
    };
    let mut relays = Vec::new();
    for raw in urls.split(',') {
        let url: iroh::RelayUrl = raw.trim().parse().context("Expected an Iroh relay URL")?;
        ensure!(
            url.scheme() == "https"
                && url.has_host()
                && url.port() != Some(0)
                && url.username().is_empty()
                && url.password().is_none()
                && url.query().is_none()
                && url.fragment().is_none(),
            "Use an HTTPS relay address without credentials, a query or a fragment"
        );
        relays.push(url);
    }
    Ok(RelayMode::custom(relays))
}

#[test]
fn dedicated_relays_require_https_and_no_embedded_secrets() {
    let mode = relay_mode(Some("https://a.example,https://b.example:8443")).unwrap();
    assert!(matches!(mode, RelayMode::Custom(_)));
    for raw in [
        "",
        "http://a.example",
        "https://a.example,",
        "https://user@a.example",
        "https://a.example/?secret",
    ] {
        assert!(relay_mode(Some(raw)).is_err());
    }
}

pub(super) fn parse(endpoint: &str) -> Result<EndpointId> {
    let name = endpoint
        .strip_prefix("iroh://")
        .context("Expected an Iroh server ID")?;
    ensure!(super::valid_id(name, 64), "Invalid Iroh server ID");
    Ok(name.parse()?)
}

// Sync workers are short-lived synchronous threads. Keep one client endpoint
// alive across polls so relay registration and path discovery survive them.
static RUNTIME: OnceLock<Runtime> = OnceLock::new();
static ENDPOINT: OnceCell<Endpoint> = OnceCell::const_new();
static CONNECTION: Mutex<Option<Connection>> = Mutex::const_new(None);

// A desktop hosting its own Iroh ID can talk to the same authenticated
// service offline. No loopback port or relay is needed for local traffic.
static LOCAL: std::sync::Mutex<Option<(EndpointId, mpsc::Sender<DuplexStream>)>> =
    std::sync::Mutex::new(None);

impl super::Client {
    pub fn register_host(id: EndpointId, sender: mpsc::Sender<DuplexStream>) -> Result<()> {
        let mut slot = LOCAL.lock().unwrap();
        ensure!(
            slot.as_ref().is_none_or(|(_, tx)| tx.is_closed()),
            "Castle is already hosting"
        );
        *slot = Some((id, sender));
        Ok(())
    }
}

pub(super) fn runtime() -> Result<&'static Runtime> {
    if let Some(rt) = RUNTIME.get() {
        return Ok(rt);
    }
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("castle-iroh")
        .enable_all()
        .build()?;
    Ok(RUNTIME.get_or_init(|| rt))
}

impl super::Client {
    /// Supply private relay or discovery infrastructure before making the first
    /// Iroh request. The caller must keep the endpoint's runtime alive.
    pub fn use_iroh_endpoint(endpoint: Endpoint) -> Result<()> {
        ENDPOINT
            .set(endpoint)
            .map_err(|_| anyhow::anyhow!("Iroh already started"))
    }
}

pub(super) fn network_change() {
    if let (Some(rt), Some(endpoint)) = (RUNTIME.get(), ENDPOINT.get()) {
        rt.spawn(endpoint.network_change());
    }
}

async fn connect(id: EndpointId) -> Result<Connection> {
    let endpoint = ENDPOINT
        .get_or_try_init(|| async {
            // Resolve the host. A phone has no reason to publish a DNS record.
            let endpoint = Endpoint::builder(presets::Minimal)
                .relay_mode(relay_mode(None)?)
                .address_lookup(PkarrResolver::n0_dns())
                .address_lookup(DnsAddressLookup::n0_dns())
                .bind()
                .await?;
            Ok::<_, anyhow::Error>(endpoint)
        })
        .await?;
    if let Some(conn) = CONNECTION.lock().await.as_ref()
        && conn.remote_id() == id
        && conn.close_reason().is_none()
    {
        return Ok(conn.clone());
    }
    let conn = endpoint.connect(id, ALPN).await?;
    *CONNECTION.lock().await = Some(conn.clone());
    Ok(conn)
}

async fn handshake(
    stream: impl AsyncRead + AsyncWrite + Unpin + Send + 'static,
) -> Result<hyper::client::conn::http1::SendRequest<Full<Bytes>>> {
    let (client, driver) = hyper::client::conn::http1::handshake(TokioIo::new(stream)).await?;
    tokio::spawn(async move {
        let _ = driver.with_upgrades().await;
    });
    Ok(client)
}

pub(super) enum Route {
    Json,
    Presence,
    Chunk { path: String, upload: bool },
}

async fn request(
    id: EndpointId,
    credential: &str,
    data: Vec<u8>,
    route: Route,
    used: &mut Option<usize>,
) -> Result<hyper::Response<hyper::body::Incoming>> {
    let local = LOCAL
        .lock()
        .unwrap()
        .as_ref()
        .filter(|(host, _)| *host == id)
        .map(|(_, sender)| sender.clone());
    let mut client = if let Some(local) = local {
        let (client, server) = tokio::io::duplex(64 * 1024);
        local
            .try_send(server)
            .map_err(|_| anyhow::anyhow!("Castle hosting is stopped or busy"))?;
        handshake(client).await?
    } else {
        let conn = connect(id).await?;
        *used = Some(conn.stable_id());
        let (send, recv) = conn.open_bi().await?;
        handshake(tokio::io::join(recv, send)).await?
    };
    let mut request = match &route {
        Route::Chunk { path, upload } => if *upload {
            Request::put(path.as_str())
        } else {
            Request::get(path.as_str())
        }
        .header("content-type", "application/octet-stream"),
        _ => Request::post(SYNC_PATH).header("content-type", "application/json"),
    }
    .header("host", "castle")
    .header("authorization", format!("Bearer {credential}"));
    if matches!(route, Route::Presence) {
        request = request
            .header("connection", "upgrade")
            .header("upgrade", presence_stream::PROTOCOL);
    }
    Ok(client
        .send_request(request.body(Full::new(Bytes::from(data)))?)
        .await?)
}

fn redial(used: Option<usize>) {
    // Let the next request redial. Never replay a mutation here.
    if let Ok(mut slot) = CONNECTION.try_lock()
        && slot.as_ref().map(Connection::stable_id) == used
    {
        *slot = None;
    }
}

pub(super) async fn upgrade(
    client: &super::Client,
    hello: presence_stream::Handshake,
) -> Result<TokioIo<hyper::upgrade::Upgraded>> {
    ensure!(
        super::valid_id(&client.credential, 64),
        "Invalid device credential"
    );
    let mut used = None;
    let result = tokio::time::timeout(Duration::from_secs(12), async {
        let response = request(
            client.peer,
            &client.credential,
            serde_json::to_vec(&hello)?,
            Route::Presence,
            &mut used,
        )
        .await?;
        if response.status() != hyper::StatusCode::SWITCHING_PROTOCOLS {
            return Err(super::Refused(response.status().as_u16()).into());
        }
        ensure!(
            presence_stream::is_upgrade(response.headers()),
            "Unsupported presence protocol"
        );
        Ok(TokioIo::new(hyper::upgrade::on(response).await?))
    })
    .await
    .context("Presence handshake timed out")
    .and_then(|v| v);
    if let Err(error) = &result
        && super::response_status(error).is_none()
    {
        redial(used);
    }
    result
}

pub(super) fn call(
    id: EndpointId,
    credential: &str,
    data: Vec<u8>,
    deadline: Duration,
    limit: usize,
    route: Route,
) -> Result<Bytes> {
    ensure!(
        super::valid_id(credential, 64),
        "Use a pairing code to connect to this Iroh server"
    );
    let credential = credential.to_owned();
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    runtime()?.spawn(async move {
        let mut used = None;
        let result = tokio::time::timeout(deadline, async {
            let response = request(id, &credential, data, route, &mut used).await?;
            let status = response.status().as_u16();
            let data = Limited::new(response.into_body(), limit)
                .collect()
                .await
                .map_err(|e| anyhow::anyhow!("Could not read Castle response: {e}"))?
                .to_bytes();
            Ok((status, data))
        })
        .await
        .context("Iroh request timed out")
        .and_then(|v| v);
        if result.is_err() {
            redial(used);
        }
        let _ = tx.send(result);
    });
    let (status, body) = rx
        .recv_timeout(deadline + Duration::from_secs(1))
        .context("Iroh worker did not reply")??;
    if status != 200 {
        return Err(super::Refused(status).into());
    }
    Ok(body)
}
