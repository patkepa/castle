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

mod wire;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protocol {
    Json,
    Protobuf,
}

impl Protocol {
    pub fn name(self) -> &'static str {
        match self {
            Self::Json => "castle-presence/1",
            Self::Protobuf => "castle-presence/2",
        }
    }

    pub fn negotiate(headers: &hyper::HeaderMap) -> Option<Self> {
        [Self::Protobuf, Self::Json].into_iter().find(|protocol| {
            headers
                .get_all("upgrade")
                .iter()
                .any(|value| value == protocol.name())
        })
    }

    pub async fn receive_views(
        self,
        stream: impl AsyncRead + AsyncWrite + Unpin,
        accept: impl AsyncFnMut(Option<LiveView>) -> Result<bool>,
    ) -> Result<()> {
        receive(self, stream, accept).await
    }

    pub async fn send_pages(
        self,
        stream: impl AsyncRead + AsyncWrite + Unpin,
        next: impl AsyncFnMut() -> Result<Option<PresencePage>>,
    ) -> Result<()> {
        send(self, stream, next).await
    }
}

const VIEW_LIMIT: usize = 64 * 1024;
const PAGE_LIMIT: usize = 2 * 1024 * 1024;
const WINDOW: usize = 6;
const DEADLINE: Duration = Duration::from_secs(12);

trait Snapshot: Serialize + DeserializeOwned + Clone {
    const LIMIT: usize;
    fn protobuf(&self, previous: Option<&Self>) -> Vec<u8>;
    fn from_protobuf(bytes: &[u8], previous: Option<&Self>) -> Result<Self>;
}

/// Each end keeps the same two baselines. Only frames that actually travel
/// over this stream advance them. Reconnects always start with a full view.
struct Codec<T> {
    protocol: Protocol,
    dictionary: Vec<u8>,
    previous: Option<T>,
}

impl<T: Snapshot> Codec<T> {
    fn new(protocol: Protocol) -> Self {
        Self {
            protocol,
            dictionary: Vec::new(),
            previous: None,
        }
    }

    fn pack(&mut self, frame: T) -> Result<Vec<u8>> {
        let bytes = match self.protocol {
            Protocol::Json => serde_json::to_vec(&frame)?,
            Protocol::Protobuf => frame.protobuf(self.previous.as_ref()),
        };
        ensure!(
            !bytes.is_empty() && bytes.len() <= T::LIMIT,
            "Invalid presence frame size"
        );
        let data = encode(&bytes, &self.dictionary)?;
        self.dictionary = bytes;
        if self.protocol == Protocol::Protobuf {
            self.previous = Some(frame);
        }
        Ok(data)
    }

    async fn read(&mut self, stream: &mut (impl AsyncRead + Unpin)) -> Result<T> {
        self.dictionary = read_frame(stream, T::LIMIT, &self.dictionary).await?;
        match self.protocol {
            Protocol::Json => Ok(serde_json::from_slice(&self.dictionary)?),
            Protocol::Protobuf => {
                let frame = T::from_protobuf(&self.dictionary, self.previous.as_ref())?;
                self.previous = Some(frame.clone());
                Ok(frame)
            }
        }
    }
}

/// The first two words are the uncompressed and payload sizes in network order.
/// Equal sizes mean uncompressed bytes. Reuse the last transmitted frame as the LZ4
/// dictionary so moving the pen doesn't resend the entire stroke history.
/// A new stream always starts with an empty dictionary.
fn encode(plain: &[u8], previous: &[u8]) -> Result<Vec<u8>> {
    let compressed = (plain.len() >= 512).then(|| compress_with_dict(plain, previous));
    let payload = compressed
        .as_deref()
        .filter(|data| data.len() < plain.len())
        .unwrap_or(plain);
    let mut frame = Vec::with_capacity(8 + payload.len());
    frame.extend_from_slice(&u32::try_from(plain.len())?.to_be_bytes());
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
    let mut plain = vec![0; size];
    ensure!(
        decompress_into_with_dict(&data, &mut plain, previous)? == size,
        "Incomplete presence frame"
    );
    Ok(plain)
}

/// One byte in the reverse direction acknowledges one complete frame,
/// independently of rendering or saving.
async fn send<T: Snapshot>(
    protocol: Protocol,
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
        let mut codec = Codec::new(protocol);
        loop {
            let credit = credits.acquire().await?;
            let Some(frame) = next().await? else {
                return Ok(());
            };
            let data = codec.pack(frame)?;
            credit.forget();
            timeout(DEADLINE, writer.write_all(&data)).await??;
        }
    };
    tokio::select! {
        result = acknowledgements => result,
        result = frames => result,
    }
}

async fn receive<T: Snapshot>(
    protocol: Protocol,
    mut stream: impl AsyncRead + AsyncWrite + Unpin,
    mut accept: impl AsyncFnMut(T) -> Result<bool>,
) -> Result<()> {
    let mut codec = Codec::new(protocol);
    loop {
        let frame = timeout(DEADLINE, codec.read(&mut stream)).await??;
        if !accept(frame).await? {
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
            let Some((protocol, stream)) = peer::upgrade(self, hello).await? else {
                return Ok(false);
            };
            send(protocol, stream, async || Ok(next().await)).await?;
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
            let Some((protocol, stream)) = peer::upgrade(self, hello).await? else {
                return Ok(false);
            };
            receive(protocol, stream, async |page| Ok(accept(page))).await?;
            Ok(true)
        })
    }
}

#[cfg(test)]
mod tests;
