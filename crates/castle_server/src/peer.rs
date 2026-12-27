//! Optional Iroh listener for the existing sync API. No TCP forwarding,
//! administrative socket, or export endpoint is reachable through it.
use super::*;
use iroh::{Endpoint, SecretKey, endpoint::presets};
use std::{io::Write, path::Path, sync::Arc};
use tokio::sync::Semaphore;

pub(super) fn identity(database: &Path) -> Result<SecretKey> {
    let mut name = database.as_os_str().to_owned();
    name.push(".iroh-key");
    let path = PathBuf::from(name);
    if path.try_exists()? {
        let metadata = std::fs::symlink_metadata(&path)?;
        ensure!(
            metadata.is_file() && metadata.len() == 32,
            "Invalid Iroh key file"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            ensure!(
                metadata.permissions().mode() & 0o077 == 0,
                "Iroh key file must be private"
            );
        }
        let bytes: [u8; 32] = std::fs::read(path)?
            .try_into()
            .map_err(|_| anyhow::anyhow!("Invalid Iroh key"))?;
        return Ok(SecretKey::from_bytes(&bytes));
    }
    let key = SecretKey::generate();
    let mut temp =
        tempfile::NamedTempFile::new_in(path.parent().context("Missing server directory")?)?;
    temp.write_all(&key.to_bytes())?;
    temp.as_file().sync_all()?;
    temp.persist_noclobber(path)?;
    Ok(key)
}

pub async fn bind(database: &Path, relays: Option<&str>) -> Result<Endpoint> {
    let mode = castle_sync::iroh_relay_mode(relays)?;
    if matches!(mode, iroh::RelayMode::Default) {
        eprintln!("Using public Iroh relays for testing. Set --iroh-relays for production.");
    }
    let endpoint = Endpoint::builder(presets::N0)
        .relay_mode(mode)
        .secret_key(identity(database)?)
        .alpns(vec![castle_sync::IROH_ALPN.to_vec()])
        .bind()
        .await?;
    eprintln!("Castle Iroh server ID: {}", endpoint.id());
    Ok(endpoint)
}

pub async fn serve(endpoint: Endpoint, db: Rc<Mutex<Connection>>, changes: Changes) {
    let connections = Arc::new(Semaphore::new(64));
    let streams = Arc::new(Semaphore::new(32));
    while let Some(incoming) = endpoint.accept().await {
        let Ok(permit) = connections.clone().try_acquire_owned() else {
            incoming.refuse();
            continue;
        };
        let (db, changes, streams) = (db.clone(), changes.clone(), streams.clone());
        tokio::task::spawn_local(async move {
            let _permit = permit;
            let Ok(Ok(conn)) =
                tokio::time::timeout(Duration::from_secs(15), incoming.into_future()).await
            else {
                return;
            };
            while let Ok((send, recv)) = conn.accept_bi().await {
                let Ok(permit) = streams.clone().try_acquire_owned() else {
                    continue;
                };
                let (db, changes) = (db.clone(), changes.clone());
                tokio::task::spawn_local(async move {
                    let _permit = permit;
                    serve_stream(tokio::io::join(recv, send), db, changes).await;
                });
            }
        });
    }
}

pub(super) async fn serve_stream(
    stream: impl tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + 'static,
    db: Rc<Mutex<Connection>>,
    changes: Changes,
) {
    let http = http1::Builder::new().keep_alive(false).serve_connection(
        TokioIo::new(stream),
        service_fn(move |request| route(db.clone(), changes.clone(), Access::Peer, request)),
    );
    let _ = tokio::time::timeout(Duration::from_secs(90), http).await;
}

#[cfg(test)]
mod tests;
