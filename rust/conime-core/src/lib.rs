use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

#[cfg(verus_keep_ghost)]
pub mod verified;

pub mod voice_clean;
pub use voice_clean::{clean_voice_segment, clean_voice_text, merge_segment_overlap};
pub mod voice_learn;
pub use voice_learn::{
    build_hotwords_text, read_entries_from_file, write_hotwords_file, VoiceCorrectionLearner,
    VoiceLearnerEntry, BUILTIN_VOICE_HOTWORDS, MAX_LEARNED_WORDS,
};

pub const FORMAT_VERSION: u32 = 2;
pub const HEADER_SIZE: usize = 16;
pub const SECTION_ENTRY_SIZE: usize = 16;
pub const LEGACY_SECTION_COUNT: usize = 12;
pub const SECTION_COUNT: usize = 15;

const MAGIC: u32 = 0x4D49_4E43; // "CNIM" little endian
const UNKNOWN_RANK: i32 = 100_000;
const NO_RANK: u16 = 0xFFFF;
const SCRIPT_BITSET_BYTES: usize = 8192;
const SYLLABLE_ENTRY_SIZE: usize = 16;
const PAIR_SIZE: usize = 8;
const ENGLISH_ENTRY_SIZE: usize = 8;

const CHAR_ORDER: usize = 0;
const SYLLABLES: usize = 1;
const KEY_DATA: usize = 2;
const CANDIDATE_DATA: usize = 3;
const SCRIPT_SC_BMP: usize = 4;
const SCRIPT_SC_NONBMP: usize = 5;
const SCRIPT_TC_BMP: usize = 6;
const SCRIPT_TC_NONBMP: usize = 7;
const S2T_PAIRS: usize = 8;
const T2S_PAIRS: usize = 9;
const ENGLISH_META: usize = 10;
const ENGLISH_DATA: usize = 11;
const ZHUYIN_PREFIXES: usize = 12;
const ENGLISH_SORTED: usize = 13;
const ENGLISH_PREFIX: usize = 14;
const ZHUYIN_PREFIX_ENTRY_SIZE: usize = 8;
const ENGLISH_SORTED_ENTRY_SIZE: usize = 8;
const ENGLISH_PREFIX_ENTRY_SIZE: usize = 8;
const ENGLISH_PREFIX_TABLE_SIZE: usize = 26 + 26 * 26 + 26 * 26 * 26;

const TONE_CHARS: [u16; 4] = [0x02CA, 0x02C7, 0x02CB, 0x02D9];

#[derive(Clone, Copy, Default)]
struct Section<'a> {
    data: &'a [u8],
    count: u32,
}

#[inline]
fn read_u16(data: &[u8], offset: usize) -> Option<u16> {
    let bytes = data.get(offset..offset + 2)?;
    Some(u16::from_le_bytes([bytes[0], bytes[1]]))
}

