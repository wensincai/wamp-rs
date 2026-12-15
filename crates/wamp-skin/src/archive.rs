//! ZIP extraction for `.wsz` skins. Port of `SkinParserUtils.extractZip`
//! (Swift + ZIPFoundation), including the zip-bomb caps and the
//! damaged-entry-must-not-abort policy.

use std::collections::HashMap;
use std::io::Read;

/// Extracts all entries from a ZIP into `[lowercased basename: data]`.
/// Last write wins. Path components and case are stripped — only the
/// filename matters.
///
/// - Per-entry cap: 32 MiB uncompressed.
/// - Total cap: 96 MiB.
/// - A single damaged or oversized entry (bad CRC, exotic method) is skipped:
///   decades-old archives are frequently slightly broken. Required-file
///   validation later catches the case where the entry actually mattered.
pub fn extract_zip(data: &[u8]) -> Result<HashMap<String, Vec<u8>>, ZipError> {
    const PER_ENTRY_CAP: u64 = 32 * 1024 * 1024;
    const TOTAL_CAP: u64 = 96 * 1024 * 1024;

    let mut reader =
        zip::ZipArchive::new(std::io::Cursor::new(data)).map_err(|_| ZipError::InvalidArchive)?;

    let mut entries: HashMap<String, Vec<u8>> = HashMap::new();
    let mut total_bytes: u64 = 0;

    for i in 0..reader.len() {
        let (path, bytes_read) = {
            let file = match reader.by_index(i) {
                Ok(f) => f,
                Err(_) => continue,
            };
            if file.is_dir() {
                continue;
            }
            if file.size() > PER_ENTRY_CAP {
                continue;
            }
            let path = file.name().to_string();
            let mut bytes = Vec::new();
            // Read with a hard bound so a lying local header cannot balloon memory.
            let mut reader = file.take(PER_ENTRY_CAP + 1);
            match std::io::copy(&mut reader, &mut bytes) {
                Ok(_) if bytes.len() as u64 <= PER_ENTRY_CAP => {}
                _ => continue, // damaged / oversized entry
            }
            (path, bytes)
        };
        total_bytes += bytes_read.len() as u64;
        if total_bytes > TOTAL_CAP {
            break;
        }
        let basename = path.replace('\\', "/");
        let basename = basename.rsplit('/').next().unwrap_or("").to_lowercase();
        if !basename.is_empty() {
            entries.insert(basename, bytes_read);
        }
    }
    Ok(entries)
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ZipError {
    #[error("skin file is not a valid ZIP archive")]
    InvalidArchive,
}
