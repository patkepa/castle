//! Keep the relational catalog small. A block holds neighboring search
//! documents and a separate frame of Markdown for context reads. A query
//! never has to decompress the Markdown, even for a very common word.
use std::{
    collections::BTreeMap,
    ops::Range,
    sync::{Arc, OnceLock},
};
use turso::Connection;

use anyhow::{Context, Result, ensure};
use castle_core::{IndexNote, normalize_search_text};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use zstd::bulk::{Compressor, Decompressor};

use crate::chunk_note;

const TARGET_BYTES: usize = 512 * 1024;
pub(crate) const MAX_NOTES: usize = 64;
// One large note can exceed the batch target. Bound both the decoder
// window and the allocation implied by a frame from a damaged cache.
const MAX_FRAME_BYTES: usize = 256 * 1024 * 1024;

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Document {
    pub note_id: String,
    pub record_id: Option<String>,
    pub title: String,
    pub route: String,
    pub source_file: String,
    pub source_revision: String,
    pub section: String,
    pub record_type: Option<String>,
    pub status: String,
    pub modified_at: String,
    pub pinned: bool,
    pub aliases: String,
    pub tags: String,
    pub text: String,
    pub passages: Vec<Passage>,
}

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Passage {
    pub key: String,
    pub heading: String,
    pub start_line: usize,
    pub end_line: usize,
    pub excerpt: String,
    text: PassageText,
}

// Plain passages usually occur verbatim in the normalized document.
// Keep a separate string for Markdown syntax and code omitted by the compiler.
#[derive(Debug, Serialize, Deserialize)]
enum PassageText {
    Span(Range<usize>),
    Literal(String),
}

impl Passage {
    pub fn text<'a>(&'a self, document: &'a Document) -> Result<&'a str> {
        match &self.text {
            PassageText::Span(range) => document
                .text
                .get(range.clone())
                .context("Invalid passage span"),
            PassageText::Literal(text) => Ok(text),
        }
    }
}

impl Document {
    pub fn build(note: &IndexNote) -> (Self, usize) {
        let text = normalize_search_text(&note.search_text);
        let mut cursor = 0;
        let mut passages = Vec::new();
        for chunk in chunk_note(note) {
            // Search only a bounded distance beyond the next expected
            // passage so many unmatched code blocks still take linear time.
            let len = chunk.search_text.len();
            let end = text.floor_char_boundary((cursor + len + 4096).min(text.len()));
            let passage_text = if let Some(offset) = text[cursor..end].find(&chunk.search_text) {
                let start = cursor + offset;
                cursor = start + len;
                PassageText::Span(start..cursor)
            } else {
                PassageText::Literal(chunk.search_text)
            };
            passages.push(Passage {
                key: chunk.chunk_key,
                heading: chunk.heading_path,
                start_line: chunk.start_line,
                end_line: chunk.end_line,
                excerpt: plain_excerpt(&chunk.plain_text, 360),
                text: passage_text,
            });
        }
        // A title-only note has a search preview but no body chunks.
        let chunk_count = passages.len();
        if passages.is_empty() {
            passages.push(Passage {
                key: note.note_id.clone(),
                heading: String::new(),
                start_line: note.source_line_offset + 1,
                end_line: note.source_line_offset + 1,
                excerpt: plain_excerpt(&note.title, 360),
                text: PassageText::Span(0..text.len()),
            });
        }
        let document = Self {
            note_id: note.note_id.clone(),
            record_id: note.record_id.clone(),
            title: note.title.clone(),
            route: note.route.clone(),
            source_file: note.source_file.clone(),
            source_revision: note.source_revision.clone(),
            section: note.section.clone(),
            record_type: note.record_type.clone(),
            status: note.status.clone(),
            modified_at: note.modified_at.clone(),
            pinned: note.pinned,
            aliases: normalize_search_text(&note.aliases.join(" ")),
            tags: normalize_search_text(&note.tags.join(" ")),
            text,
            passages,
        };
        (document, chunk_count)
    }
}

pub(crate) fn batches<'a>(
    notes: impl Iterator<Item = &'a IndexNote>,
) -> impl Iterator<Item = Vec<&'a IndexNote>> {
    let mut notes = notes.peekable();
    std::iter::from_fn(move || {
        let mut batch = Vec::new();
        let mut size = 0;
        while let Some(note) = notes.peek() {
            let bytes = note.compiled_markdown.len() + note.search_text.len();
            if !batch.is_empty() && (batch.len() >= MAX_NOTES || size + bytes > TARGET_BYTES) {
                break;
            }
            size += bytes;
            batch.push(notes.next().unwrap());
        }
        (!batch.is_empty()).then_some(batch)
    })
}