#[inline]
fn read_u32(data: &[u8], offset: usize) -> Option<u32> {
    let bytes = data.get(offset..offset + 4)?;
    Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

#[inline]
fn read_u16_unchecked(data: &[u8], index: usize) -> u16 {
    let offset = index * 2;
    match data.get(offset..offset + 2) {
        Some(bytes) => u16::from_le_bytes([bytes[0], bytes[1]]),
        None => 0,
    }
}

#[inline]
fn read_u32_unchecked(data: &[u8], index: usize) -> u32 {
    let offset = index * 4;
    match data.get(offset..offset + 4) {
        Some(bytes) => u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
        None => 0,
    }
}

#[inline]
pub fn is_tone(value: u16) -> bool {
    TONE_CHARS.contains(&value)
}

fn prefix_match(text: &[u8], key_offset: usize, prefix: &[u16], length: usize) -> bool {
    for index in 0..length {
        let word_index = key_offset + index;
        let unit = read_u16_unchecked(text, word_index);
        if unit != prefix[index] {
            return false;
        }
    }
    true
}

fn ascii_prefix_match(word: &[u8], prefix: &[u8]) -> bool {
    if word.len() < prefix.len() {
        return false;
    }
    word[..prefix.len()] == *prefix
}

fn append_utf16(code_point: u32, out: &mut Vec<u16>) {
    if code_point <= 0xFFFF {
        out.push(code_point as u16);
    } else {
        let value = code_point - 0x10000;
        out.push((0xD800 + (value >> 10)) as u16);
        out.push((0xDC00 + (value & 0x3FF)) as u16);
    }
}

fn decode_code_points(text: &[u16]) -> Vec<u32> {
    let mut out = Vec::with_capacity(text.len());
    let mut index = 0;
    while index < text.len() {
        let mut code_point = u32::from(text[index]);
        let mut units = 1;
        if (0xD800..=0xDBFF).contains(&code_point) && index + 1 < text.len() {
            let low = u32::from(text[index + 1]);
            if (0xDC00..=0xDFFF).contains(&low) {
                code_point = 0x10000 + ((code_point - 0xD800) << 10) + (low - 0xDC00);
                units = 2;
            }
        }
        out.push(code_point);
        index += units;
    }
    out
}

pub fn trim_tones(text: &[u16]) -> &[u16] {
    let mut end = text.len();
    while end > 0 && is_tone(text[end - 1]) {
        end -= 1;
    }
    &text[..end]
}

/// Read-only dictionary engine backed by one mmapped binary asset.
///
/// The caller keeps the backing buffer alive and immutable for the lifetime of
/// the engine. The engine itself owns only the derived rank tables and learning
/// state.
struct RankTables {
    bmp: Vec<u16>,
    non_bmp: Vec<(u32, u16)>,
}

/// Reusable scratch space for one candidate query. `marks` is indexed by
/// character frequency rank and compared against the current `generation`, so
/// every query resets the deduplication state in O(1) without allocating a map.
struct QueryScratch {
    marks: Vec<u32>,
    positions: Vec<u32>,
    generation: u32,
    entries: Vec<(u32, i32, u32)>,
}

impl QueryScratch {
    fn new(char_count: usize) -> Self {
        Self {
            marks: vec![0; char_count],
            positions: vec![0; char_count],
            generation: 0,
            entries: Vec::with_capacity(2048),
        }
    }

    fn begin_query(&mut self) -> u32 {
        self.generation = self.generation.wrapping_add(1);
        if self.generation == 0 {
            self.marks.fill(0);
            self.generation = 1;
        }
        self.entries.clear();
        self.generation
    }
}

pub struct Core<'a> {
    sections: [Section<'a>; SECTION_COUNT],
    format_version: u32,
    ranks: OnceLock<RankTables>,
    syllable_order: OnceLock<Vec<u32>>,
    scratch: RefCell<QueryScratch>,
    zhuyin_index: OnceLock<HashMap<char, Vec<String>>>,
    voice_learner: OnceLock<VoiceCorrectionLearner>,
    voice_learner_path: Option<PathBuf>,
    learned: HashMap<Vec<u16>, Vec<u32>>,
    learning_enabled: bool,
    valid: bool,
}

impl<'a> Core<'a> {
    pub fn new(data: &'a [u8]) -> Option<Self> {
        let mut core = Core {
            sections: [Section::default(); SECTION_COUNT],
            format_version: 0,
            ranks: OnceLock::new(),
            syllable_order: OnceLock::new(),
            scratch: RefCell::new(QueryScratch::new(0)),
            zhuyin_index: OnceLock::new(),
            voice_learner: OnceLock::new(),
            voice_learner_path: None,
            learned: HashMap::new(),
            learning_enabled: true,
            valid: false,
        };
        if core.load(data) {
            Some(core)
        } else {
            None
        }
    }

    fn load(&mut self, data: &'a [u8]) -> bool {
        if data.len() < HEADER_SIZE {
            return false;
        }
        let magic = match read_u32(data, 0) {
            Some(value) => value,
            None => return false,
        };
        let version = match read_u32(data, 4) {
            Some(value) => value,
            None => return false,
        };
        let count = match read_u32(data, 8) {
            Some(value) => value,
            None => return false,
        };
        let section_count = match version {
            1 if count as usize == LEGACY_SECTION_COUNT => LEGACY_SECTION_COUNT,
            FORMAT_VERSION if count as usize == SECTION_COUNT => SECTION_COUNT,
            _ => return false,
        };
        if magic != MAGIC {
            return false;
        }
        let table_end = match HEADER_SIZE.checked_add(section_count * SECTION_ENTRY_SIZE) {
            Some(value) => value,
            None => return false,
        };
        if table_end > data.len() {
            return false;
        }

        for index in 0..section_count {
            let base = HEADER_SIZE + index * SECTION_ENTRY_SIZE;
            let offset = match read_u32(data, base) {
                Some(value) => value as usize,
                None => return false,
            };
            let size = match read_u32(data, base + 4) {
                Some(value) => value as usize,
                None => return false,
            };
            let section_count = match read_u32(data, base + 8) {
                Some(value) => value,
                None => return false,
            };
            let end = match offset.checked_add(size) {
                Some(value) => value,
                None => return false,
            };
            if offset > data.len() || end > data.len() {
                return false;
            }
            self.sections[index] = Section {
                data: &data[offset..end],
                count: section_count,
            };
        }

        let char_order = self.sections[CHAR_ORDER];
        let syllables = self.sections[SYLLABLES];
        let key_data = self.sections[KEY_DATA];
        let candidate_data = self.sections[CANDIDATE_DATA];
        let sc_bmp = self.sections[SCRIPT_SC_BMP];
        let sc_non_bmp = self.sections[SCRIPT_SC_NONBMP];
        let tc_bmp = self.sections[SCRIPT_TC_BMP];
        let tc_non_bmp = self.sections[SCRIPT_TC_NONBMP];
        let s2t = self.sections[S2T_PAIRS];
        let t2s = self.sections[T2S_PAIRS];
        let english_meta = self.sections[ENGLISH_META];
        let english_data = self.sections[ENGLISH_DATA];

        if !section_matches(char_order, 4)
            || !section_matches(syllables, SYLLABLE_ENTRY_SIZE)
            || !section_matches(key_data, 2)
            || !section_matches(candidate_data, 4)
            || sc_bmp.data.len() < SCRIPT_BITSET_BYTES
            || tc_bmp.data.len() < SCRIPT_BITSET_BYTES
            || !section_matches(sc_non_bmp, 4)
            || !section_matches(tc_non_bmp, 4)
            || !section_matches(s2t, PAIR_SIZE)
            || !section_matches(t2s, PAIR_SIZE)
            || !section_matches(english_meta, ENGLISH_ENTRY_SIZE)
        {
            return false;
        }
        let _ = english_data;

        for index in 0..syllables.count as usize {
            let base = index * SYLLABLE_ENTRY_SIZE;
            let key_off = match read_u32(syllables.data, base) {
                Some(value) => u64::from(value),
                None => return false,
            };
            let key_len = match read_u16(syllables.data, base + 4) {
                Some(value) => u64::from(value),
                None => return false,
            };
            let cand_off = match read_u32(syllables.data, base + 8) {
                Some(value) => u64::from(value),
                None => return false,
            };
            let cand_len = match read_u32(syllables.data, base + 12) {
                Some(value) => u64::from(value),
                None => return false,
            };
            if key_off + key_len > u64::from(key_data.count)
                || cand_off + cand_len > u64::from(candidate_data.count)
            {
                return false;
            }
        }
        for index in 0..english_meta.count as usize {
            let base = index * ENGLISH_ENTRY_SIZE;
            let offset = match read_u32(english_meta.data, base) {
                Some(value) => u64::from(value),
                None => return false,
            };
            let length = match read_u16(english_meta.data, base + 4) {
                Some(value) => u64::from(value),
                None => return false,
            };
            if offset + length > english_data.data.len() as u64 {
                return false;
            }
        }

        if version == FORMAT_VERSION {
            let zhuyin_prefixes = self.sections[ZHUYIN_PREFIXES];
            let english_sorted = self.sections[ENGLISH_SORTED];
            let english_prefix = self.sections[ENGLISH_PREFIX];
            if !section_matches(zhuyin_prefixes, ZHUYIN_PREFIX_ENTRY_SIZE)
                || !section_matches(english_sorted, ENGLISH_SORTED_ENTRY_SIZE)
                || !section_matches(english_prefix, ENGLISH_PREFIX_ENTRY_SIZE)
                || english_prefix.count as usize != ENGLISH_PREFIX_TABLE_SIZE
                || english_sorted.count != english_meta.count
            {
                return false;
            }
            for index in 0..zhuyin_prefixes.count as usize {
                let base = index * ZHUYIN_PREFIX_ENTRY_SIZE;
                let (Some(offset), Some(length)) = (
                    read_u32(zhuyin_prefixes.data, base),
                    read_u16(zhuyin_prefixes.data, base + 4),
                ) else {
                    return false;
                };
                if u64::from(offset) + u64::from(length) > u64::from(key_data.count) {
                    return false;
                }
            }
            for index in 0..english_sorted.count as usize {
                let base = index * ENGLISH_SORTED_ENTRY_SIZE;
                let (Some(offset), Some(length), Some(rank)) = (
                    read_u32(english_sorted.data, base),
                    read_u16(english_sorted.data, base + 4),
                    read_u16(english_sorted.data, base + 6),
                ) else {
                    return false;
                };
                if u64::from(offset) + u64::from(length) > english_data.data.len() as u64
                    || u32::from(rank) >= english_meta.count
                {
                    return false;
                }
            }
            for index in 0..english_prefix.count as usize {
                let base = index * ENGLISH_PREFIX_ENTRY_SIZE;
                let (Some(start), Some(end)) = (
                    read_u32(english_prefix.data, base),
                    read_u32(english_prefix.data, base + 4),
                ) else {
                    return false;
                };
                if start > end || u64::from(end) > u64::from(english_sorted.count) {
                    return false;
                }
            }
        }

        self.scratch = RefCell::new(QueryScratch::new(char_order.count as usize));
        self.format_version = version;
        self.valid = true;
        true
    }

    fn syllable_order(&self) -> &Vec<u32> {
        self.syllable_order.get_or_init(|| {
            let syllables = self.sections[SYLLABLES];
            let key_data = self.key_data();
            let mut order: Vec<u32> = (0..syllables.count).collect();
            order.sort_unstable_by(|&left, &right| {
                let left_base = left as usize * SYLLABLE_ENTRY_SIZE;
                let right_base = right as usize * SYLLABLE_ENTRY_SIZE;
                let left_off = read_u32(syllables.data, left_base).unwrap_or(0) as usize;
                let left_len = read_u16(syllables.data, left_base + 4).unwrap_or(0) as usize;
                let right_off = read_u32(syllables.data, right_base).unwrap_or(0) as usize;
                let right_len = read_u16(syllables.data, right_base + 4).unwrap_or(0) as usize;
                let common = left_len.min(right_len);
                for index in 0..common {
                    let a = read_u16_unchecked(key_data, left_off + index);
                    let b = read_u16_unchecked(key_data, right_off + index);
                    match a.cmp(&b) {
                        Ordering::Equal => {}
                        other => return other,
                    }
                }
                left_len.cmp(&right_len)
            });
            order
        })
    }

    /// First syllable order index whose key is not lexicographically smaller
    /// than `prefix`.
    fn syllable_lower_bound(&self, order: &[u32], prefix: &[u16]) -> usize {
        let syllables = self.sections[SYLLABLES];
        let key_data = self.key_data();
        let mut low = 0usize;
        let mut high = order.len();
        while low < high {
            let mid = low + (high - low) / 2;
            let base = order[mid] as usize * SYLLABLE_ENTRY_SIZE;
            let key_off = read_u32(syllables.data, base).unwrap_or(0) as usize;
            let key_len = read_u16(syllables.data, base + 4).unwrap_or(0) as usize;
            match Self::compare_prefix_key(key_data, key_off, key_len, prefix) {
                Ordering::Less => low = mid + 1,
                Ordering::Equal | Ordering::Greater => high = mid,
            }
        }
        low
    }

    fn rank_tables(&self) -> &RankTables {
        self.ranks.get_or_init(|| {
            let char_order = self.sections[CHAR_ORDER];
            let mut tables = RankTables {
                bmp: vec![NO_RANK; 65536],
                non_bmp: Vec::new(),
            };
            for index in 0..char_order.count as usize {
                let code_point = read_u32_unchecked(char_order.data, index);
                let rank = if index < NO_RANK as usize {
                    index as u16
                } else {
                    NO_RANK
                };
                if code_point <= 0xFFFF {
                    tables.bmp[code_point as usize] = rank;
                } else {
                    tables.non_bmp.push((code_point, rank));
                }
            }
            tables
                .non_bmp
                .sort_unstable_by_key(|&(code_point, _)| code_point);
            tables
        })
    }

    /// Reverse index from a Han character to every tone-stripped Zhuyin
    /// syllable that can produce it in the loaded dictionary.
    fn zhuyin_index(&self) -> &HashMap<char, Vec<String>> {
        self.zhuyin_index.get_or_init(|| {
            let mut index: HashMap<char, Vec<String>> = HashMap::new();
            if !self.valid {
                return index;
            }
            let syllables = self.sections[SYLLABLES];
            let key_data = self.sections[KEY_DATA].data;
            let candidate_data = self.sections[CANDIDATE_DATA].data;
            for entry in 0..syllables.count as usize {
                let base = entry * SYLLABLE_ENTRY_SIZE;
                let key_off = read_u32(syllables.data, base).unwrap_or(0) as usize;
                let key_len = read_u16(syllables.data, base + 4).unwrap_or(0) as usize;
                let cand_off = read_u32(syllables.data, base + 8).unwrap_or(0) as usize;
                let cand_len = read_u32(syllables.data, base + 12).unwrap_or(0) as usize;
                let mut units = Vec::with_capacity(key_len);
                for i in 0..key_len {
                    let Some(offset) = (key_off + i).checked_mul(2) else {
                        break;
                    };
                    let bytes = match key_data.get(offset..offset + 2) {
                        Some(bytes) => bytes,
                        None => break,
                    };
                    let unit = u16::from_le_bytes([bytes[0], bytes[1]]);
                    if !is_tone(unit) {
                        units.push(unit);
                    }
                }
                if units.is_empty() {
                    continue;
                }
                let Ok(syllable) = String::from_utf16(&units) else {
                    continue;
                };
                for i in 0..cand_len {
                    let Some(offset) = (cand_off + i).checked_mul(4) else {
                        break;
                    };
                    let bytes = match candidate_data.get(offset..offset + 4) {
                        Some(bytes) => bytes,
                        None => break,
                    };
                    let code_point = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
                    let Some(ch) = char::from_u32(code_point) else {
                        continue;
                    };
                    let readings = index.entry(ch).or_default();
                    if !readings.iter().any(|existing| existing == &syllable) {
                        readings.push(syllable.clone());
                    }
                }
            }
            index
        })
    }

    /// Tone-stripped Zhuyin readings for one character (empty when unknown).
    pub fn lookup_zhuyin_no_tone(&self, ch: char) -> Vec<String> {
        self.zhuyin_index().get(&ch).cloned().unwrap_or_default()
    }

    /// Clone the reverse index for a `VoiceCorrectionLearner`.
    pub fn build_zhuyin_index(&self) -> HashMap<char, Vec<String>> {
        self.zhuyin_index().clone()
    }

    #[inline]
    fn key_data(&self) -> &'a [u8] {
        self.sections[KEY_DATA].data
    }

    #[inline]
    fn candidate_data(&self) -> &'a [u8] {
        self.sections[CANDIDATE_DATA].data
    }

    #[inline]
    fn rank_of(&self, code_point: u32) -> i32 {
        let tables = self.rank_tables();
        if code_point <= 0xFFFF {
            let rank = tables.bmp[code_point as usize];
            if rank == NO_RANK {
                UNKNOWN_RANK
            } else {
                rank as i32
            }
        } else {
            match tables
                .non_bmp
                .binary_search_by_key(&code_point, |&(key, _)| key)
            {
                Ok(index) => {
                    let rank = tables.non_bmp[index].1;
                    if rank == NO_RANK {
                        UNKNOWN_RANK
                    } else {
                        rank as i32
                    }
                }
                Err(_) => UNKNOWN_RANK,
            }
        }
    }

    fn is_display(&self, code_point: u32, traditional: bool) -> bool {
        if code_point <= 0xFFFF {
            let section = if traditional {
                self.sections[SCRIPT_TC_BMP]
            } else {
                self.sections[SCRIPT_SC_BMP]
            };
            let byte_index = (code_point >> 3) as usize;
            let byte = match section.data.get(byte_index) {
                Some(value) => *value,
                None => return false,
            };
            ((byte >> (code_point & 7)) & 1) != 0
        } else {
            let section = if traditional {
                self.sections[SCRIPT_TC_NONBMP]
            } else {
                self.sections[SCRIPT_SC_NONBMP]
            };
            let mut low = 0usize;
            let mut high = section.count as usize;
            while low < high {
                let mid = low + (high - low) / 2;
                let value = read_u32_unchecked(section.data, mid);
                if value < code_point {
                    low = mid + 1;
                } else {
                    high = mid;
                }
            }
            low < section.count as usize
                && read_u32_unchecked(section.data, low) == code_point
        }
    }

    fn add_score(
        &self,
        scratch: &mut QueryScratch,
        generation: u32,
        sequence: &mut u32,
        code_point: u32,
        rank: i32,
        score: i32,
    ) {
        if rank != UNKNOWN_RANK && (rank as usize) < scratch.marks.len() {
            let index = rank as usize;
            if scratch.marks[index] == generation {
                let position = scratch.positions[index] as usize;
                if let Some(existing) = scratch.entries.get_mut(position) {
                    if score < existing.1 {
                        existing.1 = score;
                    }
                }
                return;
            }
            scratch.marks[index] = generation;
            scratch.positions[index] = scratch.entries.len() as u32;
            scratch.entries.push((code_point, score, *sequence));
            *sequence = sequence.wrapping_add(1);
            return;
        }
        // Characters outside `char_order` are rare; dedup them linearly so
        // they still behave identically without touching a hash map.
        if let Some(existing) = scratch
            .entries
            .iter_mut()
            .find(|entry| entry.0 == code_point)
        {
            if score < existing.1 {
                existing.1 = score;
            }
            return;
        }
        scratch.entries.push((code_point, score, *sequence));
        *sequence = sequence.wrapping_add(1);
    }

    fn sorted_points(entries: &[(u32, i32, u32)]) -> Vec<u32> {
        let mut items: Vec<(i32, u32, u32)> = entries
            .iter()
            .map(|&(code_point, score, sequence)| (score, sequence, code_point))
            .collect();
        items.sort_unstable_by(|left, right| left.0.cmp(&right.0).then(left.1.cmp(&right.1)));
        items.into_iter().map(|(_, _, code_point)| code_point).collect()
    }

    fn scored_candidates(
        &self,
        prefix: &[u16],
        traditional: bool,
        learned: Option<&HashMap<Vec<u16>, Vec<u32>>>,
        mut emit: Option<&mut dyn FnMut(&[u32], bool) -> bool>,
    ) -> Vec<u32> {
        if !self.valid || prefix.is_empty() {
            return Vec::new();
        }
        let typed_length = prefix.len();
        let symbols = trim_tones(prefix);
        let learned_chars = learned
            .and_then(|map| map.get(symbols))
            .filter(|chars| !chars.is_empty());

        let syllables = self.sections[SYLLABLES];
        let key_data = self.key_data();
        let order = self.syllable_order();
        let start = self.syllable_lower_bound(order, prefix);
        let mut matched: Vec<usize> = Vec::new();
        for &entry in &order[start..] {
            let base = entry as usize * SYLLABLE_ENTRY_SIZE;
            let key_off = read_u32(syllables.data, base).unwrap_or(0) as usize;
            let key_len = read_u16(syllables.data, base + 4).unwrap_or(0) as usize;
            if key_len < typed_length || !prefix_match(key_data, key_off, prefix, typed_length) {
                break;
            }
            matched.push(entry as usize);
        }
        // Tie-breaking follows the original dictionary order, not the search
        // index order, so sort the matched entries back by their table index.
        matched.sort_unstable();
        let mut exact_ranges: Vec<(usize, usize)> = Vec::new();
        let mut extended_ranges: Vec<(usize, usize)> = Vec::new();
        for index in matched {
            let base = index * SYLLABLE_ENTRY_SIZE;
            let key_off = read_u32(syllables.data, base).unwrap_or(0) as usize;
            let key_len = read_u16(syllables.data, base + 4).unwrap_or(0) as usize;
            let cand_off = read_u32(syllables.data, base + 8).unwrap_or(0) as usize;
            let cand_len = read_u32(syllables.data, base + 12).unwrap_or(0) as usize;

            let mut only_tones = true;
            for unit in typed_length..key_len {
                let value = read_u16_unchecked(key_data, key_off + unit);
                if !is_tone(value) {
                    only_tones = false;
                    break;
                }
            }
            if only_tones {
                exact_ranges.push((cand_off, cand_len));
            } else {
                extended_ranges.push((cand_off, cand_len));
            }
        }

        let chosen = if exact_ranges.is_empty() {
            extended_ranges
        } else {
            exact_ranges
        };
        if chosen.is_empty() {
            if let Some(callback) = emit.as_deref_mut() {
                callback(&[], true);
            }
            return Vec::new();
        }

        let candidate_data = self.candidate_data();
        let mut scratch = self.scratch.borrow_mut();
        let generation = scratch.begin_query();
        let mut sequence = 0u32;
        let chunk_size = if emit.is_some() && chosen.len() > 1 {
            ((chosen.len() + 3) / 4).max(1)
        } else {
            chosen.len()
        };
        let mut final_points = Vec::new();
        let mut processed = 0usize;
        for chunk in chosen.chunks(chunk_size) {
            for &(cand_off, cand_len) in chunk {
                for unit in 0..cand_len {
                    let code_point = read_u32_unchecked(candidate_data, cand_off + unit);
                    if !self.is_display(code_point, traditional) {
                        continue;
                    }
                    let rank = self.rank_of(code_point);
                    let score = if let Some(learned_chars) = learned_chars {
                        let mut value = UNKNOWN_RANK;
                        for (learned_index, &learned_cp) in learned_chars.iter().enumerate() {
                            if learned_cp == code_point {
                                value = -1000 + learned_index as i32;
                                break;
                            }
                        }
                        if value == UNKNOWN_RANK {
                            value = rank;
                        }
                        value
                    } else {
                        rank
                    };
                    self.add_score(
                        &mut scratch,
                        generation,
                        &mut sequence,
                        code_point,
                        rank,
                        score,
                    );
                }
            }
            processed += chunk.len();
            let is_last = processed >= chosen.len();
            if let Some(callback) = emit.as_deref_mut() {
                let snapshot = Self::sorted_points(&scratch.entries);
                let keep_going = callback(&snapshot, is_last);
                if is_last {
                    final_points = snapshot;
                } else if !keep_going {
                    return snapshot;
                }
            } else if is_last {
                final_points = Self::sorted_points(&scratch.entries);
            }
        }
        final_points
    }

    pub fn candidates(&self, prefix: &[u16], traditional: bool) -> Vec<u32> {
        let learned = if self.learning_enabled {
            Some(&self.learned)
        } else {
            None
        };
        self.scored_candidates(prefix, traditional, learned, None)
    }

    pub fn candidates_with_learned(
        &self,
        prefix: &[u16],
        traditional: bool,
        learned: Option<&HashMap<Vec<u16>, Vec<u32>>>,
    ) -> Vec<u32> {
        self.scored_candidates(prefix, traditional, learned, None)
    }

    /// Streams progressively sorted candidate snapshots. The callback receives
    /// partial sorted results (final = false) followed by the complete sorted
    /// list (final = true). Returning false from the callback cancels early.
    pub fn candidates_progressive_with_learned<F>(
        &self,
        prefix: &[u16],
        traditional: bool,
        learned: Option<&HashMap<Vec<u16>, Vec<u32>>>,
        mut emit: F,
    ) -> Vec<u32>
    where
        F: FnMut(&[u32], bool) -> bool,
    {
        self.scored_candidates(prefix, traditional, learned, Some(&mut emit))
    }

    pub fn all_candidates(&self) -> Vec<u32> {
        if !self.valid {
            return Vec::new();
        }
        let data = self.candidate_data();
        let count = self.sections[CANDIDATE_DATA].count as usize;
        let mut out = Vec::with_capacity(count);
        for index in 0..count {
            out.push(read_u32_unchecked(data, index));
        }
        out
    }

    /// Fast check whether a prefix yields at least one displayable candidate.
    pub fn has_candidates(&self, prefix: &[u16], traditional: bool) -> bool {
        if !self.valid || prefix.is_empty() {
            return false;
        }
        let typed_length = prefix.len();
        let syllables = self.sections[SYLLABLES];
        let key_data = self.key_data();
        let order = self.syllable_order();
        let start = self.syllable_lower_bound(order, prefix);
        let mut exact_ranges: Vec<(usize, usize)> = Vec::new();
        let mut extended_ranges: Vec<(usize, usize)> = Vec::new();
        for &entry in &order[start..] {
            let base = entry as usize * SYLLABLE_ENTRY_SIZE;
            let key_off = read_u32(syllables.data, base).unwrap_or(0) as usize;
            let key_len = read_u16(syllables.data, base + 4).unwrap_or(0) as usize;
            if key_len < typed_length || !prefix_match(key_data, key_off, prefix, typed_length) {
                break;
            }
            let cand_off = read_u32(syllables.data, base + 8).unwrap_or(0) as usize;
            let cand_len = read_u32(syllables.data, base + 12).unwrap_or(0) as usize;
            let mut only_tones = true;
            for unit in typed_length..key_len {
                if !is_tone(read_u16_unchecked(key_data, key_off + unit)) {
                    only_tones = false;
                    break;
                }
            }
            if only_tones {
                exact_ranges.push((cand_off, cand_len));
            } else {
                extended_ranges.push((cand_off, cand_len));
            }
        }
        let chosen = if exact_ranges.is_empty() {
            extended_ranges
        } else {
            exact_ranges
        };
        let candidate_data = self.candidate_data();
        for (cand_off, cand_len) in chosen {
            for unit in 0..cand_len {
                let code_point = read_u32_unchecked(candidate_data, cand_off + unit);
                if self.is_display(code_point, traditional) {
                    return true;
                }
            }
        }
        false
    }

    fn compare_prefix_key(
        key_data: &[u8],
        key_off: usize,
        key_len: usize,
        prefix: &[u16],
    ) -> Ordering {
        let common = key_len.min(prefix.len());
        for index in 0..common {
            let unit = read_u16_unchecked(key_data, key_off + index);
            match unit.cmp(&prefix[index]) {
                Ordering::Equal => {}
                other => return other,
            }
        }
        key_len.cmp(&prefix.len())
    }

    pub fn is_prefix(&self, prefix: &[u16]) -> bool {
        if !self.valid || prefix.is_empty() {
            return false;
        }
        let key_data = self.key_data();
        if self.format_version >= FORMAT_VERSION {
            let table = self.sections[ZHUYIN_PREFIXES];
            let mut low = 0usize;
            let mut high = table.count as usize;
            while low < high {
                let mid = low + (high - low) / 2;
                let base = mid * ZHUYIN_PREFIX_ENTRY_SIZE;
                let key_off = read_u32(table.data, base).unwrap_or(0) as usize;
                let key_len = read_u16(table.data, base + 4).unwrap_or(0) as usize;
                match Self::compare_prefix_key(key_data, key_off, key_len, prefix) {
                    Ordering::Less => low = mid + 1,
                    Ordering::Greater => high = mid,
                    Ordering::Equal => return true,
                }
            }
            return false;
        }
        let syllables = self.sections[SYLLABLES];
        for index in 0..syllables.count as usize {
            let base = index * SYLLABLE_ENTRY_SIZE;
            let key_off = read_u32(syllables.data, base).unwrap_or(0) as usize;
            let key_len = read_u16(syllables.data, base + 4).unwrap_or(0) as usize;
            if key_len < prefix.len() {
                continue;
            }
            if prefix_match(key_data, key_off, prefix, prefix.len()) {
                return true;
            }
        }
        false
    }

    fn find_pair(&self, pairs: Section<'a>, code_point: u32) -> Option<u32> {
        let mut low = 0usize;
        let mut high = pairs.count as usize;
        while low < high {
            let mid = low + (high - low) / 2;
            let base = mid * PAIR_SIZE;
            let key = read_u32(pairs.data, base).unwrap_or(0);
            if key < code_point {
                low = mid + 1;
            } else {
                high = mid;
            }
        }
        if low >= pairs.count as usize {
            return None;
        }
        let base = low * PAIR_SIZE;
        let key = read_u32(pairs.data, base).unwrap_or(0);
        if key != code_point {
            return None;
        }
        let value = match read_u32(pairs.data, base + 4) {
            Some(value) => value,
            None => return None,
        };
        Some(value)
    }

    /// Returns Some(converted) only when at least one code point changed.
    pub fn to_output(&self, text: &[u16], direction: i32) -> Option<Vec<u16>> {
        if !self.valid || text.is_empty() || (direction != 1 && direction != 2) {
            return None;
        }
        let pairs = self.sections[if direction == 1 { S2T_PAIRS } else { T2S_PAIRS }];
        let mut out = Vec::with_capacity(text.len());
        let mut changed = false;
        let mut index = 0usize;
        while index < text.len() {
            let mut code_point = u32::from(text[index]);
            let mut units = 1usize;
            if (0xD800..=0xDBFF).contains(&code_point) && index + 1 < text.len() {
                let low = u32::from(text[index + 1]);
                if (0xDC00..=0xDFFF).contains(&low) {
                    code_point = 0x10000 + ((code_point - 0xD800) << 10) + (low - 0xDC00);
                    units = 2;
                }
            }
            if let Some(mapped) = self.find_pair(pairs, code_point) {
                append_utf16(mapped, &mut out);
                changed = true;
            } else {
                out.extend_from_slice(&text[index..index + units]);
            }
            index += units;
        }
        if changed {
            Some(out)
        } else {
            None
        }
    }

    pub fn set_learned(&mut self, key: &[u16], chars: &[u16]) {
        let code_points = decode_code_points(chars);
        if code_points.is_empty() {
            self.learned.remove(key);
        } else {
            self.learned.insert(key.to_vec(), code_points);
        }
    }

    pub fn clear_learned(&mut self) {
        self.learned.clear();
    }

    pub fn learn(&mut self, buffer: &[u16], code_point: u32) {
        if code_point > 0x10FFFF {
            return;
        }
        let key = trim_tones(buffer);
        if key.is_empty() {
            return;
        }
        let chars = self.learned.entry(key.to_vec()).or_default();
        chars.retain(|&value| value != code_point);
        chars.insert(0, code_point);
        if chars.len() > 6 {
            chars.truncate(6);
        }
    }

    pub fn set_learning_enabled(&mut self, enabled: bool) {
        self.learning_enabled = enabled;
    }

    fn ensure_voice_learner(&mut self) -> &mut VoiceCorrectionLearner {
        if self.voice_learner.get().is_none() {
            let lookup = self.zhuyin_index().clone();
            let _ = self
                .voice_learner
                .set(VoiceCorrectionLearner::from_lookup(lookup));
        }
        self.voice_learner
            .get_mut()
            .expect("voice learner initialized above")
    }

    /// Initialize the voice correction learner and load `user_hotwords.bin`
    /// from the host-provided path. Missing or corrupt files are tolerated.
    pub fn load_voice_learner<P: AsRef<Path>>(&mut self, path: P) -> bool {
        let path = path.as_ref().to_path_buf();
        let loaded = self.ensure_voice_learner().load_from_file(&path);
        self.voice_learner_path = Some(path);
        loaded
    }

    /// Load an already constructed learner (used by tests and embedders that
    /// keep the word list elsewhere).
    pub fn install_voice_learner(&mut self, learner: VoiceCorrectionLearner) {
        let _ = self.voice_learner.set(learner);
    }

    pub fn voice_learner_mut(&mut self) -> &mut VoiceCorrectionLearner {
        self.ensure_voice_learner()
    }

    pub fn voice_learner(&self) -> Option<&VoiceCorrectionLearner> {
        self.voice_learner.get()
    }

    pub fn on_voice_committed(&mut self, text: &str) {
        self.ensure_voice_learner().on_voice_committed(text);
    }

    pub fn on_backspace(&mut self) {
        self.ensure_voice_learner().on_backspace();
    }

    pub fn on_manual_commit(&mut self, text: &str) {
        self.ensure_voice_learner().on_manual_commit(text);
    }

    pub fn flush_voice_learner(&mut self) {
        if let Some(learner) = self.voice_learner.get_mut() {
            learner.flush();
        }
    }

    pub fn save_voice_learner(&mut self) -> bool {
        let Some(path) = self.voice_learner_path.clone() else {
            return false;
        };
        self.save_voice_learner_to(path)
    }

    pub fn save_voice_learner_to<P: AsRef<Path>>(&mut self, path: P) -> bool {
        let path = path.as_ref().to_path_buf();
        let saved = self.ensure_voice_learner().save_to_file(&path);
        self.voice_learner_path = Some(path);
        saved
    }

    /// Clear learned corrections from memory and delete the persisted file.
    pub fn clear_voice_learner(&mut self) -> bool {
        let learner = self.ensure_voice_learner();
        learner.clear();
        let mut removed = true;
        if let Some(path) = self.voice_learner_path.clone() {
            if let Err(error) = fs::remove_file(&path) {
                removed = error.kind() == std::io::ErrorKind::NotFound;
            }
        }
        removed
    }

    /// Paginated learned-pair listing for settings/history UI (newest first).
    pub fn voice_learner_entries(&self, offset: usize, limit: usize) -> Vec<VoiceLearnerEntry> {
        self.voice_learner
            .get()
            .map(|learner| learner.entries_page(offset, limit))
            .unwrap_or_default()
    }

    /// Remove one learned pair from memory; the caller persists via
    /// `save_voice_learner` (or JNI wrapper) afterwards.
    pub fn remove_voice_learner_entry(&mut self, wrong: &str) -> bool {
        self.ensure_voice_learner().remove_entry(wrong)
    }

    /// Apply learned tone-tolerant homophone corrections to finalized text.
    pub fn apply_voice_correction(&self, text: &str) -> String {
        match self.voice_learner.get() {
            Some(learner) => learner.apply_correction(text),
            None => text.to_string(),
        }
    }

    /// Clean a finalized voice segment and then apply learned corrections,
    /// matching the host finalization pipeline order.
    pub fn clean_voice_segment_learned(
        &self,
        text: &str,
        chinese: bool,
        is_forced_cut: bool,
    ) -> String {
        let cleaned = clean_voice_segment(text, chinese, is_forced_cut);
        self.apply_voice_correction(&cleaned)
    }

    pub fn clean_voice_text_learned(&self, text: &str, chinese: bool) -> String {
        let cleaned = clean_voice_text(text, chinese);
        self.apply_voice_correction(&cleaned)
    }

    fn english_prefix_slot(bytes: &[u8]) -> Option<usize> {
        if bytes.is_empty() || bytes.len() > 3 {
            return None;
        }
        let mut value = 0usize;
        for &byte in bytes {
            if !(b'a'..=b'z').contains(&byte) {
                return None;
            }
            value = value * 26 + usize::from(byte - b'a');
        }
        let offset = match bytes.len() {
            1 => 0,
            2 => 26,
            3 => 26 + 26 * 26,
            _ => return None,
        };
        Some(offset + value)
    }

    fn english_legacy(&self, prefix_bytes: &[u8], limit: usize) -> Vec<String> {
        let meta = self.sections[ENGLISH_META];
        let data = self.sections[ENGLISH_DATA].data;
        let mut out = Vec::with_capacity(limit.min(meta.count as usize));
        for index in 0..meta.count as usize {
            if out.len() >= limit {
                break;
            }
            let base = index * ENGLISH_ENTRY_SIZE;
            let offset = match read_u32(meta.data, base) {
                Some(value) => value as usize,
                None => continue,
            };
            let length = match read_u16(meta.data, base + 4) {
                Some(value) => value as usize,
                None => continue,
            };
            let word = match data.get(offset..offset + length) {
                Some(value) => value,
                None => continue,
            };
            if ascii_prefix_match(word, prefix_bytes) {
                out.push(String::from_utf8_lossy(word).into_owned());
            }
        }
        out
    }

    /// Prefix suggestions ordered by dictionary frequency rank (best first).
    pub fn english(&self, prefix: &str, limit: i32) -> Vec<String> {
        if !self.valid || prefix.is_empty() || limit <= 0 {
            return Vec::new();
        }
        let prefix_bytes = prefix.as_bytes();
        let limit = limit as usize;
        if self.format_version < FORMAT_VERSION {
            return self.english_legacy(prefix_bytes, limit);
        }
        if prefix_bytes.iter().any(|byte| !(b'a'..=b'z').contains(byte)) {
            return Vec::new();
        }
        let table_prefix_len = prefix_bytes.len().min(3);
        let Some(slot) = Self::english_prefix_slot(&prefix_bytes[..table_prefix_len]) else {
            return Vec::new();
        };
        let table = self.sections[ENGLISH_PREFIX];
        let base = slot * ENGLISH_PREFIX_ENTRY_SIZE;
        let (Some(start), Some(end)) = (
            read_u32(table.data, base),
            read_u32(table.data, base + 4),
        ) else {
            return Vec::new();
        };
        let sorted = self.sections[ENGLISH_SORTED];
        let sorted_count = sorted.count as usize;
        let start = (start as usize).min(sorted_count);
        let end = (end as usize).min(sorted_count);
        let data = self.sections[ENGLISH_DATA].data;
        let mut hits: Vec<(u16, usize, usize)> = Vec::new();
        for index in start..end {
            let entry = index * ENGLISH_SORTED_ENTRY_SIZE;
            let (Some(offset), Some(length), Some(rank)) = (
                read_u32(sorted.data, entry),
                read_u16(sorted.data, entry + 4),
                read_u16(sorted.data, entry + 6),
            ) else {
                continue;
            };
            let offset = offset as usize;
            let length = length as usize;
            let Some(word) = data.get(offset..offset + length) else {
                continue;
            };
            if word.starts_with(prefix_bytes) {
                hits.push((rank, offset, length));
            }
        }
        hits.sort_unstable_by_key(|&(rank, _, _)| rank);
        hits.truncate(limit);
        hits.into_iter()
            .map(|(_, offset, length)| {
                String::from_utf8_lossy(&data[offset..offset + length]).into_owned()
            })
            .collect()
    }
}

