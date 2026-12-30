use super::{copy_bytes, validate_path};
use anyhow::{Context, Result, ensure};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};
use turso::Database;

pub(super) fn is_image(name: &str) -> bool {
    Path::new(name)
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "png" | "apng" | "jpg" | "jpeg" | "gif" | "svg" | "webp" | "avif"
            )
        })
}

pub fn mime(name: &str) -> Option<&'static str> {
    match Path::new(name)
        .extension()?
        .to_str()?
        .to_ascii_lowercase()
        .as_str()
    {
        "mp4" | "m4v" => Some("video/mp4"),
        "mov" => Some("video/quicktime"),
        "webm" => Some("video/webm"),
        "mkv" => Some("video/x-matroska"),
        "ogv" => Some("video/ogg"),
        "mp3" => Some("audio/mpeg"),
        "m4a" => Some("audio/mp4"),
        "aac" => Some("audio/aac"),
        "wav" => Some("audio/wav"),
        "flac" => Some("audio/flac"),
        "ogg" | "opus" => Some("audio/ogg"),
        _ => None,
    }
}

pub struct MediaServer {
    pub base: String,
    address: SocketAddr,
    stop: Arc<AtomicBool>,
    worker: Option<thread::JoinHandle<()>>,
}
impl MediaServer {
    pub fn start(database: Database, token: String) -> Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let address = listener.local_addr()?;
        let base = format!("http://{address}/{token}/");
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = Arc::clone(&stop);
        let worker = thread::Builder::new()
            .name("castle-project-media".into())
            .spawn(move || {
                let mut clients: Vec<thread::JoinHandle<()>> = Vec::new();
                for socket in listener.incoming() {
                    if stopping.load(Ordering::Acquire) {
                        break;
                    }
                    let Ok(socket) = socket else {
                        break;
                    };
                    clients.retain(|client| !client.is_finished());
                    if clients.len() >= 8 {
                        continue;
                    }
                    let db = database.clone();
                    let token = token.clone();
                    let end = stopping.clone();
                    clients.push(thread::spawn(move || {
                        let _ = respond(socket, db, &token, end);
                    }));
                }
                for client in clients {
                    let _ = client.join();
                }
            })?;
        Ok(Self {
            base,
            address,
            stop,
            worker: Some(worker),
        })
    }
}
impl Drop for MediaServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let _ = TcpStream::connect(self.address);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
fn interval(value: &str, size: u64) -> Option<(u64, u64)> {
    let (a, b) = value.strip_prefix("bytes=")?.split_once('-')?;
    if size == 0 {
        return None;
    }
    if a.is_empty() {
        let n = b.parse::<u64>().ok()?;
        return (n > 0).then(|| (size.saturating_sub(n), size));
    }
    let start = a.parse::<u64>().ok()?;
    let end = if b.is_empty() {
        size
    } else {
        b.parse::<u64>().ok()?.saturating_add(1).min(size)
    };
    (start < end).then_some((start, end))
}

fn respond(
    mut socket: TcpStream,
    database: Database,
    token: &str,
    stop: Arc<AtomicBool>,
) -> Result<()> {
    socket.set_read_timeout(Some(Duration::from_secs(3)))?;
    socket.set_write_timeout(Some(Duration::from_secs(3)))?;
    let input = BufReader::new((&socket).take(16 * 1024));
    let mut lines = input.lines();
    let request = lines.next().context("No request")??;
    let mut parts = request.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("");
    let route = target
        .strip_prefix('/')
        .and_then(|s| s.split_once('/'))
        .filter(|(t, _)| *t == token);
    let Some((_, path)) = route else {
        socket.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n")?;
        return Ok(());
    };
    let name = percent_encoding::percent_decode_str(path).decode_utf8()?;
    validate_path(&name)?;
    let Some(mime) = mime(&name) else {
        socket.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n")?;
        return Ok(());
    };
    ensure!(matches!(method, "HEAD" | "GET"), "Unsupported method");
    let mut range = None;
    for line in lines {
        let line = line?;
        if line.is_empty() {
            break;
        }
        if let Some((k, v)) = line.split_once(':')
            && k.eq_ignore_ascii_case("range")
        {
            range = Some(v.trim().to_owned());
        }
    }
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let db = database.connect()?;
    rt.block_on(async {
        let row = db.query(
            "SELECT digest, size FROM entry WHERE kind = 'binary' AND path = ?",
            [name.as_ref()],
        ).await?.next().await?;
        let Some(row) = row else {
            socket.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n")?;
            return Ok(());
        };
        let size = u64::try_from(row.get::<i64>(1)?)?;
        let digest = row.get::<String>(0)?;
        let (start, end) = if let Some(range) = range {
            let Some((start, end)) = interval(&range, size) else {
                write!(socket, "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{size}\r\nContent-Length: 0\r\n\r\n")?;
                return Ok(());
            };
            write!(socket, "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {start}-{}/{size}\r\n", end - 1)?;
            (start, end)
        } else {
            socket.write_all(b"HTTP/1.1 200 OK\r\n")?;
            (0, size)
        };
        let length = end - start;
        write!(socket, "Content-Type: {mime}\r\nContent-Length: {length}\r\nAccept-Ranges: bytes\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n")?;
        let mut pos = start;
        while method == "GET" && pos < end && !stop.load(Ordering::Acquire) {
            let next_chunk = (pos / super::CHUNK as u64 + 1) * super::CHUNK as u64;
            let next = end.min(next_chunk);
            copy_bytes(&db, &digest, pos, next, &mut socket).await?;
            pos = next;
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::interval;

    #[test]
    fn resolves_single_open_ended_and_suffix_ranges() {
        assert_eq!(interval("bytes=2-4", 10), Some((2, 5)));
        assert_eq!(interval("bytes=2-", 10), Some((2, 10)));
        assert_eq!(interval("bytes=-3", 10), Some((7, 10)));
        assert_eq!(interval("bytes=-30", 10), Some((0, 10)));
        for range in ["bytes=10-", "bytes=-0", "bytes=3-2", "bytes=1-2,4-5"] {
            assert_eq!(interval(range, 10), None);
        }
    }
}
