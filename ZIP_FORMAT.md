# How ZIP works, end to end

This is a walkthrough of the ZIP archive format — the binary records, the
encodings, and what actually happens during the three core operations
(reading, writing, appending). It's the companion piece to the
`zipedu` Rust library: read this to understand the format, then read the
source to see one possible implementation in roughly 700 lines.

ZIP is one of the older container formats still in everyday use. Phil Katz
designed it in 1989 for PKZIP, and the on-disk layout has barely changed
since then — extensions (ZIP64, AES encryption, deflate64, ...) all bolt
on through optional fields without disturbing the original records. That
backwards-compatibility-by-construction is why every desktop OS, build
tool, and language runtime can still open archives written in 1990. It is
also why `.jar`, `.docx`, `.xlsx`, `.apk`, `.epub`, `.ipa`, and pretty
much every "modern" container that "isn't ZIP" is, in fact, ZIP.

The full specification is *PKWARE APPNOTE.TXT*. It's terse but extremely
readable; everything in this document maps directly to a section there.

---

## 1. Design philosophy: the index lives at the tail

The single most important fact about ZIP is that it's **tail-readable**.
The authoritative table of contents — the *central directory* — lives at
the very end of the file. A reader finds it by seeking to the end and
working backwards.

This one decision drops out three properties that ZIP is known for:

1. **Stream-writable.** You can produce a ZIP file with a single forward
   pass, even over a pipe: write each file's bytes as they arrive, then
   finalize by writing the index. You never need to seek backwards.

2. **Cheap to append.** Adding new files to an existing archive doesn't
   touch any of the existing file payloads. You just overwrite the small
   footer at the tail and rewrite it bigger.

3. **Cheap to list.** You can show the contents of a 4 GiB archive with
   one small read at the tail and one read of the index — no need to
   touch any of the file bodies.

The cost is that the format isn't strictly streamable for *readers*: a
strict by-the-book reader needs to seek, because it must locate the
central directory before extracting anything. (You can cheat — every
file is preceded by a local header that mostly duplicates the central
directory entry — and tools like `unzip < file.zip` do exactly that.
More on this in §6.)

---

## 2. The big picture

A complete ZIP archive looks like this on disk:

```
   ┌──────────┬──────────┐ ┌──────────┬──────────┐     ┌──────────┬──────────┐
   │  LFH₁    │ data₁    │ │  LFH₂    │ data₂    │ ... │  LFHₙ    │ dataₙ    │
   └──────────┴──────────┘ └──────────┴──────────┘     └──────────┴──────────┘
   ┌──────────┐ ┌──────────┐     ┌──────────┐
   │  CDFH₁   │ │  CDFH₂   │ ... │  CDFHₙ   │   ← central directory: one per file
   └──────────┘ └──────────┘     └──────────┘
   ┌──────────┐
   │  EOCD    │   ← points back to the start of the CD
   └──────────┘
```

There are three record types:

| Record | Count | Where | Purpose |
|---|---|---|---|
| Local File Header (LFH) | one per file | precedes each file's data | tells a streaming reader the next file's metadata |
| Central Dir Header (CDFH) | one per file | packed at the tail | the index; richer than LFH, includes a pointer back to the LFH |
| End of Central Dir (EOCD) | exactly one | very last record | the index's index — locates the CD |

Both the LFH and the CDFH describe the same file. The duplication is
deliberate: the LFH supports forward-streaming readers, and the CDFH
supports tail-reading random-access readers. The CDFH adds a few fields
the LFH doesn't have, most importantly the byte offset of the LFH it
matches.

---

## 3. Common encoding rules

Two rules apply to every multi-byte field in every record:

- **Little-endian.** A `u32` field with value `0x04034B50` is written as
  bytes `50 4B 03 04`. This is true regardless of the host CPU.
- **Unsigned.** All integer fields are non-negative.

Strings (filenames, comments) are raw bytes with no terminator. Their
lengths are stored separately. Modern archives use UTF-8 and set a flag
to advertise it (general purpose bit 11); older ones use CP437.

