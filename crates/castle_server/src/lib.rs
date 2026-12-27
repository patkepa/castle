mod desktop;
pub use desktop::{DesktopHost, HostStatus};
#[cfg(unix)]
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
use std::{convert::Infallible, net::SocketAddr, path::PathBuf, rc::Rc, time::Duration};
use tokio::{net::TcpListener, sync::Mutex};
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
    /// Serve on loopback with optional Iroh access or an HTTPS reverse proxy.
    Serve {
        #[arg(long, default_value = "127.0.0.1:8941")]
        listen: SocketAddr,
        /// Allow remote sync over Iroh using n0 address lookup.
        #[arg(long)]
        iroh: bool,
        /// Comma-separated HTTPS home relays. Defaults to the build setting or public relays.
        #[arg(long, requires = "iroh")]
        iroh_relays: Option<String>,
    },
    /// Issue a single-use device sign-in ticket for this account.
    LoginTicket { account: String },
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
    commits: tokio::sync::broadcast::Sender<String>,
    live: Rc<presence::Presence>,
}

impl Default for Changes {
    fn default() -> Self {
        Self {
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
    match request {
        Rpc::Present {
            project,
            session,
            view,
        } => {
            return changes
                .live
                .present(db, credential, project, session, view)
                .await;
        }
        Rpc::WatchPresence { project, after } => {
            return changes.live.watch(db, credential, project, after).await;
        }
        _ => {}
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
    let value = store::handle(&mut *db.lock().await, credential, request).await?;
    if let Some(project) = membership {
        changes.live.membership_changed(project);
    }
    if let Some(device) = revoked {
        changes.live.revoke(&device);
    }
    if let Some(project) = project {
        let _ = changes.commits.send(project);
    }
    Ok(value)
}
#[derive(Clone, Copy)]
enum Access {
    Http(Option<iroh::EndpointId>),
    Peer,
}

async fn route(
    db: Rc<Mutex<Connection>>,
    changes: Changes,
    access: Access,
    request: Request<Incoming>,
) -> Result<Response<HttpBody>, Infallible> {
    let path = request.uri().path();
    let credential = request
        .headers()
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .unwrap_or("")
        .to_owned();
    if matches!(access, Access::Http(_))
        && request.method() == Method::GET
        && let Some(id) = path.strip_prefix("/v1/export/")
    {
        let mut db = db.lock().await;
        return Ok(match export::project(&mut db, &credential, id).await {
            Ok(file) => {
                use futures_util::TryStreamExt;
                let file = tokio::fs::File::from_std(file.into_file());
                let stream =
                    tokio_util::io::ReaderStream::new(file).map_ok(hyper::body::Frame::data);
                Response::builder()
                    .header("content-type", "application/octet-stream")
                    .header("cache-control", "no-store")
                    .header("content-disposition", "attachment; filename=Project.castle")
                    .body(http_body_util::StreamBody::new(stream).boxed_unsync())
                    .unwrap()
            }
            Err(error) => response(StatusCode::BAD_REQUEST, json!({"error":error.to_string()})),
        });
    }
    if request.method() != Method::POST || path != "/v1/sync" {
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
        != Some("application/json")
        || request
            .headers()
            .get("sec-fetch-site")
            .is_some_and(|v| v == "cross-site")
    {
        return Ok(response(
            StatusCode::FORBIDDEN,
            json!({"error":"Use a same-origin JSON request"}),
        ));
    }
    // Bound a new peer to a tiny pairing message until it has a valid
    // Castle credential. The transaction always rechecks authorization.
    let unpaired = matches!(access, Access::Peer)
        && (!castle_sync::valid_id(&credential, 64)
            || !store::known_device(&*db.lock().await, &credential)
                .await
                .unwrap_or(false));
    let limit = if unpaired { 4096 } else { 100 * 1024 * 1024 };
    let body = match Limited::new(request.into_body(), limit).collect().await {
        Ok(v) => v.to_bytes(),
        Err(_) => {
            return Ok(response(
                StatusCode::PAYLOAD_TOO_LARGE,
                json!({"error":"Request too large"}),
            ));
        }
    };
    let request = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(_) => {
            return Ok(response(
                StatusCode::BAD_REQUEST,
                json!({"error":"Invalid request"}),
            ));
        }
    };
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
    let starting = matches!(request, castle_sync::Request::StartPairing);
    Ok(
        match sync_request(&db, &changes, &credential, request).await {
            Ok(id) if starting => {
                let endpoint = match access {
                    Access::Http(Some(id)) => Some(format!("iroh://{id}")),
                    _ => None,
                };
                response(StatusCode::OK, json!({"id":id, "iroh":endpoint}))
            }
            Ok(value) => response(StatusCode::OK, value),
            Err(error) => {
                let message = error.to_string();
                let status = match message.as_str() {
                    "Sign in required" | "Invalid sign-in ticket" => StatusCode::UNAUTHORIZED,
                    store::pairing::GONE => StatusCode::GONE,
                    "Project access denied" => StatusCode::FORBIDDEN,
                    _ => StatusCode::BAD_REQUEST,
                };
                response(status, json!({"error":message}))
            }
        },
    )
}
pub async fn run_cli() -> Result<()> {
    let args = Args::parse();
    #[cfg(unix)]
    if let Command::LoginTicket { account } = &args.command
        && let Some(ticket) = admin::request(&args.database, account).await?
    {
        println!("{ticket}");
        return Ok(());
    }
    let database = Builder::new_local(args.database.to_str().context("Invalid database path")?)
        .build()
        .await?;
    let db = database.connect()?;
    store::init(&db).await?;
    match args.command {
        Command::LoginTicket { account } => {
            println!("{}", store::login_ticket(&db, &account).await?)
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
        Command::Serve {
            listen,
            iroh,
            iroh_relays,
        } => {
            ensure!(
                !iroh || listen.ip().is_loopback(),
                "Use a loopback listener with Iroh"
            );
            let listener = TcpListener::bind(listen).await?;
            let endpoint = if iroh {
                Some(peer::bind(&args.database, iroh_relays.as_deref()).await?)
            } else {
                None
            };
            let access = Access::Http(endpoint.as_ref().map(iroh::Endpoint::id));
            eprintln!("Castle sync listening on {}", listener.local_addr()?);
            let db = Rc::new(Mutex::new(db));
            let changes = Changes::default();
            #[cfg(unix)]
            let control = admin::listener(&args.database)?;
            tokio::task::LocalSet::new()
                .run_until(async move {
                    #[cfg(unix)]
                    tokio::task::spawn_local(admin::serve(control, db.clone()));
                    if let Some(endpoint) = endpoint {
                        tokio::task::spawn_local(peer::serve(
                            endpoint,
                            db.clone(),
                            changes.clone(),
                        ));
                    }
                    loop {
                        let (stream, _) = listener.accept().await?;
                        let db = db.clone();
                        let changes = changes.clone();
                        tokio::task::spawn_local(async move {
                            let connection = http1::Builder::new().serve_connection(
                                TokioIo::new(stream),
                                service_fn(move |req| {
                                    route(db.clone(), changes.clone(), access, req)
                                }),
                            );
                            let _ =
                                tokio::time::timeout(Duration::from_secs(120), connection).await;
                        });
                    }
                    #[allow(unreachable_code)]
                    Ok::<_, anyhow::Error>(())
                })
                .await?;
        }
    }
    Ok(())
}
