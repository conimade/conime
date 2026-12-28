//! Verus-verified model of `conime_core.bin` header and section bounds.
//!
//! Mirrors `crate::bin_bounds` (the production loader helper). Every accepted
//! header table and every accepted section range is proven to be free of
//! integer overflow and to stay within the backing buffer, for arbitrary input
//! lengths and arbitrary corrupt header bytes.

use vstd::prelude::*;

verus! {

pub const FORMAT_VERSION: u32 = 2;
pub const HEADER_SIZE: u64 = 16;
pub const SECTION_ENTRY_SIZE: u64 = 16;
pub const LEGACY_SECTION_COUNT: u64 = 12;
pub const SECTION_COUNT: u64 = 15;

const MAGIC: u32 = 0x4D49_4E43; // "CNIM" little endian

pub open spec fn table_end(section_count: nat) -> nat {
    HEADER_SIZE as nat + section_count * (SECTION_ENTRY_SIZE as nat)
}

pub open spec fn section_end(offset: nat, size: nat) -> nat {
    offset + size
}

/// Header magic/version/count validation and section table size check.
///
/// For any `data_len`, `magic`, `version` and `count`, a returned section
/// count is one of the two known formats, matches its version/count pair, and
/// its section table `[HEADER_SIZE, table_end)` fits inside the buffer.
pub fn parse_header(data_len: u64, magic: u32, version: u32, count: u32) -> (result: Option<u64>)
    ensures
        match result {
            Some(n) => {
                (n == LEGACY_SECTION_COUNT || n == SECTION_COUNT)
                && (n == LEGACY_SECTION_COUNT ==> version == 1 && count == LEGACY_SECTION_COUNT as u32)
                && (n == SECTION_COUNT ==> version == FORMAT_VERSION && count == SECTION_COUNT as u32)
                && data_len as nat >= HEADER_SIZE as nat
                && table_end(n as nat) <= data_len as nat
            }
            None => true,
        },
{
    if magic != MAGIC {
        return None;
    }
    if data_len < HEADER_SIZE {
        return None;
    }
    let section_count: u64;
    if version == 1 && count == LEGACY_SECTION_COUNT as u32 {
        section_count = LEGACY_SECTION_COUNT;
    } else if version == FORMAT_VERSION && count == SECTION_COUNT as u32 {
        section_count = SECTION_COUNT;
    } else {
        return None;
    }
    proof {
        assert(section_count == LEGACY_SECTION_COUNT || section_count == SECTION_COUNT);
        assert(section_count <= SECTION_COUNT);
        assert(section_count * SECTION_ENTRY_SIZE <= SECTION_COUNT * SECTION_ENTRY_SIZE);
        assert(SECTION_COUNT * SECTION_ENTRY_SIZE <= u64::MAX);
    }
    let table_bytes = match section_count.checked_mul(SECTION_ENTRY_SIZE) {
        Some(value) => value,
        None => return None,
    };
    let end = match HEADER_SIZE.checked_add(table_bytes) {
        Some(value) => value,
        None => return None,
    };
    if end > data_len {
        return None;
    }
    proof {
        assert(table_bytes as nat == section_count as nat * (SECTION_ENTRY_SIZE as nat));
        assert(end as nat == table_end(section_count as nat));
    }
    Some(section_count)
}

/// Compute the base offset of section entry `index` in the fixed 15-entry
/// section table. The returned base and the 16-byte entry it addresses both
/// stay within the full section table.
pub fn section_entry_base(index: u64) -> (result: Option<u64>)
    ensures
        match result {
            Some(base) => {
                index < SECTION_COUNT
                && base as nat == HEADER_SIZE as nat + index as nat * (SECTION_ENTRY_SIZE as nat)
                && base as nat + SECTION_ENTRY_SIZE as nat <= table_end(SECTION_COUNT as nat)
            }
            None => true,
        },
{
    if index >= SECTION_COUNT {
        return None;
    }
    proof {
        assert(index < SECTION_COUNT);
        assert(index * SECTION_ENTRY_SIZE <= (SECTION_COUNT - 1) * SECTION_ENTRY_SIZE);
        assert(index * SECTION_ENTRY_SIZE <= u64::MAX);
        assert(HEADER_SIZE + index * SECTION_ENTRY_SIZE <= HEADER_SIZE + (SECTION_COUNT - 1) * SECTION_ENTRY_SIZE);
        assert(HEADER_SIZE + index * SECTION_ENTRY_SIZE <= u64::MAX);
    }
    let relative = index * SECTION_ENTRY_SIZE;
    let base = HEADER_SIZE + relative;
    Some(base)
}

/// Compute the validated slice range `[start, end)` for one section.
///
/// The result is `Some((start, end))` only when `offset + size` does not
/// overflow `u64` and both endpoints fit in the buffer; in that case
/// `start == offset`, `start <= end` and `end <= data_len`. Overflowing or
/// out-of-range corrupt values always return `None`.
pub fn section_bounds(data_len: u64, offset: u64, size: u64) -> (result: Option<(u64, u64)>)
    ensures
        match result {
            Some(bounds) => {
                bounds.0 == offset
                && bounds.1 as nat == section_end(offset as nat, size as nat)
                && bounds.0 <= bounds.1
                && bounds.1 <= data_len
                && bounds.1 as nat <= data_len as nat
            }
            None => true,
        },
{
    let end = match offset.checked_add(size) {
        Some(value) => value,
        None => return None,
    };
    proof {
        assert(end as nat == section_end(offset as nat, size as nat));
    }
    if offset > data_len || end > data_len {
        return None;
    }
    Some((offset, end))
}

} // verus!
