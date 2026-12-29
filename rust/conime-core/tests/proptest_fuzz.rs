//! Property-based fuzzing for the shared dictionary/voice core.
//!
//! 10,000 generated cases total:
//! - 6,000 CJK extension-area character strings through the voice text
//!   cleanup, forced-cut segmentation and overlap merge pipeline.
//! - 2,000 overlong Zhuyin inputs (> 256 units) through `trim_tones` and the
//!   prefix binary-search comparator.
//! - 2,000 random / corrupted `conime_core.bin` byte streams through header
//!   bounds checks and `Core::new` + query paths.
//!
//! Every property only asserts "no panic" plus simple output bounds; the test
//! fails if any generated input panics in safe code.

use conime_core::bin_bounds;
use conime_core::bopomofo_search::{compare_key_prefix, search_prefix_range};
use conime_core::{
    clean_voice_segment, clean_voice_text, merge_segment_overlap, trim_tones, Core,
};
use proptest::prelude::*;

fn cjk_char() -> impl Strategy<Value = char> {
    prop_oneof![
        (0x3400u32..=0x4DBF).prop_map(|cp| char::from_u32(cp).unwrap()),
        (0x4E00u32..=0x9FFF).prop_map(|cp| char::from_u32(cp).unwrap()),
        (0x20000u32..=0x2FA1F).prop_map(|cp| char::from_u32(cp).unwrap()),
        (0x30000u32..=0x3134F).prop_map(|cp| char::from_u32(cp).unwrap()),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 6_000, ..ProptestConfig::default() })]

    #[test]
    fn cjk_extension_voice_text_pipeline_never_panics(
        chars in prop::collection::vec(cjk_char(), 0..=64),
        tail_chars in prop::collection::vec(cjk_char(), 0..=32),
        chinese in any::<bool>(),
        forced in any::<bool>(),
    ) {
        let text: String = chars.into_iter().collect();
        let tail: String = tail_chars.into_iter().collect();
        let cleaned = clean_voice_text(&text, chinese);
        let segment = clean_voice_segment(&text, chinese, forced);
        let merged = merge_segment_overlap(&text, &tail);
        let units: Vec<u16> = text.encode_utf16().collect();
        let trimmed = trim_tones(&units);
        prop_assert!(trimmed.len() <= units.len());
        prop_assert!(cleaned.chars().count() <= text.chars().count() * 3 + 4);
        prop_assert!(
            merged.chars().count() <= text.chars().count() + tail.chars().count()
        );
        let _ = segment;
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 2_000, ..ProptestConfig::default() })]

    #[test]
    fn overlong_zhuyin_inputs_never_panic(
        units in prop::collection::vec(
            prop_oneof![0x3105u16..=0x3129, 0x02CAu16..=0x02D9],
            257..=600,
        ),
        prefix_units in prop::collection::vec(0x3105u16..=0x3129, 1..=300),
    ) {
        let trimmed = trim_tones(&units);
        prop_assert!(trimmed.len() <= units.len());
        let keys: Vec<Vec<u16>> = vec![units.clone(), prefix_units.clone(), trimmed.to_vec()];
        let (start, end) = search_prefix_range(keys.len(), |mid| {
            let key = &keys[mid];
            compare_key_prefix(key.len(), |i| key[i], &prefix_units)
        });
        prop_assert!(start <= end && end <= keys.len());
        let text = String::from_utf16_lossy(&units);
        let _ = clean_voice_text(&text, true);
        let _ = clean_voice_segment(&text, false, true);
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 2_000, ..ProptestConfig::default() })]

    #[test]
    fn corrupted_byte_streams_never_panic(
        data in prop::collection::vec(any::<u8>(), 0..=2048),
        magic in any::<u32>(),
        version in any::<u32>(),
        count in any::<u32>(),
        data_len in any::<u64>(),
    ) {
        let _ = bin_bounds::parse_header(data_len, magic, version, count);
        let mut bytes = data;
        // Seed a syntactically valid v2 header so corrupted section data is
        // also exercised by the real loader.
        if bytes.len() >= 16 {
            bytes[0..4].copy_from_slice(&0x4D49_4E43u32.to_le_bytes());
            bytes[4..8].copy_from_slice(&2u32.to_le_bytes());
            bytes[8..12].copy_from_slice(&15u32.to_le_bytes());
        }
        if let Some(core) = Core::new(&bytes) {
            let _ = core.all_candidates();
            let _ = core.candidates(&[0x3105], false);
            let _ = core.candidates(&[0x3105, 0x02CA], true);
            let _ = core.candidates(&[], true);
            let _ = core.is_prefix(&[0x3105]);
            let _ = core.to_output(&[0x4E00, 0xD83D, 0xDE00], 1);
            let _ = core.to_output(&[0x4E00], 2);
            let _ = core.english("abc", 10);
        }
    }
}
