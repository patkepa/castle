//! Local operator control. The socket lives in an owner-only directory beside
//! the server database and accepts a single account name per connection.
use super::*;
use std::os::unix::fs::PermissionsExt;
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{UnixListener, UnixStream},
};

pub fn socket(database: &std::path::Path) -> PathBuf {
    let mut name = database.as_os_str().to_os_string();
    name.push(".admin");
    PathBuf::from(name).join("control")
}
pub async fn request(database: &std::path::Path, account: &str) -> Result<Option<String>> {
    let mut stream = match UnixStream::connect(socket(database)).await {
        Ok(stream) => stream,
        Err(e)
            if matches!(
                e.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused
            ) =>
        {
            return Ok(None);
        }
        Err(e) => return Err(e.into()),
    };
    ensure!(
        !account.contains(['\n', '\r']) && !account.is_empty() && account.len() <= 256,
        "Invalid account"
    );
    stream.write_all(account.as_bytes()).await?;
    stream.write_all(b"\n").await?;
    let mut reply = String::new();
    BufReader::new(stream.take(128))
        .read_line(&mut reply)
        .await?;
    ensure!(
        castle_sync::valid_id(reply.trim(), 64),
        "Ticket request failed"
    );
    Ok(Some(reply.trim().to_owned()))
}
pub fn listener(database: &std::path::Path) -> Result<UnixListener> {
    use std::os::unix::fs::DirBuilderExt;
    let path = socket(database);
    let parent = path.parent().context("Missing control directory")?;
    if !parent.try_exists()? {
        std::fs::DirBuilder::new().mode(0o700).create(parent)?;
    }
    let metadata = std::fs::symlink_metadata(parent)?;
    ensure!(
        metadata.is_dir() && metadata.permissions().mode() & 0o077 == 0,
        "Choose a private control directory"
    );
    if path.try_exists()? {
        std::fs::remove_file(&path)?;
    }
    Ok(UnixListener::bind(path)?)
}
pub async fn serve(listener: UnixListener, db: Rc<Mutex<Connection>>) -> Result<()> {
    loop {
        let (stream, _) = listener.accept().await?;
        let db = db.clone();
        tokio::task::spawn_local(async move {
            let (read, mut write) = stream.into_split();
            let mut line = String::new();
            if let Ok(Ok(_)) = tokio::time::timeout(
                Duration::from_secs(5),
                BufReader::new(read.take(258)).read_line(&mut line),
            )
            .await
            {
                let name = line.trim();
                if !name.is_empty() && name.len() <= 256 {
                    let db = db.lock().await;
                    if let Ok(ticket) = store::login_ticket(&db, name).await {
                        let _ = write.write_all(ticket.as_bytes()).await;
                    }
                }
            }
        });
    }
}