fn section_matches(section: Section<'_>, entry_size: usize) -> bool {
    match (section.count as usize).checked_mul(entry_size) {
        Some(expected) => section.data.len() == expected,
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    fn load_core() -> (Vec<u8>, Core<'static>) {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../app/src/main/assets/conime_core.bin");
        let data = fs::read(&path).expect("read conime_core.bin");
        let leaked: &'static [u8] = Box::leak(data.clone().into_boxed_slice());
        let core = Core::new(leaked).expect("valid core data");
        (data, core)
    }

    #[test]
    fn rejects_corrupt_assets() {
        assert!(Core::new(&[]).is_none());
        assert!(Core::new(b"not a dictionary").is_none());
        let (mut data, _) = load_core();
        data[0] ^= 0xFF;
        assert!(Core::new(&data).is_none());
    }

    #[test]
    fn candidates_and_prefix() {
        let (_data, core) = load_core();
        let prefix: Vec<u16> = "ㄅㄧˋ".encode_utf16().collect();
        assert!(core.is_prefix(&prefix));
        let candidates = core.candidates(&prefix, false);
        assert!(!candidates.is_empty());
        assert!(candidates.contains(&('比' as u32)));
        let simplified = core.candidates(&prefix, false);
        let traditional = core.candidates(&prefix, true);
        assert!(!simplified.is_empty());
        assert!(!traditional.is_empty());
        assert!(!core.is_prefix(&"ㄅㄅ".encode_utf16().collect::<Vec<_>>()));
    }

    #[test]
    fn learning_changes_first_candidate() {
        let (_data, mut core) = load_core();
        let prefix: Vec<u16> = "ㄅㄧˋ".encode_utf16().collect();
        let before = core.candidates(&prefix, false);
        let chosen = before[before.len() - 1];
        core.learn(&prefix, chosen);
        let after = core.candidates(&prefix, false);
        assert_eq!(after[0], chosen);
        core.set_learning_enabled(false);
        assert_eq!(core.candidates(&prefix, false), before);
        core.clear_learned();
    }

    #[test]
    fn conversion_handles_supplementary_planes() {
        let (data, core) = load_core();
        let _ = data;
        let text: Vec<u16> = "後來麵乾幹發髮𨭆abc123".encode_utf16().collect();
        let converted = core.to_output(&text, 2).expect("changed");
        let result = String::from_utf16(&converted).unwrap();
        assert_eq!(result, "后来面干干发发𬭶abc123");
        assert!(core.to_output(&text, 9).is_none());
    }

    fn legacy_english(core: &Core<'_>, prefix: &str, limit: usize) -> Vec<String> {
        if prefix.is_empty() {
            return Vec::new();
        }
        let prefix_bytes = prefix.as_bytes();
        let meta = core.sections[ENGLISH_META];
        let data = core.sections[ENGLISH_DATA].data;
        let mut out = Vec::new();
        for index in 0..meta.count as usize {
            if out.len() >= limit {
                break;
            }
            let base = index * ENGLISH_ENTRY_SIZE;
            let Some(offset) = read_u32(meta.data, base) else {
                continue;
            };
            let Some(length) = read_u16(meta.data, base + 4) else {
                continue;
            };
            let Some(word) = data.get(offset as usize..(offset + u32::from(length)) as usize)
            else {
                continue;
            };
            if ascii_prefix_match(word, prefix_bytes) {
                out.push(String::from_utf8_lossy(word).into_owned());
            }
        }
        out
    }

    fn legacy_is_prefix(core: &Core<'_>, prefix: &[u16]) -> bool {
        let syllables = core.sections[SYLLABLES];
        let key_data = core.key_data();
        for index in 0..syllables.count as usize {
            let base = index * SYLLABLE_ENTRY_SIZE;
            let key_off = read_u32(syllables.data, base).unwrap_or(0) as usize;
            let key_len = read_u16(syllables.data, base + 4).unwrap_or(0) as usize;
            if key_len < prefix.len() {
                continue;
            }
            if prefix_match(key_data, key_off, prefix, prefix.len()) {
                return true;
            }
        }
        false
    }

    #[test]
    fn english_prefix_matches_legacy_scan() {
        let (_data, core) = load_core();
        for (prefix, limit) in [
            ("a", 20),
            ("hel", 5),
            ("home", 20),
            ("apple", 3),
            ("z", 20),
            ("zzz", 20),
            ("qwerty", 20),
            ("A", 20),
            ("a1", 20),
            ("", 20),
        ] {
            let expected = legacy_english(&core, prefix, limit);
            let actual = core.english(prefix, limit as i32);
            assert_eq!(actual, expected, "prefix={prefix:?} limit={limit}");
            assert!(actual.len() <= limit);
            assert!(actual.iter().all(|word| word.starts_with(prefix)));
        }
        assert!(core.english("hel", 0).is_empty());
        assert!(core.english("hel", -1).is_empty());
    }

    #[test]
    fn is_prefix_binary_search_matches_legacy_scan() {
        let (_data, core) = load_core();
        let syllables = core.sections[SYLLABLES];
        let key_data = core.key_data();
        for index in 0..syllables.count as usize {
            let base = index * SYLLABLE_ENTRY_SIZE;
            let key_off = read_u32(syllables.data, base).unwrap_or(0) as usize;
            let key_len = read_u16(syllables.data, base + 4).unwrap_or(0) as usize;
            if key_len == 0 || key_len > 8 {
                continue;
            }
            let full: Vec<u16> = (0..key_len)
                .map(|offset| read_u16_unchecked(key_data, key_off + offset))
                .collect();
            for len in 1..=full.len() {
                let prefix = &full[..len];
                assert_eq!(
                    core.is_prefix(prefix),
                    legacy_is_prefix(&core, prefix),
                    "prefix={prefix:?}"
                );
            }
        }
        let missing: Vec<u16> = "ㄅㄅ".encode_utf16().collect();
        assert_eq!(core.is_prefix(&missing), legacy_is_prefix(&core, &missing));
        assert!(!core.is_prefix(&[]));
    }

    #[test]
    fn syllable_index_matches_legacy_prefix_scan() {
        let (_data, core) = load_core();
        let syllables = core.sections[SYLLABLES];
        let key_data = core.key_data();
        let order = core.syllable_order();
        assert_eq!(order.len(), syllables.count as usize);
        for index in 0..syllables.count as usize {
            let base = index * SYLLABLE_ENTRY_SIZE;
            let key_off = read_u32(syllables.data, base).unwrap_or(0) as usize;
            let key_len = read_u16(syllables.data, base + 4).unwrap_or(0) as usize;
            if key_len == 0 || key_len > 8 {
                continue;
            }
            let full: Vec<u16> = (0..key_len)
                .map(|offset| read_u16_unchecked(key_data, key_off + offset))
                .collect();
            for len in 1..=full.len() {
                let prefix = &full[..len];
                let start = core.syllable_lower_bound(order, prefix);
                let mut legacy = 0usize;
                for other in 0..syllables.count as usize {
                    let other_base = other * SYLLABLE_ENTRY_SIZE;
                    let other_off = read_u32(syllables.data, other_base).unwrap_or(0) as usize;
                    let other_len = read_u16(syllables.data, other_base + 4).unwrap_or(0) as usize;
                    if other_len >= prefix.len()
                        && prefix_match(key_data, other_off, prefix, prefix.len())
                    {
                        legacy += 1;
                    }
                }
                let mut indexed = 0usize;
                for &entry in &order[start..] {
                    let other_base = entry as usize * SYLLABLE_ENTRY_SIZE;
                    let other_off = read_u32(syllables.data, other_base).unwrap_or(0) as usize;
                    let other_len = read_u16(syllables.data, other_base + 4).unwrap_or(0) as usize;
                    if other_len < prefix.len()
                        || !prefix_match(key_data, other_off, prefix, prefix.len())
                    {
                        break;
                    }
                    indexed += 1;
                }
                assert_eq!(indexed, legacy, "prefix={prefix:?}");
            }
        }
    }

    #[test]
    fn repeated_queries_reuse_marker_generation() {
        let (_data, core) = load_core();
        let prefixes: [&str; 4] = ["ㄅ", "ㄅㄧˋ", "ㄓㄨㄥ", "ㄕˇ"];
        for _ in 0..3 {
            for prefix in prefixes {
                let units: Vec<u16> = prefix.encode_utf16().collect();
                let first = core.candidates(&units, false);
                let second = core.candidates(&units, false);
                assert_eq!(first, second, "prefix={prefix}");
                assert_eq!(
                    first.len(),
                    first.iter().copied().collect::<std::collections::HashSet<_>>().len(),
                    "duplicate candidate for prefix={prefix}"
                );
            }
        }
    }

    #[test]
    fn reverse_zhuyin_index_handles_polyphones_without_tones() {
        let (_data, core) = load_core();
        let xing = core.lookup_zhuyin_no_tone('行');
        assert!(xing.len() >= 2, "expected multiple readings for 行: {xing:?}");
        assert!(xing.iter().any(|value| value == "ㄒㄧㄥ"));
        assert!(xing.iter().any(|value| value == "ㄏㄤ"));
        for reading in &xing {
            assert!(!reading.chars().any(|c| matches!(c, 'ˊ' | 'ˇ' | 'ˋ' | '˙')));
        }
        let chang = core.lookup_zhuyin_no_tone('长');
        assert!(chang.len() >= 2, "expected multiple readings for 长: {chang:?}");
        assert!(core.lookup_zhuyin_no_tone('音').iter().any(|value| value == "ㄧㄣ"));
        assert!(core.lookup_zhuyin_no_tone('😀').is_empty());
    }

    #[test]
    fn core_voice_pipeline_learns_corrects_saves_and_clears() {
        let (_data, mut core) = load_core();
        let dir = std::env::temp_dir().join(format!(
            "conime_core_voice_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|value| value.as_nanos())
                .unwrap_or(0)
        ));
        let path = dir.join("user_hotwords.bin");
        assert!(!core.load_voice_learner(&path));
        core.on_voice_committed("打开红梦输入法");
        for _ in 0..5 {
            core.on_backspace();
        }
        core.on_manual_commit("鸿蒙输入法");
        core.flush_voice_learner();
        assert!(core.save_voice_learner());
        assert_eq!(core.clean_voice_segment_learned("打开红梦输入法", true, false), "打开鸿蒙输入法");

        let (_data2, mut restored) = load_core();
        assert!(restored.load_voice_learner(&path));
        assert_eq!(restored.apply_voice_correction("打开红梦输入法"), "打开鸿蒙输入法");
        assert!(restored.clear_voice_learner());
        assert!(!path.exists());
        assert_eq!(restored.apply_voice_correction("打开红梦输入法"), "打开红梦输入法");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
