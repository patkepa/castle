//! Attachments travel as bounded binary bodies on their own Iroh streams.
use super::{Client, digest, peer, valid_id};
use anyhow::{Result, ensure};
use std::time::Duration;

pub const MAX_CHUNK_BYTES: usize = 1024 * 1024;

fn route(project: &str, hash: &str, upload: bool) -> Result<peer::Route> {
    ensure!(
        valid_id(project, 32) && valid_id(hash, 64),
        "Invalid chunk address"
    );
    Ok(peer::Route::Chunk {
        path: format!("{}{project}/{hash}", peer::CHUNK_PREFIX),
        upload,
    })
}

impl Client {
    pub fn put_chunk(&self, project: &str, hash: &str, bytes: Vec<u8>) -> Result<()> {
        ensure!(
            bytes.len() <= MAX_CHUNK_BYTES && digest(&bytes) == hash,
            "Invalid local chunk"
        );
        let response = peer::call(
            self.peer,
            &self.credential,
            bytes,
            Duration::from_secs(60),
            4096,
            route(project, hash, true)?,
        )?;
        ensure!(response.is_empty(), "Invalid upload acknowledgement");
        Ok(())
    }

    pub fn get_chunk(&self, project: &str, hash: &str) -> Result<Vec<u8>> {
        let bytes = peer::call(
            self.peer,
            &self.credential,
            Vec::new(),
            Duration::from_secs(60),
            MAX_CHUNK_BYTES,
            route(project, hash, false)?,
        )?;
        ensure!(
            digest(&bytes) == hash,
            "Downloaded chunk failed integrity check"
        );
        Ok(bytes.to_vec())
    }
}
