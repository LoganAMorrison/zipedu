//! Binary record types defined by the ZIP specification.
//!
//! This module is intentionally a low-level mirror of the file format.
//! Each struct corresponds to a fixed-layout record on disk; their `read_from`
//! and `write_to` methods do nothing but copy bytes in little-endian order.
//!
//! The full specification is "PKWARE APPNOTE.TXT". Section 4.3 lays out the
//! on-disk records; this module covers the three that matter for a minimal
//! reader/writer: the local file header, the central directory file header,
//! and the end-of-central-directory record.
//!
//! All multi-byte integers in ZIP are **little-endian**, regardless of the
//! machine that produced or consumes the file.

use std::io::{self, Read, Write};

// --------------------------------------------------------------------------
// Magic numbers
// --------------------------------------------------------------------------
//
// Every record begins with a 4-byte signature whose bytes spell `PK` followed
// by two type-identifier bytes. "PK" is Phil Katz's initials, the author of
// the original PKZIP. The hex values below are the *little-endian* u32 form,
// so on disk you actually see the bytes `50 4B xx yy`.

/// Local File Header — appears before each file's data.
pub const LFH_SIGNATURE:  u32 = 0x04034b50; // bytes: 50 4B 03 04
/// Central Directory File Header — one per file, all at the end.
pub const CDFH_SIGNATURE: u32 = 0x02014b50; // bytes: 50 4B 01 02
/// End of Central Directory — the last record in the archive.
pub const EOCD_SIGNATURE: u32 = 0x06054b50; // bytes: 50 4B 05 06

// --------------------------------------------------------------------------
// Compression methods (a small subset; method 8 is the universally-supported
// "deflate", but for an educational implementation we only handle "stored").
// --------------------------------------------------------------------------

/// No compression — the file data on disk equals the file data in memory.
pub const METHOD_STORED:  u16 = 0;
/// Deflate — the most common method, used by almost every real ZIP file.
/// Not implemented in this library.
pub const METHOD_DEFLATE: u16 = 8;

// --------------------------------------------------------------------------
// Version-needed-to-extract values.
// --------------------------------------------------------------------------
//
// The "version needed" field tells decoders the minimum feature level they
// must support. For plain stored entries we only need 1.0 (encoded as 10).
pub const VERSION_NEEDED_STORED: u16 = 10;

// --------------------------------------------------------------------------
// Helpers for reading/writing fixed-width little-endian integers.
// --------------------------------------------------------------------------

fn read_u16<R: Read>(r: &mut R) -> io::Result<u16> {
    let mut buf = [0u8; 2];
    r.read_exact(&mut buf)?;
    Ok(u16::from_le_bytes(buf))
}

fn read_u32<R: Read>(r: &mut R) -> io::Result<u32> {
    let mut buf = [0u8; 4];
    r.read_exact(&mut buf)?;
    Ok(u32::from_le_bytes(buf))
}

fn read_vec<R: Read>(r: &mut R, n: usize) -> io::Result<Vec<u8>> {
    let mut buf = vec![0u8; n];
    r.read_exact(&mut buf)?;
    Ok(buf)
}

// ==========================================================================
//                    Local File Header (LFH) — section 4.3.7
// ==========================================================================
//
// Each file's data is preceded by one of these. Layout on disk:
//
//   offset  size  field
//   ------  ----  -----
//      0     4    signature (= LFH_SIGNATURE)
//      4     2    version needed to extract
//      6     2    general purpose bit flag
//      8     2    compression method
//     10     2    last mod file time (DOS)
//     12     2    last mod file date (DOS)
//     14     4    CRC-32 of uncompressed data
//     18     4    compressed size
//     22     4    uncompressed size
//     26     2    file name length    (n)
//     28     2    extra field length  (m)
//     30     n    file name           (no null terminator)
//   30+n     m    extra field        (TLV records, can be empty)
//
// Total fixed header size: 30 bytes, plus variable-length name + extras.

#[derive(Debug, Clone)]
pub struct LocalFileHeader {
    pub version_needed: u16,
    pub flags: u16,
    pub method: u16,
    pub mod_time: u16,
    pub mod_date: u16,
    pub crc32: u32,
    pub compressed_size: u32,
    pub uncompressed_size: u32,
    pub file_name: Vec<u8>,
    pub extra: Vec<u8>,
}

impl LocalFileHeader {
    /// Serialized size in bytes (signature + fixed fields + name + extras).
    pub fn encoded_len(&self) -> usize {
        30 + self.file_name.len() + self.extra.len()
    }

