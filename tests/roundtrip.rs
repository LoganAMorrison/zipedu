//! Integration tests for the educational ZIP library.

use std::io::Write;
use zipedu::{ZipArchive, ZipWriter};

fn tmpfile(name: &str) -> String {
    let dir = std::env::temp_dir();
    dir.join(format!("zipedu-test-{}", name)).to_string_lossy().into_owned()
}

#[test]
fn create_and_read_roundtrip() {
    let path = tmpfile("rt.zip");
    let _ = std::fs::remove_file(&path);

    let mut w = ZipWriter::create(&path).unwrap();
    w.add_file("a.txt", b"alpha").unwrap();
    w.add_file("b/c.txt", b"bravo charlie").unwrap();
    w.add_file("empty.bin", &[]).unwrap();
    w.finish().unwrap();

    let mut a = ZipArchive::open(&path).unwrap();
    let names: Vec<_> = a.entries().iter().map(|e| e.name.clone()).collect();
    assert_eq!(names, vec!["a.txt", "b/c.txt", "empty.bin"]);
    assert_eq!(a.read("a.txt").unwrap(), b"alpha");
    assert_eq!(a.read("b/c.txt").unwrap(), b"bravo charlie");
    assert_eq!(a.read("empty.bin").unwrap(), b"");
}

#[test]
fn append_preserves_old_entries() {
    let path = tmpfile("ap.zip");
    let _ = std::fs::remove_file(&path);

    let mut w = ZipWriter::create(&path).unwrap();
    w.add_file("first.txt", b"one").unwrap();
    w.add_file("second.txt", b"two").unwrap();
    w.finish().unwrap();

    let mut w = ZipWriter::append(&path).unwrap();
    w.add_file("third.txt", b"three").unwrap();
    w.finish().unwrap();

    let mut a = ZipArchive::open(&path).unwrap();
    let names: Vec<_> = a.entries().iter().map(|e| e.name.clone()).collect();
    assert_eq!(names, vec!["first.txt", "second.txt", "third.txt"]);
    assert_eq!(a.read("first.txt").unwrap(), b"one");
    assert_eq!(a.read("second.txt").unwrap(), b"two");
    assert_eq!(a.read("third.txt").unwrap(), b"three");
}

#[test]
fn unknown_name_yields_not_found() {
    let path = tmpfile("nf.zip");
    let _ = std::fs::remove_file(&path);
    let mut w = ZipWriter::create(&path).unwrap();
    w.add_file("a.txt", b"x").unwrap();
    w.finish().unwrap();
    let mut a = ZipArchive::open(&path).unwrap();
    assert!(a.read("does-not-exist").is_err());
}

#[test]
fn corrupted_data_fails_crc() {
    let path = tmpfile("crc.zip");
    let _ = std::fs::remove_file(&path);
    let mut w = ZipWriter::create(&path).unwrap();
    w.add_file("a.txt", b"hello").unwrap();
    w.finish().unwrap();

    // Flip a byte inside the stored data. The LFH for a single 5-byte
    // file "a.txt" is at offset 0 and has length 30 + 5 (name) = 35;
    // the data byte 'h' lives at offset 35.
    {
        use std::io::{Seek, SeekFrom};
        let mut f = std::fs::OpenOptions::new().read(true).write(true).open(&path).unwrap();
        f.seek(SeekFrom::Start(35)).unwrap();
        f.write_all(b"H").unwrap(); // change 'h' to 'H'
    }
    let mut a = ZipArchive::open(&path).unwrap();
    let result = a.read("a.txt");
    assert!(result.is_err(), "expected CRC failure, got Ok");
}
