//! Use a separate test process because the client hosts one local peer.
use anyhow::{Context, Result};
use castle_sync::{Client, digest};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

#[test]
fn transfers_binary_chunks_directly_and_checks_both_digests() -> Result<()> {
    let host = "5866666666666666666666666666666666666666666666666666666666666666";
    let (sender, mut streams) = tokio::sync::mpsc::channel(4);
    Client::register_host(host.parse()?, sender)?;
    let project = "a".repeat(32);
    let data = [0, 255, 1];
    let hash = digest(&data);
    let path = format!("/v2/chunks/{project}/{hash}");
    let server = std::thread::spawn(move || -> Result<()> {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(serve(&mut streams, path, data))
    });
    let client = || Client::new(&format!("iroh://{host}"), "b".repeat(64));
    let uploader = client()?;
    assert!(uploader.put_chunk(&project, &hash, vec![4]).is_err());
    uploader.put_chunk(&project, &hash, data.to_vec())?;
    let downloader = client()?;
    assert_eq!(downloader.get_chunk(&project, &hash)?, data);
    let error = downloader.get_chunk(&project, &hash).unwrap_err();
    assert!(error.to_string().contains("integrity check"));
    server.join().unwrap()
}

async fn serve(
    streams: &mut tokio::sync::mpsc::Receiver<tokio::io::DuplexStream>,
    path: String,
    data: [u8; 3],
) -> Result<()> {
    for (method, response) in [("PUT", &[][..]), ("GET", &data[..]), ("GET", b"bad")] {
        let mut stream = streams.recv().await.context("Missing chunk request")?;
        let mut reader = BufReader::new(&mut stream);
        let mut request = String::new();
        reader.read_line(&mut request).await?;
        assert_eq!(request.trim(), format!("{method} {path} HTTP/1.1"));
        let mut length = 0;
        let mut binary = false;
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).await?;
            let line = line.trim().to_ascii_lowercase();
            if line.is_empty() {
                break;
            }
            if let Some(size) = line.strip_prefix("content-length:") {
                length = size.trim().parse()?;
            }
            binary |= line == "content-type: application/octet-stream";
        }
        assert!(binary);
        let mut body = vec![0; length];
        reader.read_exact(&mut body).await?;
        assert_eq!(body, if method == "PUT" { &data[..] } else { &[][..] });
        let status = format!(
            "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
            response.len()
        );
        stream.write_all(status.as_bytes()).await?;
        stream.write_all(response).await?;
    }
    Ok(())
}
