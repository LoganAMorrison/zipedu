//! `zipedu` — an educational ZIP archive reader/writer.
//!
//! This crate is meant to make the ZIP file format legible by reading the
//! source. It implements just enough of the spec to create archives, list
//! them, extract files, and append to existing archives.
//!
//! # Scope and non-goals
//!
//! Supported:
//! * Reading and writing archives with stored (uncompressed, method 0) files.
//! * Appending new files to an existing archive.
//! * CRC-32 verification on read.
//! * The basic three records: local file header, central directory entry,
//!   end-of-central-directory.
//!
//! **Not** supported (intentionally — each of these would multiply the size
//! of the code without teaching anything new about the layout itself):
//! * Deflate or any compression beyond "stored". Real archives almost
//!   always use deflate (method 8); add a dependency on `miniz_oxide` or
//!   `flate2` to handle them.
//! * ZIP64 extensions (files > 4 GiB, or > 65535 entries).
//! * Encryption.
//! * Data descriptors (the "I'll fill in the sizes after the data" mode,
//!   used by streaming writers).
//! * Multi-disk / spanned archives.
//! * The Info-ZIP UTF-8 path extra field; we just write filenames as
//!   raw bytes and rely on them being ASCII or UTF-8 happenstance.
//! * Preserving the original modification time across `append`.
//!
//! # Module layout
//!
//! * [`crc32`] — the CRC-32 checksum used for every file body.
//! * [`datetime`] — the DOS date/time encoding used for modification times.
//! * [`spec`] — binary record types (LFH, CDFH, EOCD) and their on-disk layout.
//! * [`read`] — `ZipArchive`, the read-only API.
//! * [`write`] — `ZipWriter`, the create/append API.
//!
//! # Example
//!
//! ```no_run
//! use zipedu::{ZipArchive, ZipWriter};
//!
//! // Write
//! let mut w = ZipWriter::create("hello.zip").unwrap();
//! w.add_file("hello.txt", b"Hello, world!\n").unwrap();
//! w.add_file("dir/note.md", b"# notes\n").unwrap();
//! w.finish().unwrap();
//!
//! // Read
//! let mut a = ZipArchive::open("hello.zip").unwrap();
//! for e in a.entries() { println!("{} ({} bytes)", e.name, e.uncompressed_size); }
//! let bytes = a.read("hello.txt").unwrap();
//! assert_eq!(bytes, b"Hello, world!\n");
//!
//! // Append
//! let mut w = ZipWriter::append("hello.zip").unwrap();
//! w.add_file("later.txt", b"added later\n").unwrap();
//! w.finish().unwrap();
//! ```

pub mod crc32;
pub mod datetime;
pub mod spec;
pub mod read;
pub mod write;

pub use read::{Entry, ZipArchive};
pub use write::ZipWriter;
pub use datetime::DosDateTime;
