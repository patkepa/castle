mod agents;
pub use agents::{AgentCall, AgentLease, AgentSession};
mod desktop;
pub use desktop::{DesktopHost, HostStatus};
mod admin;
mod export;
mod peer;
mod presence;
mod store;
use anyhow::{Context, Result, ensure};
use bytes::Bytes;
use clap::{Parser, Subcommand};
use http_body_util::{BodyExt, Full, Limited};
use hyper::{
    Method, Request, Response, StatusCode, body::Incoming, server::conn::http1, service::service_fn,
};
use hyper_util::rt::TokioIo;
use serde_json::json;
use std::{
    convert::Infallible,
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
};
use tokio::sync::Mutex;
use turso::{Builder, Connection};

#[derive(Parser)]
struct Args {
    #[arg(long)]
    database: PathBuf,
    #[command(subcommand)]
    command: Command,
}
#[derive(Subcommand)]
enum Command {
    /// Host projects over Iroh.
    Serve {
        /// Show a single-use pairing QR code for an account on this terminal.
        #[arg(long)]
        pair: Option<String>,
        /// Comma-separated Iroh home relays. Defaults to the build setting or public relays.
        #[arg(long)]
        iroh_relays: Option<String>,
    },
    /// Save a project from a stopped host as a local Castle file.
    Export {
        project: String,
        destination: PathBuf,
    },
    /// Create a checkpointed database backup while the server is stopped.
    Backup { destination: PathBuf },
}
type HttpBody = http_body_util::combinators::UnsyncBoxBody<Bytes, std::io::Error>;
fn full(bytes: Bytes) -> HttpBody {
    Full::new(bytes)
        .map_err(|never| match never {})
        .boxed_unsync()
}
fn response(status: StatusCode, body: serde_json::Value) -> Response<HttpBody> {
    Response::builder()
        .status(status)
        .header("content-type", "application/json")
        .header("cache-control", "no-store")
        .body(full(Bytes::from(body.to_string())))
        .unwrap()
}
#[derive(Clone)]
struct Changes {
    agents: Option<agents::Agents>,
    commits: tokio::sync::broadcast::Sender<String>,
    live: Rc<presence::Presence>,
}

impl Default for Changes {
    fn default() -> Self {
        Self {
            agents: None,
            commits: tokio::sync::broadcast::channel(256).0,
            live: Rc::default(),
        }
    }
}

