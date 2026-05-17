//! CRC-32 checksum, as used by ZIP.
//!
//! Every file stored in a ZIP archive carries a CRC-32 of the *uncompressed*
//! bytes. The checksum lives in both the local file header (next to the file
//! data) and the central directory entry (in the index at the end). When
//! reading, a decoder verifies the CRC after decompressing.
//!
//! The polynomial is the IEEE 802.3 one, `0x04C11DB7`, used in reflected form
//! as `0xEDB88320`. "Reflected" means we feed bits in least-significant-first
//! and shift the register *right* instead of left. This is the same CRC-32
//! that gzip, PNG, Ethernet, and many other formats use.
//!
//! The implementation uses the classic 256-entry lookup table — one entry
//! per possible input byte. Each table entry is precomputed by running 8
//! shift/xor steps on the byte value, so at run time we do one xor and one
//! table lookup per input byte.

/// Reflected CRC-32 polynomial (IEEE 802.3, used by ZIP, gzip, PNG, ...).
const POLY: u32 = 0xEDB88320;

/// Build the 256-entry lookup table.
///
/// For each byte value `n`, we simulate the bit-by-bit CRC update of an
/// all-zero register fed with `n`. The resulting word is what we'd XOR into
/// the running CRC for that input byte.
fn make_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut n = 0;
    while n < 256 {
        let mut c = n as u32;
        let mut k = 0;
        while k < 8 {
            // If the low bit is set, shift right and XOR with the polynomial.
            // Otherwise just shift right. This is the reflected CRC update.
            c = if c & 1 != 0 { POLY ^ (c >> 1) } else { c >> 1 };
            k += 1;
        }
        table[n] = c;
        n += 1;
    }
    table
}

/// Compute the CRC-32 of `data`.
///
/// We start the register at all-ones (`0xFFFFFFFF`), process each byte
/// against the lookup table, then XOR the result with all-ones again at
/// the end. Those two XORs are equivalent to "the initial value is `!0`
/// and the final value is inverted", which is how the spec defines it.
pub fn crc32(data: &[u8]) -> u32 {
    let table = make_table();
    let mut crc: u32 = 0xFFFFFFFF;
    for &byte in data {
        let idx = ((crc ^ byte as u32) & 0xFF) as usize;
        crc = (crc >> 8) ^ table[idx];
    }
    crc ^ 0xFFFFFFFF
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_vectors() {
        // Empty input always hashes to zero.
        assert_eq!(crc32(b""), 0x00000000);
        // "123456789" is the canonical CRC-32 check vector.
        assert_eq!(crc32(b"123456789"), 0xCBF43926);
    }
}
