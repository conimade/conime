//! Pure arithmetic bounds validation for the `conime_core.bin` container.
//!
//! Production mirror of `verified::bin_bounds` (which is compiled only by
//! Verus). Keeping the header magic check, section table sizing and
//! `(offset, size) -> (start, end)` bound computation here makes the binary
//! loader independently testable and keeps all integer arithmetic checked.

pub const FORMAT_VERSION: u32 = 2;
pub const HEADER_SIZE: u64 = 16;
pub const SECTION_ENTRY_SIZE: u64 = 16;
pub const LEGACY_SECTION_COUNT: u64 = 12;
pub const SECTION_COUNT: u64 = 15;

const MAGIC: u32 = 0x4D49_4E43; // "CNIM" little endian

/// Validate the fixed 16-byte header and return the number of section entries.
///
/// Returns `None` for any corrupt header: bad magic, unknown version/count
/// pair, or a section table that does not fit inside `data_len`.
pub fn parse_header(data_len: u64, magic: u32, version: u32, count: u32) -> Option<u64> {
    if magic != MAGIC || data_len < HEADER_SIZE {
        return None;
    }
    let section_count = if version == 1 && count == LEGACY_SECTION_COUNT as u32 {
        LEGACY_SECTION_COUNT
    } else if version == FORMAT_VERSION && count == SECTION_COUNT as u32 {
        SECTION_COUNT
    } else {
        return None;
    };
    let table_bytes = section_count.checked_mul(SECTION_ENTRY_SIZE)?;
    let table_end = HEADER_SIZE.checked_add(table_bytes)?;
    if table_end > data_len {
        return None;
    }
    Some(section_count)
}

/// Base offset of section entry `index` inside the section table.
///
/// Returns `None` when `index` is outside the fixed 15-entry table.
pub fn section_entry_base(index: u64) -> Option<u64> {
    if index >= SECTION_COUNT {
        return None;
    }
    let relative = index.checked_mul(SECTION_ENTRY_SIZE)?;
    let base = HEADER_SIZE.checked_add(relative)?;
    let end = base.checked_add(SECTION_ENTRY_SIZE)?;
    if end > HEADER_SIZE + SECTION_COUNT * SECTION_ENTRY_SIZE {
        return None;
    }
    Some(base)
}

/// Compute the validated slice range `[start, end)` for one section.
///
/// Returns `None` if `offset + size` overflows `u64` or if either endpoint
/// lies beyond `data_len`. A returned range always satisfies
/// `start == offset`, `start <= end` and `end <= data_len`.
pub fn section_bounds(data_len: u64, offset: u64, size: u64) -> Option<(u64, u64)> {
    let end = offset.checked_add(size)?;
    if offset > data_len || end > data_len {
        return None;
    }
    Some((offset, end))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_validation_rejects_corrupt_headers() {
        assert_eq!(parse_header(4096, MAGIC, FORMAT_VERSION, 15), Some(15));
        assert_eq!(parse_header(4096, MAGIC, 1, 12), Some(12));
        assert_eq!(parse_header(16, MAGIC, FORMAT_VERSION, 15), None);
        assert_eq!(parse_header(4096, MAGIC ^ 1, FORMAT_VERSION, 15), None);
        assert_eq!(parse_header(4096, MAGIC, 3, 15), None);
        assert_eq!(parse_header(4096, MAGIC, FORMAT_VERSION, 12), None);
        assert_eq!(parse_header(4096, MAGIC, 1, 15), None);
        assert_eq!(parse_header(u64::MAX, MAGIC, FORMAT_VERSION, 15), Some(15));
    }

    #[test]
    fn section_bounds_rejects_overflow_and_out_of_range() {
        assert_eq!(section_bounds(100, 10, 20), Some((10, 30)));
        assert_eq!(section_bounds(100, 100, 0), Some((100, 100)));
        assert_eq!(section_bounds(100, 90, 20), None);
        assert_eq!(section_bounds(100, 101, 0), None);
        assert_eq!(section_bounds(u64::MAX, u64::MAX - 5, 10), None);
        assert_eq!(section_bounds(u64::MAX, 0, u64::MAX), Some((0, u64::MAX)));
    }

    #[test]
    fn section_entry_bases_stay_inside_table() {
        let table_end = HEADER_SIZE + SECTION_COUNT * SECTION_ENTRY_SIZE;
        for index in 0..SECTION_COUNT {
            let base = section_entry_base(index).expect("in-range index");
            assert_eq!(base, HEADER_SIZE + index * SECTION_ENTRY_SIZE);
            assert!(base + SECTION_ENTRY_SIZE <= table_end);
        }
        assert_eq!(section_entry_base(SECTION_COUNT), None);
        assert_eq!(section_entry_base(u64::MAX), None);
    }
}