async fn sync_request(
    db: &Mutex<Connection>,
    changes: &Changes,
    credential: &str,
    request: castle_sync::Request,
) -> Result<serde_json::Value> {
    use castle_sync::Request as Rpc;
    if let Rpc::AgentsV1 { request } = request {
        return match &changes.agents {
            Some(agents) => agents.handle(db, credential, request).await,
            None => Ok(json!(castle_sync::agents::Reply::Unavailable)),
        };
    }
    if let Rpc::Watch { project, after } = &request {
        // Subscribe before checking the durable cursor so a concurrent commit cannot be missed.
        let mut events = changes.commits.subscribe();
        let cursor = store::handle(&mut *db.lock().await, credential, request.clone()).await?;
        if cursor.as_i64().context("Invalid cursor")? > *after {
            return Ok(cursor);
        }
        let _ = tokio::time::timeout(Duration::from_secs(25), async {
            while let Ok(changed) = events.recv().await {
                if changed == *project {
                    break;
                }
            }
        })
        .await;
        // Recheck both membership and the durable cursor after waking or timing out.
        return store::handle(&mut *db.lock().await, credential, request).await;
    }
    let project = match &request {
        Rpc::Push { project, .. } | Rpc::Resolve { project, .. } => Some(project.clone()),
        _ => None,
    };
    let membership = match &request {
        Rpc::RemoveMember { project, .. } | Rpc::SetRole { project, .. } => Some(project.clone()),
        _ => None,
    };
    let revoked = match &request {
        Rpc::Revoke { device } => Some(device.clone()),
        _ => None,
    };
    let devices = matches!(request, Rpc::Devices);
    let renamed = matches!(request, Rpc::RenameDevice { .. });
    let mut value = store::handle(&mut *db.lock().await, credential, request).await?;
    if renamed {
        changes.live.device_changed();
    }
    if devices && let Some(rows) = value.as_array_mut() {
        for row in rows {
            let id = row["id"].as_str().context("Missing device ID")?;
            row["online"] = json!(changes.live.online(id));
        }
    }
    if let Some(project) = membership {
        changes.live.membership_changed(project);
    }
    if let Some(device) = revoked {
        if let Some(agents) = &changes.agents {
            agents.revoke(&device);
        }
        changes.live.revoke(&device);
    }
    if let Some(project) = project {
        let _ = changes.commits.send(project);
    }
    Ok(value)
}
async fn route(
    db: Rc<Mutex<Connection>>,
    changes: Changes,
    mut request: Request<Incoming>,
) -> Result<Response<HttpBody>, Infallible> {
    let path = request.uri().path();
    let credential = request
        .headers()
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .unwrap_or("")
        .to_owned();
    let chunk = path
        .strip_prefix(castle_sync::CHUNK_PREFIX)
        .and_then(|path| path.split_once('/'))
        .filter(|_| matches!(*request.method(), Method::GET | Method::PUT))
        .map(|(project, hash)| {
            (
                project.to_owned(),
                hash.to_owned(),
                request.method() == Method::PUT,
            )
        });
    if chunk.is_none() && (request.method() != Method::POST || path != castle_sync::SYNC_PATH) {
        return Ok(response(
            StatusCode::NOT_FOUND,
            json!({"error":"Unknown endpoint"}),
        ));
    }
    if request
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        != Some(if chunk.is_some() {
            "application/octet-stream"
        } else {
            "application/json"
        })
        || request
            .headers()
            .get("sec-fetch-site")
            .is_some_and(|v| v == "cross-site")
    {
        return Ok(response(
            StatusCode::FORBIDDEN,
            json!({"error":"Invalid request origin or content type"}),
        ));
    }
    // Bound a new peer to a tiny pairing message until it has a valid
    // Castle credential. The transaction always rechecks authorization.
    let device = if castle_sync::valid_id(&credential, 64) {
        store::device_id(&*db.lock().await, &credential)
            .await
            .unwrap_or(None)
    } else {
        None
    };
    if let Some((project, hash, upload)) = chunk {
        let Some(id) = device else {
            return Ok(response(
                StatusCode::UNAUTHORIZED,
                json!({"error":"Pair this device first"}),
            ));
        };
        let limit = if upload {
            castle_sync::MAX_CHUNK_BYTES
        } else {
            0
        };
        let Ok(body) = Limited::new(request.into_body(), limit).collect().await else {
            return Ok(response(
                StatusCode::PAYLOAD_TOO_LARGE,
                json!({"error":"Invalid chunk size"}),
            ));
        };
        changes.live.seen(id);
        let upload = upload.then(|| body.to_bytes().to_vec());
        return Ok(
            match store::binary_chunk(&mut *db.lock().await, &credential, &project, &hash, upload)
                .await
            {
                Ok(bytes) => Response::builder()
                    .status(StatusCode::OK)
                    .header("content-type", "application/octet-stream")
                    .header("cache-control", "no-store")
                    .body(full(bytes.into()))
                    .unwrap(),
                Err(error) => error_response(error),
            },
        );
    }
    let unpaired = device.is_none();
    let upgrade = if request.headers().contains_key("upgrade") {
        if !castle_sync::presence_stream::is_upgrade(request.headers()) {
            return Ok(response(
                StatusCode::BAD_REQUEST,
                json!({"error":"Unsupported presence protocol"}),
            ));
        }
        Some(hyper::upgrade::on(&mut request))
    } else {
        None
    };
    let limit = if unpaired || upgrade.is_some() {
        4096
    } else {
        100 * 1024 * 1024
    };
    let body = match Limited::new(request.into_body(), limit).collect().await {
        Ok(v) => v.to_bytes(),
        Err(_) => {
            return Ok(response(
                StatusCode::PAYLOAD_TOO_LARGE,
                json!({"error":"Request too large"}),
            ));
        }
    };
    if let Some(upgrade) = upgrade {
        let Some(device) = device else {
            return Ok(response(
                StatusCode::UNAUTHORIZED,
                json!({"error":"Pair this device first"}),
            ));
        };
        let Ok(hello) = serde_json::from_slice(&body) else {
            return Ok(response(
                StatusCode::BAD_REQUEST,
                json!({"error":"Invalid presence handshake"}),
            ));
        };
        changes.live.seen(device);
        return Ok(
            presence::upgrade(db, changes.live, credential, hello, upgrade)
                .await
                .unwrap_or_else(error_response),
        );
    }
    let request = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(_) => {
            return Ok(response(
                StatusCode::BAD_REQUEST,
                json!({"error":"Invalid request"}),
            ));
        }
    };
    if matches!(request, castle_sync::Request::AgentsV1 { .. })
        && body.len() > castle_sync::agents::MAX_REQUEST
    {
        return Ok(response(
            StatusCode::PAYLOAD_TOO_LARGE,
            json!({"error":"Agents request too large"}),
        ));
    }
    if unpaired
        && !matches!(
            request,
            castle_sync::Request::PairDevice { .. } | castle_sync::Request::CancelPairing { .. }
        )
    {
        return Ok(response(
            StatusCode::UNAUTHORIZED,
            json!({"error":"Pair this device first"}),
        ));
    }
    if let Some(device) = device {
        changes.live.seen(device);
    }
    let starting = matches!(
        request,
        castle_sync::Request::StartPairing | castle_sync::Request::StartProjectPairing { .. }
    );
    Ok(
        match sync_request(&db, &changes, &credential, request).await {
            Ok(id) if starting => response(StatusCode::OK, json!({"id":id})),
            Ok(value) => response(StatusCode::OK, value),
            Err(error) => error_response(error),
        },
    )
}
fn error_response(error: anyhow::Error) -> Response<HttpBody> {
    let message = error.to_string();
    let status = match message.as_str() {
        "Sign in required" => StatusCode::UNAUTHORIZED,
        store::pairing::GONE => StatusCode::GONE,
        "Project access denied" => StatusCode::FORBIDDEN,
        _ => StatusCode::BAD_REQUEST,
    };
    response(status, json!({"error":message}))
}
/// Open the host store before binding the Iroh endpoint.
pub async fn open_store(path: &Path) -> Result<Connection> {
    let database = Builder::new_local(path.to_str().context("Invalid database path")?)
        .build()
        .await?;
    let db = database.connect()?;
    store::init(&db).await?;
    Ok(db)
}

