use std::io::Read;

use anyhow::{Context, Result, bail, ensure};
use flate2::read::DeflateDecoder;

const DIRECTORY_END: &[u8] = b"PK\x05\x06";
const CENTRAL_ENTRY: &[u8] = b"PK\x01\x02";
const LOCAL_ENTRY: &[u8] = b"PK\x03\x04";
const CONTENT_NAME: &[u8] = b"content.xml";
pub(super) const MAX_XML_BYTES: usize = 32 * 1024 * 1024;

pub(super) fn content_xml(archive: &[u8]) -> Result<String> {
    let directory_offset = archive
        .len()
        .checked_sub(22)
        .context("Not an ODS archive")?;
    let end = (archive.len().saturating_sub(65_557)..=directory_offset)
        .rev()
        .find(|&offset| {
            &archive[offset..offset + 4] == DIRECTORY_END
                && offset + 22 + usize::from(u16_at(&archive[offset..], 20)) == archive.len()
        })
        .context("Not an ODS archive")?;

    let footer = &archive[end..end + 22];
    let entries = u16_at(footer, 10);
    ensure!(
        u16_at(footer, 4) == 0 && u16_at(footer, 6) == 0 && u16_at(footer, 8) == entries,
        "Split ODS archives are unsupported."
    );
    let start = u32_at(footer, 16);
    let central = range(&archive[..end], start, u32_at(footer, 12))?;
    let mut offset = 0;
    for _ in 0..entries {
        let header = range(central, offset, 46)?;
        ensure!(
            &header[..4] == CENTRAL_ENTRY,
            "Invalid ODS directory entry."
        );
        let name_length = usize::from(u16_at(header, 28));
        let name = range(central, offset + 46, name_length)?;
        if name == CONTENT_NAME {
            return decode_content(&archive[..start], header);
        }
        let trailing_length = usize::from(u16_at(header, 30)) + usize::from(u16_at(header, 32));
        offset += 46 + name_length + trailing_length;
    }
    bail!("The ODS file is missing content.xml.");
}

fn decode_content(archive: &[u8], entry: &[u8]) -> Result<String> {
    let flags = u16_at(entry, 8);
    ensure!(
        flags & 1 == 0,
        "Password-protected ODS files cannot be previewed."
    );
    let length = u32_at(entry, 24);
    ensure!(
        length <= MAX_XML_BYTES,
        "The spreadsheet content exceeds the preview limit."
    );
    let offset = u32_at(entry, 42);
    let header = range(archive, offset, 30)?;
    let method = u16_at(entry, 10);
    ensure!(
        &header[..4] == LOCAL_ENTRY && u16_at(header, 8) == method && u16_at(header, 6) == flags,
        "Invalid ODS content header."
    );
    let name_length = usize::from(u16_at(header, 26));
    ensure!(
        range(archive, offset + 30, name_length)? == CONTENT_NAME,
        "Invalid ODS content name."
    );
    let start = offset + 30 + name_length + usize::from(u16_at(header, 28));
    let compressed = range(archive, start, u32_at(entry, 20))?;
    let bytes = match method {
        0 => {
            ensure!(compressed.len() == length, "Invalid ODS content size.");
            compressed.to_vec()
        }
        8 => {
            let mut output = Vec::new();
            DeflateDecoder::new(compressed)
                .take(length as u64 + 1)
                .read_to_end(&mut output)
                .context("Cannot decompress the ODS content.")?;
            output
        }
        _ => bail!("This ODS file uses an unsupported ZIP compression method."),
    };
    ensure!(
        bytes.len() == length && crc32fast::hash(&bytes) as usize == u32_at(entry, 16),
        "The ODS content is incomplete or damaged."
    );
    String::from_utf8(bytes).context("The ODS content is not UTF-8.")
}

fn range(bytes: &[u8], offset: usize, length: usize) -> Result<&[u8]> {
    bytes
        .get(offset..offset.saturating_add(length))
        .context("The ODS archive is truncated.")
}

fn u16_at(header: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([header[offset], header[offset + 1]])
}

fn u32_at(header: &[u8], offset: usize) -> usize {
    u32::from_le_bytes([
        header[offset],
        header[offset + 1],
        header[offset + 2],
        header[offset + 3],
    ]) as usize
}
