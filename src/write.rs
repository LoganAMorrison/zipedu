//! Writing and appending to archives.
//!
//! ZIP's layout makes both operations satisfyingly mechanical:
//!
//! * **Creating from scratch.** Write a local file header + data per file.
//!   Once all files are written, remember where the cursor is now — that's
//!   the start of the central directory. Write each CDFH back-to-back.
//!   Finally write the EOCD, which records the CD's offset and size.
//!
//! * **Appending.** The central directory is "removable" — its position
//!   is recorded in the EOCD but nothing points *into* it from the file
//!   bodies. So to append, we locate the old CD via the EOCD, copy its
//!   entries into memory, and seek the write cursor back to where the old
//!   CD started. New file bytes then overwrite the old CD+EOCD, and after
//!   them we write a *merged* CD (old entries + new entries) and a fresh
//!   EOCD.
//!
//! This is why ZIP append is cheap: you don't have to rewrite any of the
//! existing file payloads, only the small footer.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

use crate::crc32::crc32;
use crate::datetime::DosDateTime;
use crate::read::ZipArchive;
use crate::spec::{
    CDFH_SIGNATURE, CentralDirHeader, EOCD_SIGNATURE, EndOfCentralDir,
    LFH_SIGNATURE, LocalFileHeader,
    METHOD_STORED, VERSION_NEEDED_STORED,
};

/// Everything we need to remember about a written file so we can emit
/// its central-directory record later.
///
/// When opening for append, we prefill the writer with one of these per
/// existing entry by reading them back out of the old CD.
#[derive(Debug, Clone)]
struct PendingEntry {
    name: Vec<u8>,
    crc32: u32,
    compressed_size: u32,
    uncompressed_size: u32,
    method: u16,
    mod_time: u16,
    mod_date: u16,
    local_header_offset: u32,
}

/// Mutable writer over a backing file.
pub struct ZipWriter {
    file: File,
    /// Where new bytes should be written next.
    cursor: u64,
    /// Accumulated entries — one per file that will appear in the CD.
    entries: Vec<PendingEntry>,
    /// Default timestamp used for newly-added entries.
    default_dt: DosDateTime,
}

impl ZipWriter {
    // ---------------------------------------------------------------------
    // Constructors
    // ---------------------------------------------------------------------

    /// Create a brand-new archive at `path`, truncating any existing file.
    ///
    /// Nothing is written until you call `add_file` and `finish`.
    pub fn create<P: AsRef<Path>>(path: P) -> io::Result<Self> {
        let file = OpenOptions::new()
            .read(true).write(true).create(true).truncate(true)
            .open(path)?;
        Ok(ZipWriter {
            file,
            cursor: 0,
            entries: Vec::new(),
            default_dt: DosDateTime::DEFAULT,
        })
    }

    /// Open an existing archive for appending.
    ///
    /// This reads the existing central directory into memory, seeks the
    /// write cursor to where that CD started, and prepares to write new
    /// files on top of it. Calling `finish` will then write a merged CD
    /// and a new EOCD.
    pub fn append<P: AsRef<Path>>(path: P) -> io::Result<Self> {
        // Read entries via the reader so we get free format validation.
        let archive = ZipArchive::open(&path)?;
        // We need the cd_offset to know where to start writing. The reader
        // doesn't expose it, so re-read the EOCD via a quick second pass.
        let cd_offset = locate_cd_offset(&path)?;

        // Translate read::Entry -> PendingEntry. We need the names as raw
        // bytes for round-tripping; re-encoding the lossy UTF-8 form is
        // fine for the educational case (and for pure-ASCII names, which
        // is all anyone using this library is likely to produce).
        let mut entries: Vec<PendingEntry> = Vec::with_capacity(archive.entries().len());
        for e in archive.entries() {
            // We didn't preserve mod_time/mod_date through the reader's
            // simplified Entry struct, so default them. A real implementation
            // would carry them through. (Documented as an educational
            // simplification.)
            entries.push(PendingEntry {
                name: e.name.as_bytes().to_vec(),
                crc32: e.crc32,
                compressed_size: e.compressed_size,
                uncompressed_size: e.uncompressed_size,
                method: e.method,
                mod_time: DosDateTime::DEFAULT.dos_time(),
                mod_date: DosDateTime::DEFAULT.dos_date(),
                local_header_offset: e.local_header_offset,
            });
        }

        // Reopen the file for writing and seek to where the old CD started.
        // From this point on, the file logically ends at `cursor`; the old
        // CD+EOCD bytes that sit beyond it will get overwritten on `finish`.
        let mut file = OpenOptions::new().read(true).write(true).open(&path)?;
        file.seek(SeekFrom::Start(cd_offset as u64))?;

        Ok(ZipWriter {
            file,
            cursor: cd_offset as u64,
            entries,
            default_dt: DosDateTime::DEFAULT,
        })
    }

    /// Override the timestamp that newly-added files will record.
    pub fn set_default_datetime(&mut self, dt: DosDateTime) {
        self.default_dt = dt;
    }

    // ---------------------------------------------------------------------
    // Adding files
    // ---------------------------------------------------------------------