/// A standalone host can also supply its own Iroh endpoint for private discovery.
pub async fn serve_iroh(endpoint: iroh::Endpoint, db: Connection, pair: Option<String>) {
    let db = Rc::new(Mutex::new(db));
    tokio::task::LocalSet::new()
        .run_until(async move {
            if let Some(account) = pair {
                let handle = db.clone();
                let id = endpoint.id();
                tokio::task::spawn_local(async move {
                    if let Err(error) = admin::pair(handle, id, account).await {
                        eprintln!("Pairing ended. {error:#}");
                    }
                });
            }
            peer::serve(endpoint, db, Changes::default()).await;
        })
        .await;
}

pub async fn run_cli() -> Result<()> {
    let args = Args::parse();
    let mut db = open_store(&args.database).await?;
    match args.command {
        Command::Export {
            project,
            destination,
        } => {
            let mut file = export::project(&mut db, &project).await?;
            let mut output = std::fs::File::create_new(destination)?;
            std::io::copy(&mut file, &mut output)?;
            output.sync_all()?;
        }
        Command::Backup { destination } => {
            let row = db
                .query("PRAGMA wal_checkpoint(TRUNCATE)", ())
                .await?
                .next()
                .await?
                .context("Checkpoint failed")?;
            ensure!(
                row.get::<i64>(0)? == 0 && row.get::<i64>(1)? == 0,
                "Database busy"
            );
            let mut out = std::fs::File::create_new(destination)?;
            std::io::copy(&mut std::fs::File::open(args.database)?, &mut out)?;
            out.sync_all()?;
        }
        Command::Serve { pair, iroh_relays } => {
            let endpoint = peer::bind(&args.database, iroh_relays.as_deref()).await?;
            serve_iroh(endpoint, db, pair).await;
        }
    }
    Ok(())
}
