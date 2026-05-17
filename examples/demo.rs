//! End-to-end demo: create, list, extract, append, list again.
//!
//! Run with: `cargo run --example demo`

use std::path::Path;
use zipedu::{ZipArchive, ZipWriter};

fn main() -> std::io::Result<()> {
    let path = "/tmp/zipedu-demo.zip";
    let _ = std::fs::remove_file(path);

    // -- create ----------------------------------------------------------
    let mut w = ZipWriter::create(path)?;
    w.add_file("hello.txt", b"Hello, world!\n")?;
    w.add_file("dir/note.md", b"# notes\n\nthis is a note\n")?;
    w.finish()?;
    println!("created {} ({} bytes)", path, std::fs::metadata(path)?.len());

    // -- list & extract --------------------------------------------------
    {
        let mut a = ZipArchive::open(path)?;
        println!("\nentries after create:");
        for e in a.entries() {
            println!("  {:<20} size={} crc={:#010x} offset={}",
                e.name, e.uncompressed_size, e.crc32, e.local_header_offset);
        }
        let bytes = a.read("hello.txt")?;
        println!("\nhello.txt contents:\n{}", String::from_utf8_lossy(&bytes));
    }

    // -- append ----------------------------------------------------------
    let mut w = ZipWriter::append(path)?;
    w.add_file("later.txt", b"added later\n")?;
    w.add_file("dir/another.md", b"another note\n")?;
    w.finish()?;
    println!("appended; new size {} bytes", std::fs::metadata(path)?.len());

    // -- list again ------------------------------------------------------
    let mut a = ZipArchive::open(path)?;
    println!("\nentries after append:");
    for e in a.entries() {
        println!("  {:<20} size={} crc={:#010x} offset={}",
            e.name, e.uncompressed_size, e.crc32, e.local_header_offset);
    }
    let bytes = a.read("dir/another.md")?;
    println!("\ndir/another.md contents:\n{}", String::from_utf8_lossy(&bytes));

    // -- show that the path is something `unzip` understands -------------
    if Path::new(path).exists() {
        println!("\ntip: try `unzip -l {}` to verify with a real tool.", path);
    }
    Ok(())
}