    pub fn write_to<W: Write>(&self, w: &mut W) -> io::Result<()> {
        w.write_all(&LFH_SIGNATURE.to_le_bytes())?;
        w.write_all(&self.version_needed.to_le_bytes())?;
        w.write_all(&self.flags.to_le_bytes())?;
        w.write_all(&self.method.to_le_bytes())?;
        w.write_all(&self.mod_time.to_le_bytes())?;
        w.write_all(&self.mod_date.to_le_bytes())?;
        w.write_all(&self.crc32.to_le_bytes())?;
        w.write_all(&self.compressed_size.to_le_bytes())?;
        w.write_all(&self.uncompressed_size.to_le_bytes())?;
        w.write_all(&(self.file_name.len() as u16).to_le_bytes())?;
        w.write_all(&(self.extra.len() as u16).to_le_bytes())?;
        w.write_all(&self.file_name)?;
        w.write_all(&self.extra)?;
        Ok(())
    }

    /// Reads an LFH from `r`, assuming the cursor is positioned just past
    /// the 4-byte signature (callers verify the signature themselves).
    pub fn read_after_signature<R: Read>(r: &mut R) -> io::Result<Self> {
        let version_needed     = read_u16(r)?;
        let flags              = read_u16(r)?;
        let method             = read_u16(r)?;
        let mod_time           = read_u16(r)?;
        let mod_date           = read_u16(r)?;
        let crc32              = read_u32(r)?;
        let compressed_size    = read_u32(r)?;
        let uncompressed_size  = read_u32(r)?;
        let name_len           = read_u16(r)? as usize;
        let extra_len          = read_u16(r)? as usize;
        let file_name          = read_vec(r, name_len)?;
        let extra              = read_vec(r, extra_len)?;
        Ok(LocalFileHeader {
            version_needed, flags, method, mod_time, mod_date,
            crc32, compressed_size, uncompressed_size, file_name, extra,
        })
    }
}

// ==========================================================================
//             Central Directory File Header (CDFH) — section 4.3.12
// ==========================================================================
//
// One per file, packed back-to-back near the end of the archive. The CDFH
// is a superset of the LFH: it has all the same descriptive fields plus
// the byte offset where the matching LFH lives, file attributes, and an
// optional per-file comment.
//
//   offset  size  field
//   ------  ----  -----
//      0     4    signature (= CDFH_SIGNATURE)
//      4     2    version made by
//      6     2    version needed to extract
//      8     2    general purpose bit flag
//     10     2    compression method
//     12     2    last mod file time
//     14     2    last mod file date
//     16     4    CRC-32
//     20     4    compressed size
//     24     4    uncompressed size
//     28     2    file name length      (n)
//     30     2    extra field length    (m)
//     32     2    file comment length   (k)
//     34     2    disk number start
//     36     2    internal file attributes
//     38     4    external file attributes
//     42     4    relative offset of local header  ← the pointer back to LFH
//     46     n    file name
//   46+n     m    extra field
// 46+n+m     k    file comment
//
// Fixed portion: 46 bytes.

#[derive(Debug, Clone)]
pub struct CentralDirHeader {
    pub version_made_by: u16,
    pub version_needed: u16,
    pub flags: u16,
    pub method: u16,
    pub mod_time: u16,
    pub mod_date: u16,
    pub crc32: u32,
    pub compressed_size: u32,
    pub uncompressed_size: u32,
    pub disk_number_start: u16,
    pub internal_attrs: u16,
    pub external_attrs: u32,
    pub local_header_offset: u32,
    pub file_name: Vec<u8>,
    pub extra: Vec<u8>,
    pub comment: Vec<u8>,
}

impl CentralDirHeader {
    /// Serialized size in bytes.
    pub fn encoded_len(&self) -> usize {
        46 + self.file_name.len() + self.extra.len() + self.comment.len()
    }

    pub fn write_to<W: Write>(&self, w: &mut W) -> io::Result<()> {
        w.write_all(&CDFH_SIGNATURE.to_le_bytes())?;
        w.write_all(&self.version_made_by.to_le_bytes())?;
        w.write_all(&self.version_needed.to_le_bytes())?;
        w.write_all(&self.flags.to_le_bytes())?;
        w.write_all(&self.method.to_le_bytes())?;
        w.write_all(&self.mod_time.to_le_bytes())?;
        w.write_all(&self.mod_date.to_le_bytes())?;
        w.write_all(&self.crc32.to_le_bytes())?;
        w.write_all(&self.compressed_size.to_le_bytes())?;
        w.write_all(&self.uncompressed_size.to_le_bytes())?;
        w.write_all(&(self.file_name.len() as u16).to_le_bytes())?;
        w.write_all(&(self.extra.len() as u16).to_le_bytes())?;
        w.write_all(&(self.comment.len() as u16).to_le_bytes())?;
        w.write_all(&self.disk_number_start.to_le_bytes())?;
        w.write_all(&self.internal_attrs.to_le_bytes())?;
        w.write_all(&self.external_attrs.to_le_bytes())?;
        w.write_all(&self.local_header_offset.to_le_bytes())?;
        w.write_all(&self.file_name)?;
        w.write_all(&self.extra)?;
        w.write_all(&self.comment)?;
        Ok(())
    }

