//! Optional derived fields for a warm open. Parsing, source verification,
//! route assignment, wiki link resolution and validation always run first.
use super::*;
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};

const MAX_BYTES: usize = 96 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
struct Fields {
    headings: Vec<Heading>,
    excerpt: String,
    word_count: usize,
    search_text: String,
}

#[derive(Default)]
pub(super) struct Cache(HashMap<String, Fields>);

// The transformed Markdown can change when a different note is renamed.
// Include it and every input to create_search_text in the key.
fn key(note: &SourceNote) -> String {
    let mut hash = Sha256::new();
    serde_json::to_writer(
        &mut hash,
        &(
            &note.source_file,
            &note.title,
            &note.section_label,
            &note.relative_path,
            &note.aliases,
            &note.tags,
            &note.frontmatter,
        ),
    )
    .expect("note metadata serializes");
    hash.update(note.content.as_bytes());
    format!("{:x}", hash.finalize())
}

impl Cache {
    pub(super) fn load(path: &Path) -> Result<Self> {
        let mut file = fs::File::open(path)?;
        anyhow::ensure!(
            file.metadata()?.len() <= MAX_BYTES as u64,
            "Large note cache"
        );
        let mut checksum = [0; 32];
        file.read_exact(&mut checksum)?;
        let mut decoder = zstd::stream::read::Decoder::new(file)?;
        decoder.window_log_max(24)?;
        let mut data = Vec::new();
        decoder.take(MAX_BYTES as u64 + 1).read_to_end(&mut data)?;
        anyhow::ensure!(
            data.len() <= MAX_BYTES && Sha256::digest(&data)[..] == checksum,
            "Invalid note cache"
        );
        Ok(Self(serde_json::from_slice(&data)?))
    }

    pub(super) fn restore(&self, note: &mut SourceNote) -> bool {
        if self.0.is_empty() {
            return false;
        }
        let Some(fields) = self.0.get(&key(note)) else {
            return false;
        };
        note.headings.clone_from(&fields.headings);
        note.excerpt.clone_from(&fields.excerpt);
        note.word_count = fields.word_count;
        note.reading_minutes = usize::max(1, fields.word_count.div_ceil(220));
        note.search_text.clone_from(&fields.search_text);
        true
    }
}

impl CastleCompilation {
    /// This cache is local to the installed app and can be discarded at any
    /// time. Never make publishing or saving a project depend on it.
    pub fn cache_derived_fields(&self, path: &Path) -> Result<()> {
        let notes = &self.compiled_notes;
        let size = notes.iter().map(|n| n.search_text.len()).sum::<usize>();
        if size > MAX_BYTES || (notes.len() < 512 && size < 8 * 1024 * 1024) {
            return Ok(());
        }
        let parent = path.parent().context("Missing note cache directory")?;
        fs::create_dir_all(parent)?;
        let mut data = Vec::new();
        data.push(b'{');
        for (i, note) in notes.iter().enumerate() {
            if i != 0 {
                data.push(b',');
            }
            serde_json::to_writer(&mut data, &key(note))?;
            data.push(b':');
            serde_json::to_writer(
                &mut data,
                &Fields {
                    headings: note.headings.clone(),
                    excerpt: note.excerpt.clone(),
                    word_count: note.word_count,
                    search_text: note.search_text.clone(),
                },
            )?;
            if data.len() >= MAX_BYTES {
                return Ok(());
            }
        }
        data.push(b'}');
        let mut file = tempfile::NamedTempFile::new_in(parent)?;
        file.write_all(&Sha256::digest(&data))?;
        let mut encoder = zstd::stream::write::Encoder::new(&mut file, 1)?;
        encoder.write_all(&data)?;
        encoder.finish()?;
        file.persist(path)?;
        Ok(())
    }
}
