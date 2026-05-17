//! DOS-style date and time, the encoding ZIP uses for modification timestamps.
//!
//! ZIP predates many modern timestamp conventions and still uses the
//! 16+16-bit MS-DOS format. Two `u16`s pack down to 4 bytes per entry:
//!
//! ```text
//!   Time (u16):
//!     bits  0..4   second / 2     (0..29, so 2-second resolution)
//!     bits  5..10  minute         (0..59)
//!     bits 11..15  hour           (0..23)
//!
//!   Date (u16):
//!     bits  0..4   day            (1..31)
//!     bits  5..8   month          (1..12)
//!     bits  9..15  year - 1980    (0..127, so 1980..2107)
//! ```
//!
//! Notice the quirks: only 2-second resolution, no time zone (it's local
//! time by convention), and dates before 1980 are unrepresentable.
//!
//! Modern ZIP tools usually also write an "extended timestamp" extra field
//! with a full UNIX timestamp, but for an educational implementation the
//! DOS fields alone are enough to round-trip files.

/// A point in time, in the granularity ZIP cares about.
#[derive(Debug, Clone, Copy)]
pub struct DosDateTime {
    pub year: u16,   // full year, e.g. 2024
    pub month: u8,   // 1..=12
    pub day: u8,     // 1..=31
    pub hour: u8,    // 0..=23
    pub minute: u8,  // 0..=59
    pub second: u8,  // 0..=59 (will be rounded down to even)
}

impl DosDateTime {
    /// A safe default: the earliest date the format can represent.
    /// Real implementations would derive this from the file's mtime.
    pub const DEFAULT: DosDateTime = DosDateTime {
        year: 1980, month: 1, day: 1,
        hour: 0, minute: 0, second: 0,
    };

    /// Pack the time-of-day fields into the 16-bit DOS time word.
    pub fn dos_time(&self) -> u16 {
        ((self.hour as u16) << 11)
            | ((self.minute as u16) << 5)
            | ((self.second as u16) / 2)
    }

    /// Pack the calendar fields into the 16-bit DOS date word.
    pub fn dos_date(&self) -> u16 {
        let year_offset = self.year.saturating_sub(1980);
        (year_offset << 9)
            | ((self.month as u16) << 5)
            | (self.day as u16)
    }

    /// Inverse of `dos_time` / `dos_date` — unpack a stored entry.
    pub fn from_dos(date: u16, time: u16) -> Self {
        DosDateTime {
            year:   (date >> 9) + 1980,
            month:  ((date >> 5) & 0x0F) as u8,
            day:    (date & 0x1F) as u8,
            hour:   (time >> 11) as u8,
            minute: ((time >> 5) & 0x3F) as u8,
            second: ((time & 0x1F) * 2) as u8,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let dt = DosDateTime { year: 2024, month: 3, day: 15, hour: 14, minute: 30, second: 44 };
        let back = DosDateTime::from_dos(dt.dos_date(), dt.dos_time());
        assert_eq!(back.year, 2024);
        assert_eq!(back.month, 3);
        assert_eq!(back.day, 15);
        assert_eq!(back.hour, 14);
        assert_eq!(back.minute, 30);
        // second was 44, gets rounded down to 44 (already even).
        assert_eq!(back.second, 44);
    }
}
