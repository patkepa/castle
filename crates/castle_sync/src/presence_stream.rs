//! One ordered stream in each direction. A small window lets several samples
//! travel together over a relay. When it fills, wait before sampling the next
//! view so a slow connection skips intermediate positions.
use super::{Client, LiveView, PresencePage, Request, peer};
use anyhow::{Result, ensure};
use lz4_flex::block::{compress_with_dict, decompress_into_with_dict};
use serde::{Serialize, de::DeserializeOwned};
use std::time::Duration;
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    sync::Semaphore,
    time::timeout,
};

pub const PROTOCOL: &str = "castle-presence/1";
pub const VIEW_LIMIT: usize = 64 * 1024;
const PAGE_LIMIT: usize = 2 * 1024 * 1024;
const WINDOW: usize = 6;
const DEADLINE: Duration = Duration::from_secs(12);

/// The first two words are the JSON and payload sizes in network order.
/// Equal sizes mean plain JSON. Reuse the last transmitted frame as the LZ4
/// dictionary so moving the pen doesn't resend the entire stroke history.
/// A new stream always starts with an empty dictionary.
fn encode(json: &[u8], previous: &[u8]) -> Result<Vec<u8>> {
    let compressed = (json.len() >= 512).then(|| compress_with_dict(json, previous));
    let payload = compressed
        .as_deref()
        .filter(|data| data.len() < json.len())
        .unwrap_or(json);
    let mut frame = Vec::with_capacity(8 + payload.len());
    frame.extend_from_slice(&u32::try_from(json.len())?.to_be_bytes());
    frame.extend_from_slice(&u32::try_from(payload.len())?.to_be_bytes());
    frame.extend_from_slice(payload);
    Ok(frame)
}

async fn read_frame(
    reader: &mut (impl AsyncRead + Unpin),
    limit: usize,
    previous: &[u8],
) -> Result<Vec<u8>> {
    let size = reader.read_u32().await? as usize;
    let length = reader.read_u32().await? as usize;
    ensure!(
        length > 0 && length <= size && size <= limit,
        "Invalid presence frame size"
    );
    let mut data = vec![0; length];
    reader.read_exact(&mut data).await?;
    if length == size {
        return Ok(data);
    }
    let mut json = vec![0; size];
    ensure!(
        decompress_into_with_dict(&data, &mut json, previous)? == size,
        "Incomplete presence frame"
    );
    Ok(json)
}

/// One byte in the reverse direction acknowledges one complete frame,
/// independently of rendering or saving.
pub async fn send<T: Serialize>(
    stream: impl AsyncRead + AsyncWrite + Unpin,
    mut next: impl AsyncFnMut() -> Result<Option<T>>,
) -> Result<()> {
    let (mut reader, mut writer) = tokio::io::split(stream);
    let credits = Semaphore::new(WINDOW);
    let acknowledgements = async {
        loop {
            let ack = timeout(DEADLINE, reader.read_u8()).await??;
            ensure!(
                ack == 1 && credits.available_permits() < WINDOW,
                "Invalid presence acknowledgement"
            );
            credits.add_permits(1);
        }
    };
    let frames = async {
        let mut previous = Vec::new();
        loop {
            let credit = credits.acquire().await?;
            let Some(frame) = next().await? else {
                return Ok(());
            };
            let json = serde_json::to_vec(&frame)?;
            let data = encode(&json, &previous)?;
            previous = json;
            credit.forget();
            timeout(DEADLINE, writer.write_all(&data)).await??;
        }
    };
    tokio::select! {
        result = acknowledgements => result,
        result = frames => result,
    }
}

pub async fn receive<T: DeserializeOwned>(
    mut stream: impl AsyncRead + AsyncWrite + Unpin,
    limit: usize,
    mut accept: impl AsyncFnMut(T) -> Result<bool>,
) -> Result<()> {
    let mut previous = Vec::new();
    loop {
        previous = timeout(DEADLINE, read_frame(&mut stream, limit, &previous)).await??;
        if !accept(serde_json::from_slice(&previous)?).await? {
            return Ok(());
        }
        timeout(DEADLINE, stream.write_u8(1)).await??;
    }
}

impl Client {
    /// Run on the presence worker. False means the host only speaks the
    /// original RPC protocol. A closed source ends this session.
    pub fn publish_presence(
        &self,
        project: &str,
        mut next: impl AsyncFnMut() -> Option<Option<LiveView>>,
    ) -> Result<bool> {
        peer::runtime()?.block_on(async {
            let hello = Request::Present {
                project: project.to_owned(),
                session: uuid::Uuid::new_v4().simple().to_string(),
                view: None,
            };
            let Some(stream) = peer::upgrade(self, hello).await? else {
                return Ok(false);
            };
            send(stream, async || Ok(next().await)).await?;
            Ok(true)
        })
    }