    /// Append a new file to the archive.
    ///
    /// `name` is the in-archive path (slash-separated; trailing `/` marks
    /// a directory entry). `data` is stored uncompressed (method 0).
    pub fn add_file(&mut self, name: &str, data: &[u8]) -> io::Result<()> {
        // 1. Compute the CRC up front. Because we're storing uncompressed
        //    data we already know all the sizes too — this lets us write a
        //    "regular" LFH with the sizes filled in. (Streaming writers
        //    that don't know sizes ahead of time set a flag and write a
        //    "data descriptor" record after the file data instead.)
        let crc = crc32(data);
        let size = data.len() as u32;

        // 2. Build and write the local file header.
        let header = LocalFileHeader {
            version_needed: VERSION_NEEDED_STORED,
            flags: 0,
            method: METHOD_STORED,
            mod_time: self.default_dt.dos_time(),
            mod_date: self.default_dt.dos_date(),
            crc32: crc,
            compressed_size: size,
            uncompressed_size: size,
            file_name: name.as_bytes().to_vec(),
            extra: Vec::new(),
        };
        let lfh_offset = self.cursor;
        header.write_to(&mut self.file)?;
        self.cursor += header.encoded_len() as u64;

        // 3. Write the file body (uncompressed).
        self.file.write_all(data)?;
        self.cursor += data.len() as u64;

        // 4. Remember enough to emit the matching CDFH later.
        self.entries.push(PendingEntry {
            name: name.as_bytes().to_vec(),
            crc32: crc,
            compressed_size: size,
            uncompressed_size: size,
            method: METHOD_STORED,
            mod_time: self.default_dt.dos_time(),
            mod_date: self.default_dt.dos_date(),
            local_header_offset: lfh_offset as u32,
        });
        Ok(())
    }

    // ---------------------------------------------------------------------
    // Finalising
    // ---------------------------------------------------------------------

    /// Write the central directory and end-of-central-directory record.
    ///
    /// You must call this exactly once. Until you do, the on-disk file is
    /// not a valid ZIP archive (no CD, no EOCD).
    pub fn finish(mut self) -> io::Result<()> {
        let cd_offset = self.cursor;

        // 1. Emit one CDFH per pending entry.
        let mut cd_size: u64 = 0;
        for e in &self.entries {
            let cdfh = CentralDirHeader {
                // "Version made by": low byte is the version, high byte the
                // host system (0 = MS-DOS/FAT). 20 = 2.0, which matches what
                // many real tools write for plain stored archives.
                version_made_by: 20,
                version_needed: VERSION_NEEDED_STORED,
                flags: 0,
                method: e.method,
                mod_time: e.mod_time,
                mod_date: e.mod_date,
                crc32: e.crc32,
                compressed_size: e.compressed_size,
                uncompressed_size: e.uncompressed_size,
                disk_number_start: 0,
                internal_attrs: 0,
                external_attrs: 0,
                local_header_offset: e.local_header_offset,
                file_name: e.name.clone(),
                extra: Vec::new(),
                comment: Vec::new(),
            };
            cdfh.write_to(&mut self.file)?;
            cd_size += cdfh.encoded_len() as u64;
        }
        self.cursor += cd_size;

        // 2. Emit the EOCD pointing at the CD we just wrote.
        let eocd = EndOfCentralDir {
            disk_number: 0,
            cd_start_disk: 0,
            cd_entries_this_disk: self.entries.len() as u16,
            cd_entries_total:    self.entries.len() as u16,
            cd_size:   cd_size as u32,
            cd_offset: cd_offset as u32,
            comment: Vec::new(),
        };
        eocd.write_to(&mut self.file)?;
        let new_end = self.cursor + 22 + eocd.comment.len() as u64;

        // 3. Truncate. Crucial for the append case: if the new CD+EOCD is
        //    shorter than the one it replaced, the file would otherwise
        //    have garbage bytes trailing the EOCD — which would still
        //    open in many readers but is not a clean archive.
        self.file.set_len(new_end)?;
        self.file.flush()?;
        Ok(())
    }
}

/// One-shot helper to extract the central-directory offset from an
/// existing archive without holding a full reader open.
///
/// Mirrors the search logic in `read::find_eocd`. We duplicate it here
/// rather than expose internals from the reader module; in a polished
/// library you'd factor it into a shared helper.
fn locate_cd_offset<P: AsRef<Path>>(path: P) -> io::Result<u32> {
    let mut file = File::open(path)?;
    const EOCD_MIN: u64 = 22;
    const MAX_COMMENT: u64 = 65535;
    const SEARCH_WINDOW: u64 = EOCD_MIN + MAX_COMMENT;

    let len = file.seek(SeekFrom::End(0))?;
    let window_start = len.saturating_sub(SEARCH_WINDOW);
    let window_size = (len - window_start) as usize;
    file.seek(SeekFrom::Start(window_start))?;
    let mut window = vec![0u8; window_size];
    file.read_exact(&mut window)?;

    let sig = EOCD_SIGNATURE.to_le_bytes();
    let mut idx = window.len().saturating_sub(4) as isize;
    while idx >= 0 {
        let i = idx as usize;
        if window[i..i + 4] == sig {
            let abs = window_start + idx as u64 + 4;
            file.seek(SeekFrom::Start(abs))?;
            let eocd = EndOfCentralDir::read_after_signature(&mut file)?;
            return Ok(eocd.cd_offset);
        }
        idx -= 1;
    }
    Err(io::Error::new(io::ErrorKind::InvalidData, "no EOCD found"))
}

// Some "use" items above (LFH_SIGNATURE, CDFH_SIGNATURE) are imported for
// documentation symmetry but not directly named in this file. Silence the
// unused-import warning explicitly so readers know the omissions are
// deliberate.
#[allow(dead_code)]
const _UNUSED: (u32, u32) = (LFH_SIGNATURE, CDFH_SIGNATURE);