Timestamps use the MS-DOS format from 1981 (16-bit date + 16-bit time,
2-second resolution, no time zone, valid 1980..2107). It's awkward but
small. Real archives often add a "extended timestamp" extra field
carrying a full UNIX timestamp; we ignore that here.

CRCs are CRC-32 over the **uncompressed** bytes, with the IEEE 802.3
polynomial `0xEDB88320` (reflected). This is the same CRC-32 used by
gzip, PNG, and Ethernet.

---

## 4. The records in detail

Every record starts with a 4-byte signature. Phil Katz used "PK"
(his initials) plus two type bytes — so on disk you'll always see records
beginning with bytes `50 4B`. The four signatures we care about are:

| Hex (u32 LE) | Bytes on disk | Meaning |
|---|---|---|
| `0x04034B50` | `50 4B 03 04` | local file header |
| `0x08074B50` | `50 4B 07 08` | data descriptor (optional, see §4.3) |
| `0x02014B50` | `50 4B 01 02` | central directory file header |
| `0x06054B50` | `50 4B 05 06` | end of central directory |

If you ever open a `.zip` in a hex editor, the first four bytes will be
`50 4B 03 04` and the last 22+ bytes will start with `50 4B 05 06`.

### 4.1 Local File Header (LFH)

Each file's payload is preceded by this header. Fixed portion is 30 bytes;
total length is `30 + name_len + extra_len`.

```
offset  size  field
------  ----  ---------------------------------------
   0     4    signature (0x04034B50)
   4     2    version needed to extract
   6     2    general purpose bit flag
   8     2    compression method
  10     2    last mod file time (DOS)
  12     2    last mod file date (DOS)
  14     4    CRC-32 of uncompressed data
  18     4    compressed size
  22     4    uncompressed size
  26     2    file name length (n)
  28     2    extra field length (m)
  30     n    file name (raw bytes, no terminator)
30+n     m    extra field (zero or more TLV records)
```

**Version needed to extract.** Encoded as `major*10 + minor`, so `20`
means version 2.0. Each feature has a minimum required version (e.g. 2.0
for deflate, 4.5 for ZIP64). Readers compare against their own ceiling
and bail out if they don't meet the requirement.

**General purpose bit flag.** A bag of bits. The ones that matter:

- bit 0: file is encrypted
- bit 3: sizes and CRC aren't filled in here — look for a data
  descriptor after the file data (see §4.3)
- bit 11: filename is UTF-8

**Compression method.** A small enum. The two values you'll see in the
wild:

- `0` = stored. The bytes on disk are the file's bytes, verbatim.
- `8` = deflate. The standard RFC 1951 deflate stream. Almost every
  real-world ZIP uses this.

Other registered values exist (BZIP2 = 12, LZMA = 14, Zstandard = 93,
XZ = 95, ...) but tooling support is uneven outside of `0` and `8`.

**The three sizes.** `compressed_size` is the number of bytes on disk
between the end of this header and the start of the next record;
`uncompressed_size` is what the file will be after decompression;
`crc32` is the checksum over the uncompressed bytes. For stored files
the two sizes are equal.

**Extra field.** A TLV (type-length-value) area where extensions live.
Each record is `header_id (u16) | data_size (u16) | data...`. Common
records include:

- `0x0001` ZIP64 extended information (64-bit sizes)
- `0x5455` Info-ZIP UNIX timestamps
- `0x7075` Info-ZIP UTF-8 path

A minimal reader can safely ignore the extra field entirely.

### 4.2 File data

Comes immediately after the LFH. There is no signature here — the data is
`compressed_size` bytes of whatever the compression method says. For
method 0 (stored), this is the original file content. For method 8
(deflate), it's a raw deflate stream (no gzip wrapper, no zlib wrapper).

### 4.3 Data descriptor (optional)

If general purpose bit 3 is set, the LFH was written with `crc32`,
`compressed_size`, and `uncompressed_size` all zero, and the real values
appear in a *data descriptor* record immediately after the file data:

```
offset  size  field
------  ----  ---------------------------------------
   0     4    signature (0x08074B50) — optional but customary
   4     4    CRC-32
   8     4    compressed size
  12     4    uncompressed size
```