    /// Reads a CDFH from `r`, assuming the 4-byte signature has been consumed.
    pub fn read_after_signature<R: Read>(r: &mut R) -> io::Result<Self> {
        let version_made_by     = read_u16(r)?;
        let version_needed      = read_u16(r)?;
        let flags               = read_u16(r)?;
        let method              = read_u16(r)?;
        let mod_time            = read_u16(r)?;
        let mod_date            = read_u16(r)?;
        let crc32               = read_u32(r)?;
        let compressed_size     = read_u32(r)?;
        let uncompressed_size   = read_u32(r)?;
        let name_len            = read_u16(r)? as usize;
        let extra_len           = read_u16(r)? as usize;
        let comment_len         = read_u16(r)? as usize;
        let disk_number_start   = read_u16(r)?;
        let internal_attrs      = read_u16(r)?;
        let external_attrs      = read_u32(r)?;
        let local_header_offset = read_u32(r)?;
        let file_name           = read_vec(r, name_len)?;
        let extra               = read_vec(r, extra_len)?;
        let comment             = read_vec(r, comment_len)?;
        Ok(CentralDirHeader {
            version_made_by, version_needed, flags, method,
            mod_time, mod_date, crc32,
            compressed_size, uncompressed_size,
            disk_number_start, internal_attrs, external_attrs,
            local_header_offset, file_name, extra, comment,
        })
    }
}

// ==========================================================================
//          End of Central Directory Record (EOCD) — section 4.3.16
// ==========================================================================
//
// Exactly one of these, at the very end of the archive (modulo an optional
// trailing comment). It's the "table of contents" pointer:
//
//   offset  size  field
//   ------  ----  -----
//      0     4    signature (= EOCD_SIGNATURE)
//      4     2    number of this disk
//      6     2    disk where central directory starts
//      8     2    # CD records on this disk
//     10     2    total # of CD records
//     12     4    size of central directory (bytes)
//     16     4    offset of CD from start of archive
//     20     2    .ZIP file comment length     (c)
//     22     c    .ZIP file comment
//
// Fixed portion: 22 bytes. To find this record, a reader seeks to the end
// of the file and searches *backwards* for the signature, because the
// comment field has a variable length and there's no length-prefixed pointer
// to it from elsewhere.

#[derive(Debug, Clone)]
pub struct EndOfCentralDir {
    pub disk_number: u16,
    pub cd_start_disk: u16,
    pub cd_entries_this_disk: u16,
    pub cd_entries_total: u16,
    pub cd_size: u32,
    pub cd_offset: u32,
    pub comment: Vec<u8>,
}

impl EndOfCentralDir {
    pub fn write_to<W: Write>(&self, w: &mut W) -> io::Result<()> {
        w.write_all(&EOCD_SIGNATURE.to_le_bytes())?;
        w.write_all(&self.disk_number.to_le_bytes())?;
        w.write_all(&self.cd_start_disk.to_le_bytes())?;
        w.write_all(&self.cd_entries_this_disk.to_le_bytes())?;
        w.write_all(&self.cd_entries_total.to_le_bytes())?;
        w.write_all(&self.cd_size.to_le_bytes())?;
        w.write_all(&self.cd_offset.to_le_bytes())?;
        w.write_all(&(self.comment.len() as u16).to_le_bytes())?;
        w.write_all(&self.comment)?;
        Ok(())
    }

    pub fn read_after_signature<R: Read>(r: &mut R) -> io::Result<Self> {
        let disk_number          = read_u16(r)?;
        let cd_start_disk        = read_u16(r)?;
        let cd_entries_this_disk = read_u16(r)?;
        let cd_entries_total     = read_u16(r)?;
        let cd_size              = read_u32(r)?;
        let cd_offset            = read_u32(r)?;
        let comment_len          = read_u16(r)? as usize;
        let comment              = read_vec(r, comment_len)?;
        Ok(EndOfCentralDir {
            disk_number, cd_start_disk,
            cd_entries_this_disk, cd_entries_total,
            cd_size, cd_offset, comment,
        })
    }
}