// Verify compressed bytes without expanding every note body during startup.
pub(crate) fn checksum(id: i64, documents: &[u8], markdown: &[u8]) -> Vec<u8> {
    let mut digest = Sha256::new();
    digest.update(id.to_le_bytes());
    digest.update((documents.len() as u64).to_le_bytes());
    digest.update(documents);
    digest.update(markdown);
    digest.finalize().to_vec()
}

pub(crate) fn encode(compressor: &mut Compressor<'_>, value: &impl Serialize) -> Result<Vec<u8>> {
    let data = serde_json::to_vec(value)?;
    ensure!(data.len() <= MAX_FRAME_BYTES, "Index block is too large");
    Ok(compressor.compress(&data)?)
}

fn frame_size(data: &[u8]) -> Result<usize> {
    let size = zstd::zstd_safe::get_frame_content_size(data)
        .ok()
        .flatten()
        .context("Missing index block size")?;
    ensure!(size <= MAX_FRAME_BYTES as u64, "Index block is too large");
    Ok(size as usize)
}

pub(crate) fn decode<T: DeserializeOwned>(data: &[u8]) -> Result<T> {
    let size = frame_size(data)?;
    let mut decoder = Decompressor::new()?;
    decoder.window_log_max(24)?;
    let bytes = decoder.decompress(data, size)?;
    ensure!(bytes.len() == size, "Incomplete index block");
    Ok(serde_json::from_slice(&bytes)?)
}

fn plain_excerpt(markdown: &str, maximum_characters: usize) -> String {
    let plain = markdown
        .lines()
        .filter(|line| !line.trim_start().starts_with("```"))
        .map(|line| {
            line.trim()
                .trim_start_matches(['#', '>', '-', '*', '+', ' '])
        })
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .replace(['`', '*', '_'], "");
    let mut result = plain.chars().take(maximum_characters).collect::<String>();
    if plain.chars().count() > maximum_characters {
        result.push('…');
    }
    result
}

// The cache belongs to the reader, outside the process-wide database
// handle cache. Keep a prefix measured in decoded bytes and stream the rest.
const MAX_CACHED_DOCUMENT_BYTES: usize = 96 * 1024 * 1024;

#[derive(Debug)]
struct CachedBlock {
    checksum: Vec<u8>,
    documents: Vec<Document>,
}

#[derive(Debug, Default)]
pub(crate) struct SearchCache {
    blocks: BTreeMap<i64, Arc<CachedBlock>>,
    complete: bool,
}

impl SearchCache {
    pub async fn load(
        connection: &Connection,
        previous: Option<&Self>,
        budget: usize,
    ) -> Result<Self> {
        let mut rows = connection
            .query(
                "SELECT block_id, checksum, documents FROM search_blocks ORDER BY block_id",
                (),
            )
            .await?;
        let mut remaining = budget;
        let mut blocks = BTreeMap::new();
        while let Some(row) = rows.next().await? {
            let id = row.get::<i64>(0)?;
            let checksum = row.get::<Vec<u8>>(1)?;
            let data = row.get::<Vec<u8>>(2)?;
            let size = frame_size(&data)?;
            if size > remaining {
                return Ok(Self {
                    blocks,
                    complete: false,
                });
            }
            remaining -= size;
            let block = if let Some(old) = previous.and_then(|cache| cache.blocks.get(&id))
                && old.checksum == checksum
            {
                Arc::clone(old)
            } else {
                Arc::new(CachedBlock {
                    checksum,
                    documents: decode(&data)?,
                })
            };
            blocks.insert(id, block);
        }
        Ok(Self {
            blocks,
            complete: true,
        })
    }

    pub async fn prepare<'a>(
        connection: &Connection,
        cache: &'a OnceLock<Self>,
        previous: Option<&Self>,
    ) -> Result<&'a Self> {
        if let Some(ready) = cache.get() {
            return Ok(ready);
        }
        let loaded = Self::load(connection, previous, MAX_CACHED_DOCUMENT_BYTES).await?;
        Ok(cache.get_or_init(|| loaded))
    }

    pub async fn visit(
        &self,
        connection: &Connection,
        mut visit: impl FnMut(&Document) -> Result<()>,
    ) -> Result<()> {
        for block in self.blocks.values() {
            block.documents.iter().try_for_each(&mut visit)?;
        }
        if !self.complete {
            let last = self.blocks.last_key_value().map_or(0, |(&id, _)| id);
            let mut rows = connection
                .query(
                    "SELECT documents FROM search_blocks WHERE block_id > ?1 ORDER BY block_id",
                    [last],
                )
                .await?;
            while let Some(row) = rows.next().await? {
                let documents: Vec<Document> = decode(&row.get::<Vec<u8>>(0)?)?;
                documents.iter().try_for_each(&mut visit)?;
            }
        }
        Ok(())
    }
}