This exists for streaming writers — programs that produce a ZIP file
over a pipe and don't know the size or CRC of each file until they've
finished writing it. They reserve space in the LFH with zeros, then
patch the real numbers in here at the tail.

The signature on the descriptor is technically optional (older spec
revisions omit it), which means strict streaming readers have to do
some guessing. The central directory, written afterward, always has the
real numbers, so random-access readers don't have this problem.

### 4.4 Central Directory File Header (CDFH)

One of these per file, packed back-to-back near the end of the archive.
Fixed portion is 46 bytes.

```
offset  size  field
------  ----  ---------------------------------------
   0     4    signature (0x02014B50)
   4     2    version made by
   6     2    version needed to extract
   8     2    general purpose bit flag
  10     2    compression method
  12     2    last mod file time
  14     2    last mod file date
  16     4    CRC-32
  20     4    compressed size
  24     4    uncompressed size
  28     2    file name length (n)
  30     2    extra field length (m)
  32     2    file comment length (k)
  34     2    disk number start            (ignored in single-disk archives)
  36     2    internal file attributes
  38     4    external file attributes     (e.g. Unix mode bits)
  42     4    relative offset of local header   ← pointer back to the LFH
  46     n    file name
46+n     m    extra field
46+n+m   k    file comment
```

This is a superset of the LFH. The fields the LFH doesn't have are
`version made by` (the writer's version and host OS), `disk_number_start`
(for ancient multi-disk archives — always 0 today), file attributes,
the per-entry comment, and the all-important `local_header_offset` —
the byte offset from the start of the archive to the matching LFH.

The `external file attributes` field is overloaded: its meaning depends
on the high byte of `version_made_by` (the host system). For Unix (host
= 3), the upper two bytes encode the mode (`st_mode`); for FAT
(host = 0), it's the DOS attribute byte. This is how `unzip -X` recovers
permissions.

There is one subtle rule about LFH/CDFH agreement: the spec considers
the LFH authoritative for the filename, and (in practice) the CDFH
authoritative for everything else. Most fields agree, but mismatches
are not unheard of, especially after malformed or malicious crafting.

### 4.5 End of Central Directory Record (EOCD)

Exactly one of these, at (or near) the very end of the archive.
Fixed portion is 22 bytes:

```
offset  size  field
------  ----  ---------------------------------------
   0     4    signature (0x06054B50)
   4     2    number of this disk
   6     2    disk where CD starts
   8     2    # of CD records on this disk
  10     2    total # of CD records
  12     4    size of central directory (bytes)
  16     4    offset of CD from start of archive
  20     2    comment length (c)
  22     c    archive comment
```

Two things to note:

1. The `comment` field can be up to 65,535 bytes long. Combined with the
   lack of any explicit "this is where the EOCD starts" pointer, this is
   why finding the EOCD requires a backwards scan, not a fixed-offset
   read.

2. The `disk_number` / `cd_start_disk` / `cd_entries_this_disk` fields
   are vestigial. They date from the era when ZIPs spanned multiple
   floppy disks. Modern single-file archives just zero them.

---

## 5. ZIP64, briefly

The 32-bit size and offset fields cap out at 4 GiB. The 16-bit entry
counts cap out at 65,535 entries. When you exceed either limit, you write
the magic value `0xFFFFFFFF` (or `0xFFFF`) into the affected field and
put the real value in a **ZIP64 extra field** record (header id `0x0001`)
inside the LFH and CDFH's extra fields. There's a parallel "EOCD64"
record placed just before the regular EOCD, plus a "ZIP64 EOCD locator"
that points to it.

The classic 22-byte EOCD is still there, with the now-saturated
sentinel values, so non-ZIP64-aware readers don't immediately crash;
they just see an archive that claims to have 65,535 entries instead of
the real count and may or may not behave usefully.

You don't need ZIP64 to understand "what ZIP is." Just know the
mechanism: sentinel values in the original record + a real value in an
extra field.

---

## 6. Reading an archive

Step by step:

### 6.1 Find the EOCD

The EOCD's *position* is variable because of its trailing comment, so:

1. Seek to the end of the file. Let `len` = file size.
2. Read the last `min(len, 22 + 65535)` bytes into a buffer. This window
   is large enough to contain any legal EOCD.
3. Search the buffer **backwards** for the byte sequence `50 4B 05 06`.
4. The first match is your EOCD signature.

False positives are theoretically possible — the four signature bytes
could appear in archive data, or inside a long EOCD comment that
contains the signature bytes followed by another EOCD-shaped tail. A
hardened reader parses the candidate EOCD and verifies that
`signature offset + 22 + comment_length` exactly equals the file size.

### 6.2 Parse the central directory

The EOCD tells you:

- where the CD starts (`cd_offset`)
- how big it is (`cd_size`)
- how many entries it has (`cd_entries_total`)

Seek to `cd_offset`, then for each of `cd_entries_total` entries:
read a 4-byte signature (must be `0x02014B50`), then the rest of the
CDFH. The total bytes read should equal `cd_size` exactly.

For each CDFH you now have: file name, sizes, CRC, compression method,
and a pointer to its LFH. That's enough to build an in-memory directory
listing.

### 6.3 Extract a file

Given a CDFH for the file you want:

1. Seek to `local_header_offset`.
2. Read the LFH signature and the rest of the local header.
3. The file data starts immediately after the LFH (its variable-length
   name and extra fields are part of the LFH and consumed by the
   parser). Read `compressed_size` bytes.
4. Decompress according to `method`. For method 0, the bytes are the
   data; for method 8, run them through inflate.
5. Verify the CRC of the uncompressed bytes against the CRC recorded
   in the CDFH (or LFH).

### 6.4 The streaming-reader shortcut

Strictly speaking the spec says to use the CD. In practice, *most*
real archives have LFHs whose sizes and CRC are correctly filled in
(general purpose bit 3 == 0). So a streaming reader can:

1. Read the first 4 bytes; check it's an LFH signature.
2. Parse the LFH; you now know the file's name and `compressed_size`.
3. Read `compressed_size` bytes of data.
4. Repeat until the signature reads as something other than an LFH.

This works fine for archives written by most tools, including `zip`,
`7z`, and ours. It breaks for archives written by streaming producers
(when bit 3 is set), and it can't enforce CRC against the
authoritative source (the CD), but it doesn't need any seeking, which
makes it useful for processing ZIP streams from network/pipes.

---

## 7. Writing a fresh archive

The natural order is the order the bytes appear on disk:

1. For each file, in order:
   - Compute the CRC-32 of the data.
   - Optionally compress it (for deflate).
   - Write an LFH with the sizes and CRC filled in.
   - Write the file data.
   - Remember `(filename, sizes, CRC, method, mod_time, LFH offset)` for
     later — you'll need to emit a matching CDFH.
2. Record where the cursor is now — that's `cd_offset`.
3. For each remembered entry, write a CDFH (using `cd_offset`'s
   counterpart, the LFH offset, that was stashed in step 1).
4. Record `cd_size` (current cursor minus `cd_offset`).
5. Write the EOCD with `cd_offset`, `cd_size`, and entry count filled in.

That's it. No backpatching, no seeking — a writer can produce this
whole sequence in one forward pass to a `Write` sink.

Streaming writers that don't know `compressed_size` or `crc32` until
they've finished writing the data use a slightly modified flow: set
general purpose bit 3, write the LFH with zeros in the size/CRC fields,
write the data, then write a data descriptor record carrying the real
numbers. The CD entries written at the end still have the real values
(they're computed once the file is fully buffered).

---

## 8. Appending to an existing archive

Here's the operation that justifies the whole tail-index design.

```
before:                              after appending one file:
┌───────────────┐                    ┌───────────────┐
│ LFH₁ + data₁  │                    │ LFH₁ + data₁  │   ← unchanged
│ LFH₂ + data₂  │                    │ LFH₂ + data₂  │   ← unchanged
├───────────────┤                    │ LFH₃ + data₃  │   ← new
│ CDFH₁         │                    ├───────────────┤
│ CDFH₂         │     ⟹              │ CDFH₁         │   ← rewritten in place
├───────────────┤                    │ CDFH₂         │   ← rewritten in place
│ EOCD          │                    │ CDFH₃         │   ← new
└───────────────┘                    ├───────────────┤
                                     │ EOCD          │   ← rewritten in place
                                     └───────────────┘
```

The procedure:

1. Open the file for read+write.
2. Locate and parse the existing EOCD, and read every CDFH into memory.
   You'll need them — they describe files whose LFHs you're going to
   keep, and you have to re-emit a CDFH for each one.
3. Seek to `cd_offset`. This is the start of the old CD. Everything from
   here to the end of file is about to get overwritten.
4. From this position, write new LFHs + data for each new file. Track
   their LFH offsets and append matching descriptors to your in-memory
   list (which already contains the descriptors for the old files).
5. Write the merged CD: every old CDFH (unchanged — its
   `local_header_offset` still points to its untouched LFH) followed
   by every new CDFH.
6. Write a new EOCD with the updated total count, CD size, and offset.
7. Truncate the file to the current cursor position (`set_len`).
   You only strictly need this when the new footer is smaller than the
   old one, which is uncommon but possible — but doing it
   unconditionally is safer and costs nothing.

Note what's *not* in that list: rewriting any file payload. Appending a
1-byte file to a 5 GiB archive touches a few hundred bytes of disk, not
5 GiB. The tradeoff is that if you crash mid-append, you can corrupt
the only copy of the index. Tools that care write the new file content
to a temp file first.

---

## 9. Edge cases the educational library skips

- **Compression.** A real reader handles at least deflate (method 8).
  Add `flate2` or `miniz_oxide`, decompress the `compressed_size` bytes
  through it instead of using them directly, and you're done. Writing
  is symmetric.
- **ZIP64.** Adds 64-bit sizes/offsets via extra fields and a parallel
  EOCD record. Needed for archives over 4 GiB or with more than 65,535
  entries.
- **Encryption.** Two flavors: the original "ZipCrypto" (cryptographically
  weak; don't rely on it for security) and AES-based encryption via
  Strong Encryption extra fields. Both use the encryption bit (bit 0)
  in the general purpose flag.
- **Data descriptors.** Used by streaming writers — bit 3 in the
  general purpose flag, with size/CRC filled in after the data. A
  random-access reader can ignore this since the CD always has the
  authoritative values; a streaming reader has to guess where the
  descriptor ends (the signature is optional!).
- **EOCD comment with signature inside.** A pathological case: an
  archive comment that contains the bytes `50 4B 05 06`. A naive
  backwards scan finds the wrong EOCD. Hardened readers verify
  `eocd_offset + 22 + comment_len == file_size`.
- **Symlinks, sparse files, hard links.** Encoded in the Unix host's
  external attributes plus extra fields; out of scope here.
- **Filename encoding.** Modern archives use UTF-8 with bit 11 set;
  older ones use CP437. A robust reader honours bit 11 and falls back
  to CP437. We just `String::from_utf8_lossy`.

---

## 10. Mapping the document to the source

If you read the `zipedu` source alongside this document, the mapping is:

| Concept here | Module / item |
|---|---|
| §3 CRC-32 polynomial | `crc32::POLY` and `make_table` |
| §3 DOS date/time | `datetime::DosDateTime` |
| §4.1 Local File Header | `spec::LocalFileHeader` |
| §4.4 Central Dir Header | `spec::CentralDirHeader` |
| §4.5 End of Central Dir | `spec::EndOfCentralDir` |
| §6.1 Finding the EOCD | `read::find_eocd` |
| §6.2 Parsing the CD | `read::read_central_directory` |
| §6.3 Extracting | `read::ZipArchive::read` |
| §7 Fresh write | `write::ZipWriter::{create, add_file, finish}` |
| §8 Append | `write::ZipWriter::append`, then same `add_file`/`finish` |

Each module has a documentation comment at the top giving the same
overview from the angle of "what this code does." Together they should
form a fairly complete tour of the format.
