//! Verus-verified model of `settings.ini` key/value parsing and settings
//! value clamping (`crate::settings_norm` and the `clamp_*` helpers in
//! `crate::lib`).
//!
//! Properties proved for arbitrary input:
//! 1. `clamp_range` returns a value inside `min..=max` whenever `min <= max`,
//!    and is idempotent (clamping twice equals clamping once).
//! 2. `parse_line_model` never panics or indexes out of bounds on truncated or
//!    garbled byte lines: it yields `Skipped`, `Invalid`, or an `Entry` whose
//!    key contains at least one non-space byte before the first `=`.
//! 3. `normalize_settings` maps any raw settings (including out-of-range
//!    integers, unknown script/hotkey codes and negative sizes) into a struct
//!    that satisfies every UI/TSF range invariant: candidate font size
//!    `14..=30`, badge coordinate `1..=8`, animation durations and parabola
//!    heights in range with `min <= max`, scale percent `100..=400`, typing
//!    speed influence `0..=100`, script mode and voice hotkey whitelisted, and
//!    badge color masked to 24 bits.

use vstd::prelude::*;

verus! {

pub const MIN_CANDIDATE_FONT_SIZE: i32 = 14;
pub const MAX_CANDIDATE_FONT_SIZE: i32 = 30;
pub const MIN_BADGE_INDEX: i32 = 1;
pub const MAX_BADGE_INDEX: i32 = 8;
pub const MAX_FILL_DURATION_MS: i32 = 2000;
pub const MAX_COMMIT_DELAY_MS: i32 = 2000;
pub const MAX_SCALE_DURATION_MS: i32 = 1000;
pub const MIN_SCALE_PERCENT: i32 = 100;
pub const MAX_SCALE_PERCENT: i32 = 400;
pub const MAX_PARABOLA_HEIGHT: i32 = 800;
pub const MIN_FLIGHT_DURATION_MS: i32 = 100;
pub const MAX_FLIGHT_DURATION_MS: i32 = 2000;
pub const MAX_TYPING_SPEED_INFLUENCE: i32 = 100;
pub const BADGE_COLOR_MASK: u32 = 0x00FF_FFFF;
pub const VOICE_HOTKEY_RMENU: u32 = 0xA5;
pub const VOICE_HOTKEY_RCONTROL: u32 = 0xA3;
pub const VOICE_HOTKEY_F2: u32 = 0x71;
pub const VOICE_HOTKEY_F3: u32 = 0x72;
pub const DEFAULT_VOICE_HOTKEY_VK: u32 = VOICE_HOTKEY_RMENU;

/// Spec clamp mirroring `crate::settings_norm::clamp_range`.
pub open spec fn clamp_range_spec(value: i32, min: i32, max: i32) -> i32 {
    if value < min {
        min
    } else if value > max {
        max
    } else {
        value
    }
}

/// Executable clamp. Any `min <= max` input keeps the result in `min..=max`.
pub fn clamp_range(value: i32, min: i32, max: i32) -> (result: i32)
    requires
        min <= max,
    ensures
        result == clamp_range_spec(value, min, max),
        min <= result,
        result <= max,
{
    if value < min {
        min
    } else if value > max {
        max
    } else {
        value
    }
}

pub proof fn lemma_clamp_range_bounds(value: i32, min: i32, max: i32)
    requires
        min <= max,
    ensures
        min <= clamp_range_spec(value, min, max),
        clamp_range_spec(value, min, max) <= max,
{
}

pub proof fn lemma_clamp_range_idempotent(value: i32, min: i32, max: i32)
    requires
        min <= max,
    ensures
        clamp_range_spec(clamp_range_spec(value, min, max), min, max)
            == clamp_range_spec(value, min, max),
{
}

pub proof fn lemma_clamp_range_preserves_in_range(value: i32, min: i32, max: i32)
    requires
        min <= max,
        min <= value,
        value <= max,
    ensures
        clamp_range_spec(value, min, max) == value,
{
}

// ---- Line parsing model -------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Structural)]
pub enum ParsedLine {
    /// Blank line or `#` / `;` comment.
    Skipped,
    /// No `=` separator, or the key before `=` is blank.
    Invalid,
    /// Valid key/value pair; `eq_index` is the byte offset of the first `=`
    /// and the key before it contains at least one non-space byte.
    Entry { eq_index: usize },
}

pub open spec fn is_space_byte(byte: u8) -> bool {
    byte == b' ' || byte == b'\t' || byte == b'\r'
}

pub open spec fn has_nonspace(bytes: Seq<u8>, start: nat, end: nat) -> bool
    decreases end - start,
{
    if start >= end {
        false
    } else if !is_space_byte(bytes[start as int]) {
        true
    } else {
        has_nonspace(bytes, (start + 1) as nat, end)
    }
}

pub open spec fn find_eq(bytes: Seq<u8>, start: nat) -> Option<nat>
    decreases bytes.len() - start,
{
    if start >= bytes.len() {
        None
    } else if bytes[start as int] == b'=' {
        Some(start)
    } else {
        find_eq(bytes, (start + 1) as nat)
    }
}

pub open spec fn parse_line_spec(bytes: Seq<u8>) -> ParsedLine {
    if bytes.len() == 0 {
        ParsedLine::Skipped
    } else if bytes[0] == b'#' || bytes[0] == b';' {
        ParsedLine::Skipped
    } else {
        match find_eq(bytes, 0) {
            None => ParsedLine::Invalid,
            Some(eq) => {
                if has_nonspace(bytes, 0, eq) {
                    ParsedLine::Entry { eq_index: eq as usize }
                } else {
                    ParsedLine::Invalid
                }
            }
        }
    }
}

pub proof fn lemma_find_eq_step(bytes: Seq<u8>, start: nat)
    requires
        start < bytes.len(),
        bytes[start as int] != b'=',
    ensures
        find_eq(bytes, start) == find_eq(bytes, (start + 1) as nat),
{
}

/// Executable byte-line parser model. Every byte read is guarded by a bound
/// check, so truncated or garbled input can never panic.
pub fn parse_line_model(bytes: &[u8]) -> (result: ParsedLine)
    ensures
        result == parse_line_spec(bytes@),
        match result {
            ParsedLine::Entry { eq_index } => {
                eq_index < bytes@.len() && has_nonspace(bytes@, 0, eq_index as nat)
            },
            _ => true,
        },
{
    if bytes.len() == 0 {
        proof {
            assert(bytes@.len() == 0);
            assert(parse_line_spec(bytes@) == ParsedLine::Skipped);
        }
        return ParsedLine::Skipped;
    }
    if bytes[0] == b'#' || bytes[0] == b';' {
        proof {
            assert(bytes@[0] == b'#' || bytes@[0] == b';');
            assert(parse_line_spec(bytes@) == ParsedLine::Skipped);
        }
        return ParsedLine::Skipped;
    }
    let mut index: usize = 0;
    while index < bytes.len() && bytes[index] != b'='
        invariant
            index <= bytes.len(),
            forall|k: nat| k < index ==> bytes@[k as int] != b'=',
            find_eq(bytes@, 0) == find_eq(bytes@, index as nat),
        decreases bytes.len() - index,
    {
        proof {
            lemma_find_eq_step(bytes@, index as nat);
        }
        index = index + 1;
    }
    if index >= bytes.len() {
        proof {
            assert(find_eq(bytes@, 0) == None);
            assert(parse_line_spec(bytes@) == ParsedLine::Invalid);
        }
        return ParsedLine::Invalid;
    }
    proof {
        assert(bytes@[index as int] == b'=');
        assert(find_eq(bytes@, 0) == Some(index as nat));
    }
    let mut cursor: usize = 0;
    while cursor < index
        && (bytes[cursor] == b' ' || bytes[cursor] == b'\t' || bytes[cursor] == b'\r')
        invariant
            cursor <= index,
            index < bytes.len(),
            forall|k: nat| k < cursor ==> is_space_byte(bytes@[k as int]),
        decreases index - cursor,
    {
        cursor = cursor + 1;
    }
    if cursor < index {
        proof {
            assert(!is_space_byte(bytes@[cursor as int]));
            // One non-space byte before `=` witnesses `has_nonspace`.
            assert(has_nonspace(bytes@, 0, index as nat)) by {
                lemma_has_nonspace_witness(bytes@, 0, index as nat, cursor as nat);
            }
            assert(parse_line_spec(bytes@) == ParsedLine::Entry {
                eq_index: index,
            });
        }
        return ParsedLine::Entry { eq_index: index };
    }
    proof {
        assert(has_nonspace(bytes@, 0, index as nat) == false) by {
            lemma_no_nonspace(bytes@, 0, index as nat);
        }
        assert(parse_line_spec(bytes@) == ParsedLine::Invalid);
    }
    ParsedLine::Invalid
}

pub proof fn lemma_has_nonspace_witness(bytes: Seq<u8>, start: nat, end: nat, witness: nat)
    requires
        start <= witness < end,
        !is_space_byte(bytes[witness as int]),
        forall|k: nat| start <= k < witness ==> is_space_byte(bytes[k as int]),
    ensures
        has_nonspace(bytes, start, end),
    decreases witness - start,
{
    if start < witness {
        lemma_has_nonspace_witness(bytes, (start + 1) as nat, end, witness);
    }
}

pub proof fn lemma_no_nonspace(bytes: Seq<u8>, start: nat, end: nat)
    requires
        forall|k: nat| start <= k < end ==> is_space_byte(bytes[k as int]),
        start <= end,
    ensures
        !has_nonspace(bytes, start, end),
    decreases end - start,
{
    if start < end {
        lemma_no_nonspace(bytes, (start + 1) as nat, end);
    }
}

// ---- Normalized settings invariant --------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Structural)]
pub struct RawSettings {
    pub script_code: u8,
    pub candidate_font_size: i32,
    pub badge_index: i32,
    pub fill_duration_ms: i32,
    pub commit_delay_ms: i32,
    pub scale_duration_ms: i32,
    pub scale_percent: i32,
    pub parabola_min_height: i32,
    pub parabola_max_height: i32,
    pub flight_base_duration_ms: i32,
    pub typing_speed_influence: i32,
    pub voice_hotkey_vk: u32,
    pub badge_color: u32,
}

pub open spec fn script_code_valid(code: u8) -> bool {
    code == 0u8 || code == 1u8 || code == 2u8 || code == 3u8
}

pub open spec fn hotkey_vk_valid(vk: u32) -> bool {
    vk == VOICE_HOTKEY_RMENU || vk == VOICE_HOTKEY_RCONTROL || vk == VOICE_HOTKEY_F2
        || vk == VOICE_HOTKEY_F3
}

pub open spec fn in_range(value: i32, min: i32, max: i32) -> bool {
    min <= value && value <= max
}

/// Every UI/TSF legal value-range invariant required of loaded settings.
pub open spec fn settings_invariant(settings: RawSettings) -> bool {
    &&& script_code_valid(settings.script_code)
    &&& in_range(
        settings.candidate_font_size,
        MIN_CANDIDATE_FONT_SIZE,
        MAX_CANDIDATE_FONT_SIZE,
    )
    &&& in_range(settings.badge_index, MIN_BADGE_INDEX, MAX_BADGE_INDEX)
    &&& in_range(settings.fill_duration_ms, 0, MAX_FILL_DURATION_MS)
    &&& in_range(settings.commit_delay_ms, 0, MAX_COMMIT_DELAY_MS)
    &&& in_range(settings.scale_duration_ms, 0, MAX_SCALE_DURATION_MS)
    &&& in_range(settings.scale_percent, MIN_SCALE_PERCENT, MAX_SCALE_PERCENT)
    &&& in_range(settings.parabola_min_height, 0, MAX_PARABOLA_HEIGHT)
    &&& in_range(settings.parabola_max_height, 0, MAX_PARABOLA_HEIGHT)
    &&& settings.parabola_min_height <= settings.parabola_max_height
    &&& in_range(
        settings.flight_base_duration_ms,
        MIN_FLIGHT_DURATION_MS,
        MAX_FLIGHT_DURATION_MS,
    )
    &&& in_range(
        settings.typing_speed_influence,
        0,
        MAX_TYPING_SPEED_INFLUENCE,
    )
    &&& hotkey_vk_valid(settings.voice_hotkey_vk)
    &&& (settings.badge_color & BADGE_COLOR_MASK) == settings.badge_color
}

/// Spec normalization of arbitrary raw settings into the legal domain.
pub open spec fn normalize_settings_spec(raw: RawSettings) -> RawSettings {
    let pmin = clamp_range_spec(raw.parabola_min_height, 0, MAX_PARABOLA_HEIGHT);
    let pmax = clamp_range_spec(raw.parabola_max_height, 0, MAX_PARABOLA_HEIGHT);
    let (min_height, max_height) = if pmin <= pmax {
        (pmin, pmax)
    } else {
        (pmax, pmin)
    };
    RawSettings {
        script_code: if raw.script_code <= 3u8 { raw.script_code } else { 0u8 },
        candidate_font_size: clamp_range_spec(
            raw.candidate_font_size,
            MIN_CANDIDATE_FONT_SIZE,
            MAX_CANDIDATE_FONT_SIZE,
        ),
        badge_index: clamp_range_spec(raw.badge_index, MIN_BADGE_INDEX, MAX_BADGE_INDEX),
        fill_duration_ms: clamp_range_spec(raw.fill_duration_ms, 0, MAX_FILL_DURATION_MS),
        commit_delay_ms: clamp_range_spec(raw.commit_delay_ms, 0, MAX_COMMIT_DELAY_MS),
        scale_duration_ms: clamp_range_spec(raw.scale_duration_ms, 0, MAX_SCALE_DURATION_MS),
        scale_percent: clamp_range_spec(raw.scale_percent, MIN_SCALE_PERCENT, MAX_SCALE_PERCENT),
        parabola_min_height: min_height,
        parabola_max_height: max_height,
        flight_base_duration_ms: clamp_range_spec(
            raw.flight_base_duration_ms,
            MIN_FLIGHT_DURATION_MS,
            MAX_FLIGHT_DURATION_MS,
        ),
        typing_speed_influence: clamp_range_spec(
            raw.typing_speed_influence,
            0,
            MAX_TYPING_SPEED_INFLUENCE,
        ),
        voice_hotkey_vk: if hotkey_vk_valid(raw.voice_hotkey_vk) {
            raw.voice_hotkey_vk
        } else {
            DEFAULT_VOICE_HOTKEY_VK
        },
        badge_color: raw.badge_color & BADGE_COLOR_MASK,
    }
}

pub proof fn lemma_badge_color_mask_idempotent(color: u32)
    ensures
        (color & BADGE_COLOR_MASK) & BADGE_COLOR_MASK == (color & BADGE_COLOR_MASK),
{
    assert(((color & BADGE_COLOR_MASK) & BADGE_COLOR_MASK) == (color & BADGE_COLOR_MASK))
        by (bit_vector);
}

/// Main invariant: normalizing any raw settings yields a struct that satisfies
/// every legal value-range invariant, no matter how truncated or garbled the
/// configuration file was.
pub proof fn lemma_normalize_preserves_invariants(raw: RawSettings)
    ensures
        settings_invariant(normalize_settings_spec(raw)),
{
    let out = normalize_settings_spec(raw);
    lemma_clamp_range_bounds(
        raw.candidate_font_size,
        MIN_CANDIDATE_FONT_SIZE,
        MAX_CANDIDATE_FONT_SIZE,
    );
    lemma_clamp_range_bounds(raw.badge_index, MIN_BADGE_INDEX, MAX_BADGE_INDEX);
    lemma_clamp_range_bounds(raw.fill_duration_ms, 0, MAX_FILL_DURATION_MS);
    lemma_clamp_range_bounds(raw.commit_delay_ms, 0, MAX_COMMIT_DELAY_MS);
    lemma_clamp_range_bounds(raw.scale_duration_ms, 0, MAX_SCALE_DURATION_MS);
    lemma_clamp_range_bounds(raw.scale_percent, MIN_SCALE_PERCENT, MAX_SCALE_PERCENT);
    lemma_clamp_range_bounds(raw.parabola_min_height, 0, MAX_PARABOLA_HEIGHT);
    lemma_clamp_range_bounds(raw.parabola_max_height, 0, MAX_PARABOLA_HEIGHT);
    lemma_clamp_range_bounds(
        raw.flight_base_duration_ms,
        MIN_FLIGHT_DURATION_MS,
        MAX_FLIGHT_DURATION_MS,
    );
    lemma_clamp_range_bounds(
        raw.typing_speed_influence,
        0,
        MAX_TYPING_SPEED_INFLUENCE,
    );
    lemma_badge_color_mask_idempotent(raw.badge_color);
    if raw.voice_hotkey_vk != VOICE_HOTKEY_RMENU && raw.voice_hotkey_vk != VOICE_HOTKEY_RCONTROL
        && raw.voice_hotkey_vk != VOICE_HOTKEY_F2 && raw.voice_hotkey_vk != VOICE_HOTKEY_F3
    {
        assert(hotkey_vk_valid(out.voice_hotkey_vk));
    }
}

/// Executable normalization matching `normalize_settings_spec`.
pub fn normalize_settings(raw: RawSettings) -> (result: RawSettings)
    ensures
        result == normalize_settings_spec(raw),
        settings_invariant(result),
{
    let candidate_font_size = clamp_range(
        raw.candidate_font_size,
        MIN_CANDIDATE_FONT_SIZE,
        MAX_CANDIDATE_FONT_SIZE,
    );
    let badge_index = clamp_range(raw.badge_index, MIN_BADGE_INDEX, MAX_BADGE_INDEX);
    let fill_duration_ms = clamp_range(raw.fill_duration_ms, 0, MAX_FILL_DURATION_MS);
    let commit_delay_ms = clamp_range(raw.commit_delay_ms, 0, MAX_COMMIT_DELAY_MS);
    let scale_duration_ms = clamp_range(raw.scale_duration_ms, 0, MAX_SCALE_DURATION_MS);
    let scale_percent = clamp_range(raw.scale_percent, MIN_SCALE_PERCENT, MAX_SCALE_PERCENT);
    let pmin = clamp_range(raw.parabola_min_height, 0, MAX_PARABOLA_HEIGHT);
    let pmax = clamp_range(raw.parabola_max_height, 0, MAX_PARABOLA_HEIGHT);
    let (parabola_min_height, parabola_max_height) = if pmin <= pmax {
        (pmin, pmax)
    } else {
        (pmax, pmin)
    };
    let flight_base_duration_ms = clamp_range(
        raw.flight_base_duration_ms,
        MIN_FLIGHT_DURATION_MS,
        MAX_FLIGHT_DURATION_MS,
    );
    let typing_speed_influence = clamp_range(
        raw.typing_speed_influence,
        0,
        MAX_TYPING_SPEED_INFLUENCE,
    );
    let voice_hotkey_vk = if raw.voice_hotkey_vk == VOICE_HOTKEY_RMENU
        || raw.voice_hotkey_vk == VOICE_HOTKEY_RCONTROL
        || raw.voice_hotkey_vk == VOICE_HOTKEY_F2
        || raw.voice_hotkey_vk == VOICE_HOTKEY_F3
    {
        raw.voice_hotkey_vk
    } else {
        DEFAULT_VOICE_HOTKEY_VK
    };
    let result = RawSettings {
        script_code: if raw.script_code <= 3u8 { raw.script_code } else { 0u8 },
        candidate_font_size,
        badge_index,
        fill_duration_ms,
        commit_delay_ms,
        scale_duration_ms,
        scale_percent,
        parabola_min_height,
        parabola_max_height,
        flight_base_duration_ms,
        typing_speed_influence,
        voice_hotkey_vk,
        badge_color: raw.badge_color & BADGE_COLOR_MASK,
    };
    proof {
        lemma_normalize_preserves_invariants(raw);
    }
    result
}

} // verus!
