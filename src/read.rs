//! Reading archives.
//!
//! The reader's job is in two halves:
//!
//! 1. **Locate and parse the central directory.** The CD is the
//!    authoritative file listing. Find it by seeking to the end of the
//!    archive, scanning backward for the EOCD signature, and following the
//!    `cd_offset` pointer the EOCD gives us.
//!
//! 2. **Extract a file by name.** Look up the entry in the CD, seek to
//!    its `local_header_offset`, parse the local file header, read
//!    `compressed_size` bytes of data, and verify the CRC.
//!
//! The two halves correspond to the two ways a tool typically consumes a
//! ZIP archive: list the contents quickly, then extract on demand. The
//! format is friendly to both because the CD is small and contiguous,
//! while each file's bytes can be streamed independently.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

use crate::crc32::crc32;
use crate::spec::{
    CDFH_SIGNATURE, CentralDirHeader, EOCD_SIGNATURE, EndOfCentralDir,
    LFH_SIGNATURE, LocalFileHeader, METHOD_STORED,
};

/// A logical entry in the archive, derived from a central-directory record.
#[derive(Debug, Clone)]
pub struct Entry {
    pub name: String,
    pub compressed_size: u32,
    pub uncompressed_size: u32,
    pub crc32: u32,
    pub method: u16,
    /// Offset (from the start of the archive) of this entry's local header.
    pub local_header_offset: u32,
}

/// A read-only handle to a ZIP archive.
///
/// On `open`, we parse the central directory eagerly so callers can list
/// entries without further I/O. File *bodies* are only read on demand,
/// when `read` is called for a specific name.
pub struct ZipArchive {
    file: File,
    entries: Vec<Entry>,
}

impl ZipArchive {
    /// Open an archive at the given path and parse its directory.
    pub fn open<P: AsRef<Path>>(path: P) -> io::Result<Self> {
        let mut file = File::open(path)?;
        let eocd = find_eocd(&mut file)?;
        let entries = read_central_directory(&mut file, &eocd)?;
        Ok(ZipArchive { file, entries })
    }

    /// All entries in the archive, in the order they appear in the central
    /// directory (which is conventionally also their write order).
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// Read the (uncompressed) contents of the entry with the given name.
    ///
    /// This only supports `method == 0` (stored). The CRC is verified
    /// against the value recorded in the central directory.
    pub fn read(&mut self, name: &str) -> io::Result<Vec<u8>> {
        // Look up the entry. We clone the small descriptor so we can drop
        // the borrow on `self.entries` before mutating `self.file`.
        let entry = self.entries.iter()
            .find(|e| e.name == name)
            .cloned()
            .ok_or_else(|| io::Error::new(
                io::ErrorKind::NotFound,
                format!("no entry named {:?}", name),
            ))?;

        if entry.method != METHOD_STORED {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                format!("compression method {} not supported (only stored=0)", entry.method),
            ));
        }

        // Seek to the local file header. Note: the LFH and CDFH agree on
        // most fields, but the spec considers the LFH authoritative for
        // the file *name* and the CDFH authoritative for the file *data*
        // sizes/CRC. We trust the CD here since we've already parsed it.
        self.file.seek(SeekFrom::Start(entry.local_header_offset as u64))?;
        let mut sig_buf = [0u8; 4];
        self.file.read_exact(&mut sig_buf)?;
        if u32::from_le_bytes(sig_buf) != LFH_SIGNATURE {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "expected local file header signature",
            ));
        }
        let lfh = LocalFileHeader::read_after_signature(&mut self.file)?;

        // The file data starts immediately after the LFH (name and extras
        // are part of the header, so we don't need to seek explicitly —
        // we're already at the right place).
        let mut data = vec![0u8; entry.compressed_size as usize];
        self.file.read_exact(&mut data)?;

        // Sanity check: the CRC we just computed over the bytes should
        // match what the directory claims.
        let actual = crc32(&data);
        if actual != entry.crc32 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("CRC mismatch for {:?}: header={:#010x} computed={:#010x}",
                    entry.name, entry.crc32, actual),
            ));
        }

        // Suppress unused warning; we keep the parsed LFH around for clarity
        // in case a real implementation wanted to e.g. consult `lfh.flags`.
        let _ = lfh;
        Ok(data)
    }
}

/// Scan backward from the end of the file looking for the EOCD signature.
///
/// The EOCD's only fixed property is its 4-byte signature — its position
/// depends on the optional trailing comment, which can be up to 65535 bytes
/// long. So we read the last (22 + 65535) bytes and search them.
///
/// In a hardened reader you'd worry about false positives (the signature
/// bytes could appear inside file data, though only in archives with very
/// large comments). Robust scanners parse the candidate EOCD and verify
/// the comment length lines up with the remaining bytes.
fn find_eocd(file: &mut File) -> io::Result<EndOfCentralDir> {
    const EOCD_MIN: u64 = 22;          // EOCD with empty comment
    const MAX_COMMENT: u64 = 65535;    // u16 max
    const SEARCH_WINDOW: u64 = EOCD_MIN + MAX_COMMENT;

    let len = file.seek(SeekFrom::End(0))?;
    if len < EOCD_MIN {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "file too small to be a ZIP"));
    }

    let window_start = len.saturating_sub(SEARCH_WINDOW);
    let window_size = (len - window_start) as usize;
    file.seek(SeekFrom::Start(window_start))?;
    let mut window = vec![0u8; window_size];
    file.read_exact(&mut window)?;

    // Walk backwards. The signature in little-endian bytes is `50 4B 05 06`.
    let sig = EOCD_SIGNATURE.to_le_bytes();
    let mut idx = window.len().saturating_sub(4) as isize;
    while idx >= 0 {
        let i = idx as usize;
        if window[i..i + 4] == sig {
            // Seek to just past the signature and parse the rest.
            let abs = window_start + idx as u64 + 4;
            file.seek(SeekFrom::Start(abs))?;
            return EndOfCentralDir::read_after_signature(file);
        }
        idx -= 1;
    }
    Err(io::Error::new(io::ErrorKind::InvalidData, "no end-of-central-directory record found"))
}

/// Read every CDFH starting at `eocd.cd_offset`, producing `Entry` summaries.
fn read_central_directory(file: &mut File, eocd: &EndOfCentralDir) -> io::Result<Vec<Entry>> {
    file.seek(SeekFrom::Start(eocd.cd_offset as u64))?;
    let mut entries = Vec::with_capacity(eocd.cd_entries_total as usize);

    for _ in 0..eocd.cd_entries_total {
        let mut sig_buf = [0u8; 4];
        file.read_exact(&mut sig_buf)?;
        if u32::from_le_bytes(sig_buf) != CDFH_SIGNATURE {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "expected central directory file header signature",
            ));
        }
        let cdfh = CentralDirHeader::read_after_signature(file)?;
        // ZIP names are bytes; modern files use UTF-8. We do a lossy decode
        // for simplicity. A robust reader would honor the UTF-8 flag (bit 11
        // of the general purpose bit flag) and fall back to CP437 otherwise.
        let name = String::from_utf8_lossy(&cdfh.file_name).into_owned();
        entries.push(Entry {
            name,
            compressed_size: cdfh.compressed_size,
            uncompressed_size: cdfh.uncompressed_size,
            crc32: cdfh.crc32,
            method: cdfh.method,
            local_header_offset: cdfh.local_header_offset,
        });
    }
    Ok(entries)
}
