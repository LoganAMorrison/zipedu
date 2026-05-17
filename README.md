# zipedu

An **educational** implementation of the ZIP archive format, in Rust.

The point isn't to be a useful ZIP library — it's to be a *readable* one.
The code prioritises clarity over performance, has zero dependencies, and
implements just enough of the format to create, read, and append to
archives that real tools accept.

The companion document **[ZIP_FORMAT.md](./ZIP_FORMAT.md)** is a
~7,000-word walkthrough of the format: the records, their on-disk
layouts, the encodings, and how the three operations (read, write,
append) actually work. Read that alongside the source.

## What's implemented

- Stored (uncompressed) file entries
- The three core records: local file header, central directory file
  header, end of central directory
- CRC-32 from scratch (with a table built at runtime)
- DOS date/time encoding
- Backwards EOCD scan
- Creating archives, reading them, appending to them
- A roundtrip test suite that also verifies CRC-failure detection

## What's deliberately not implemented

- Deflate (or any compression beyond stored). Add `flate2` and a wrapper
  around the data read/write to handle method 8.
- ZIP64 extensions (files >4 GiB, archives >65535 entries)
- Encryption (ZipCrypto, AES)
- Data descriptors (the streaming-writer mode)
- Multi-disk archives
- Symlink/permission preservation
- Honoring the UTF-8 path flag (we just `from_utf8_lossy`)

Each of these is documented in [`src/lib.rs`](./src/lib.rs).

## Quick tour

```rust
use zipedu::{ZipArchive, ZipWriter};

// Write
let mut w = ZipWriter::create("hello.zip")?;
w.add_file("hello.txt", b"Hello, world!\n")?;
w.add_file("dir/note.md", b"# notes\n")?;
w.finish()?;

// Read
let mut a = ZipArchive::open("hello.zip")?;
for e in a.entries() {
    println!("{} ({} bytes)", e.name, e.uncompressed_size);
}
let bytes = a.read("hello.txt")?;

// Append
let mut w = ZipWriter::append("hello.zip")?;
w.add_file("later.txt", b"added later\n")?;
w.finish()?;
```

## Running it

```sh
cargo test                    # 2 unit + 4 integration tests
cargo run --example demo      # create → list → extract → append → list
unzip -l /tmp/zipedu-demo.zip # verify interop with real unzip
```

## Source map

| File | What's in it |
|---|---|
| [`src/lib.rs`](./src/lib.rs) | Top-level docs, scope, re-exports |
| [`src/crc32.rs`](./src/crc32.rs) | CRC-32 from first principles |
| [`src/datetime.rs`](./src/datetime.rs) | DOS date/time packing |
| [`src/spec.rs`](./src/spec.rs) | Binary record types (LFH / CDFH / EOCD) |
| [`src/read.rs`](./src/read.rs) | `ZipArchive` — find EOCD, parse CD, extract |
| [`src/write.rs`](./src/write.rs) | `ZipWriter` — create, append, finalise |
| [`examples/demo.rs`](./examples/demo.rs) | End-to-end demonstration |
| [`tests/roundtrip.rs`](./tests/roundtrip.rs) | Integration tests |
| [`ZIP_FORMAT.md`](./ZIP_FORMAT.md) | Long-form format explainer |

## License

MIT — see [LICENSE](./LICENSE).