    /// The callback returns false when its project has closed.
    pub fn subscribe_presence(
        &self,
        project: &str,
        mut accept: impl FnMut(PresencePage) -> bool,
    ) -> Result<bool> {
        peer::runtime()?.block_on(async {
            let hello = Request::WatchPresence {
                project: project.to_owned(),
                after: None,
            };
            let Some(stream) = peer::upgrade(self, hello).await? else {
                return Ok(false);
            };
            receive(stream, PAGE_LIMIT, async |page| Ok(accept(page))).await?;
            Ok(true)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn older_hosts_fall_back_without_consuming_the_first_sample() -> Result<()> {
        let id = iroh::SecretKey::generate().public();
        let (sender, mut connections) = tokio::sync::mpsc::channel(2);
        Client::register_host(id, sender)?;
        let client = Client::new(&format!("iroh://{id}"), "1".repeat(64))?;
        peer::runtime()?.spawn(async move {
            for body in ["true", r#"{"version":0,"peers":[]}"#] {
                let mut stream = connections.recv().await.unwrap();
                const REQUEST: &[u8] = b"POST /v1/sync HTTP/1.1";
                let mut start = [0; REQUEST.len()];
                stream.read_exact(&mut start).await.unwrap();
                assert_eq!(&start, REQUEST);
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                );
                stream.write_all(response.as_bytes()).await.unwrap();
            }
        });
        let project = "a".repeat(32);
        assert!(!client.publish_presence(&project, async || panic!("consumed sample"))?);
        assert!(!client.subscribe_presence(&project, |_| panic!("unexpected frame"))?);
        Ok(())
    }

    #[tokio::test]
    async fn a_delayed_ack_limits_sampling_and_resumes_with_the_latest_value() -> Result<()> {
        let (sender, mut reader) = tokio::io::duplex(4096);
        let latest = Cell::new(0);
        let samples = Cell::new(0);
        let write = send(sender, async || {
            samples.set(samples.get() + 1);
            Ok(Some(latest.get()))
        });
        let read = async {
            for _ in 0..WINDOW {
                assert_eq!(read_frame(&mut reader, 16, &[]).await?, b"0");
            }
            assert_eq!(samples.get(), WINDOW);
            latest.set(99);
            reader.write_u8(1).await?;
            assert_eq!(read_frame(&mut reader, 16, &[]).await?, b"99");
            assert_eq!(samples.get(), WINDOW + 1);
            Ok(())
        };
        tokio::select! {
            result = write => panic!("sender stopped: {result:?}"),
            result = timeout(Duration::from_secs(2), read) => result?,
        }
    }

    #[tokio::test]
    async fn growing_ink_reuses_only_the_previous_transmitted_frame() -> Result<()> {
        let drawing = |count| {
            let points = (0..count)
                .map(|i| format!("{i},{}", i * i))
                .collect::<Vec<_>>()
                .join(" ");
            serde_json::to_vec(&LiveView::Canvas {
                path: "test.canvas".into(),
                cursor: Some((count as f64, 42.)),
                ink: vec![serde_json::json!({"id":"pen", "points":points})],
            })
            .unwrap()
        };
        let first = drawing(500);
        let last = drawing(512);
        let frame = encode(&last, &first)?;
        assert!(frame.len() < last.len() / 4);
        assert_eq!(
            read_frame(&mut frame.as_slice(), VIEW_LIMIT, &first).await?,
            last
        );
        let fresh = encode(&last, &[])?;
        assert_eq!(
            read_frame(&mut fresh.as_slice(), VIEW_LIMIT, &[]).await?,
            last
        );
        Ok(())
    }

    #[tokio::test]
    async fn oversized_and_malformed_frames_are_rejected_before_delivery() {
        for (size, length) in [(VIEW_LIMIT + 1, 1), (64, 65), (128, 0), (256, 2)] {
            let mut frame = Vec::new();
            frame.extend_from_slice(&(size as u32).to_be_bytes());
            frame.extend_from_slice(&u32::to_be_bytes(length));
            frame.extend_from_slice(&[0, 0]);
            assert!(
                read_frame(&mut frame.as_slice(), VIEW_LIMIT, &[])
                    .await
                    .is_err()
            );
        }
    }
}
