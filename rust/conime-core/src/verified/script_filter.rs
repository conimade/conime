//! Verus-verified model of the four-mode Chinese script filter and output
//! conversion.
//!
//! Mirrors `crate::script_filter`. For every `ScriptMode`:
//! 1. Traditional-display modes only allow characters that are displayable in
//!    the traditional set, so no strictly simplified character can pass the
//!    filter.
//! 2. Simplified-display modes only allow characters that are displayable in
//!    the simplified set, so no strictly traditional character can pass the
//!    filter.
//! 3. Output conversion is a pure deterministic function of the mode, the
//!    conversion pair tables and the input text, and preserves length.

use vstd::prelude::*;

verus! {

#[derive(Clone, Copy, PartialEq, Eq, Structural)]
pub enum ScriptMode {
    Simplified,
    Traditional,
    TraditionalToSimplified,
    SimplifiedToTraditional,
}

#[derive(Clone, Copy, PartialEq, Eq, Structural)]
pub enum ConversionDirection {
    None,
    S2T,
    T2S,
}

#[derive(Clone, Copy, PartialEq, Eq, Structural)]
pub struct ScriptPair {
    pub key: u32,
    pub value: u32,
}

pub open spec fn display_traditional_spec(mode: ScriptMode) -> bool {
    match mode {
        ScriptMode::Simplified => false,
        ScriptMode::Traditional => true,
        ScriptMode::TraditionalToSimplified => true,
        ScriptMode::SimplifiedToTraditional => false,
    }
}

pub open spec fn output_traditional_spec(mode: ScriptMode) -> bool {
    match mode {
        ScriptMode::Simplified => false,
        ScriptMode::Traditional => true,
        ScriptMode::TraditionalToSimplified => false,
        ScriptMode::SimplifiedToTraditional => true,
    }
}

pub open spec fn conversion_direction_spec(mode: ScriptMode) -> ConversionDirection {
    match mode {
        ScriptMode::Simplified => ConversionDirection::None,
        ScriptMode::Traditional => ConversionDirection::None,
        ScriptMode::TraditionalToSimplified => ConversionDirection::T2S,
        ScriptMode::SimplifiedToTraditional => ConversionDirection::S2T,
    }
}

/// True only for characters that belong exclusively to the simplified set.
pub open spec fn strictly_simplified_spec(simplified: bool, traditional: bool) -> bool {
    simplified && !traditional
}

/// True only for characters that belong exclusively to the traditional set.
pub open spec fn strictly_traditional_spec(simplified: bool, traditional: bool) -> bool {
    traditional && !simplified
}

/// Candidate-set invariant of a script mode.
pub open spec fn is_allowed_spec(mode: ScriptMode, simplified: bool, traditional: bool) -> bool {
    if display_traditional_spec(mode) {
        traditional
    } else {
        simplified
    }
}

pub fn display_traditional(mode: ScriptMode) -> (result: bool)
    ensures
        result == display_traditional_spec(mode),
{
    match mode {
        ScriptMode::Simplified => false,
        ScriptMode::Traditional => true,
        ScriptMode::TraditionalToSimplified => true,
        ScriptMode::SimplifiedToTraditional => false,
    }
}

pub fn output_traditional(mode: ScriptMode) -> (result: bool)
    ensures
        result == output_traditional_spec(mode),
{
    match mode {
        ScriptMode::Simplified => false,
        ScriptMode::Traditional => true,
        ScriptMode::TraditionalToSimplified => false,
        ScriptMode::SimplifiedToTraditional => true,
    }
}

pub fn conversion_direction(mode: ScriptMode) -> (result: ConversionDirection)
    ensures
        result == conversion_direction_spec(mode),
{
    match mode {
        ScriptMode::Simplified => ConversionDirection::None,
        ScriptMode::Traditional => ConversionDirection::None,
        ScriptMode::TraditionalToSimplified => ConversionDirection::T2S,
        ScriptMode::SimplifiedToTraditional => ConversionDirection::S2T,
    }
}

pub fn is_allowed(
    mode: ScriptMode,
    simplified: bool,
    traditional: bool,
) -> (result: bool)
    ensures
        result == is_allowed_spec(mode, simplified, traditional),
        result && display_traditional_spec(mode) ==> !strictly_simplified_spec(
            simplified,
            traditional,
        ),
        result && !display_traditional_spec(mode) ==> !strictly_traditional_spec(
            simplified,
            traditional,
        ),
{
    let result = if display_traditional(mode) {
        traditional
    } else {
        simplified
    };
    proof {
        if result && display_traditional_spec(mode) {
            assert(!strictly_simplified_spec(simplified, traditional));
        }
        if result && !display_traditional_spec(mode) {
            assert(!strictly_traditional_spec(simplified, traditional));
        }
    }
    result
}

/// Explicit lemma form of property 1: traditional-display modes never accept
/// a strictly simplified character.
pub proof fn lemma_traditional_excludes_strictly_simplified(
    mode: ScriptMode,
    simplified: bool,
    traditional: bool,
)
    requires
        display_traditional_spec(mode),
        is_allowed_spec(mode, simplified, traditional),
    ensures
        !strictly_simplified_spec(simplified, traditional),
{
}

/// Explicit lemma form of property 2: simplified-display modes never accept
/// a strictly traditional character.
pub proof fn lemma_simplified_excludes_strictly_traditional(
    mode: ScriptMode,
    simplified: bool,
    traditional: bool,
)
    requires
        !display_traditional_spec(mode),
        is_allowed_spec(mode, simplified, traditional),
    ensures
        !strictly_traditional_spec(simplified, traditional),
{
}

/// Deterministic linear lookup of the first matching conversion pair.
pub open spec fn lookup_from(
    pairs: Seq<ScriptPair>,
    symbol: u32,
    index: nat,
) -> Option<u32>
    decreases pairs.len() - index,
{
    if index >= pairs.len() {
        None
    } else if pairs[index as int].key == symbol {
        Some(pairs[index as int].value)
    } else {
        lookup_from(pairs, symbol, (index + 1) as nat)
    }
}

pub open spec fn lookup_symbol(pairs: Seq<ScriptPair>, symbol: u32) -> Option<u32> {
    lookup_from(pairs, symbol, 0)
}

pub open spec fn convert_symbol(pairs: Seq<ScriptPair>, symbol: u32) -> u32 {
    match lookup_symbol(pairs, symbol) {
        Some(value) => value,
        None => symbol,
    }
}

pub open spec fn convert_prefix(
    pairs: Seq<ScriptPair>,
    text: Seq<u32>,
    count: nat,
) -> Seq<u32>
    decreases count,
{
    if count == 0 {
        Seq::empty()
    } else {
        convert_prefix(pairs, text, (count - 1) as nat).push(
            convert_symbol(pairs, text[(count - 1) as int]),
        )
    }
}

pub proof fn lemma_convert_prefix_len(
    pairs: Seq<ScriptPair>,
    text: Seq<u32>,
    count: nat,
)
    requires
        count <= text.len(),
    ensures
        convert_prefix(pairs, text, count).len() == count,
    decreases count,
{
    if count > 0 {
        lemma_convert_prefix_len(pairs, text, (count - 1) as nat);
    }
}

pub open spec fn has_mapping_prefix(
    pairs: Seq<ScriptPair>,
    text: Seq<u32>,
    count: nat,
) -> bool
    decreases count,
{
    if count == 0 {
        false
    } else {
        has_mapping_prefix(pairs, text, (count - 1) as nat) || match lookup_symbol(
            pairs,
            text[(count - 1) as int],
        ) {
            Some(_) => true,
            None => false,
        }
    }
}

pub open spec fn mode_pairs(
    mode: ScriptMode,
    s2t: Seq<ScriptPair>,
    t2s: Seq<ScriptPair>,
) -> Seq<ScriptPair> {
    match conversion_direction_spec(mode) {
        ConversionDirection::S2T => s2t,
        ConversionDirection::T2S => t2s,
        ConversionDirection::None => Seq::empty(),
    }
}

pub open spec fn to_output_spec(
    mode: ScriptMode,
    s2t: Seq<ScriptPair>,
    t2s: Seq<ScriptPair>,
    text: Seq<u32>,
) -> Option<Seq<u32>> {
    let pairs = mode_pairs(mode, s2t, t2s);
    if conversion_direction_spec(mode) == ConversionDirection::None || text.len() == 0
        || !has_mapping_prefix(pairs, text, text.len())
    {
        None
    } else {
        Some(convert_prefix(pairs, text, text.len()))
    }
}

fn find_pair(pairs: &Vec<ScriptPair>, symbol: u32) -> (result: Option<u32>)
    ensures
        result == lookup_symbol(pairs@, symbol),
{
    let mut index: usize = 0;
    while index < pairs.len()
        invariant
            0 <= index <= pairs.len(),
            lookup_symbol(pairs@, symbol) == lookup_from(pairs@, symbol, index as nat),
        decreases pairs.len() - index,
    {
        let current = pairs[index];
        proof {
            assert(pairs@[index as int] == current);
        }
        if current.key == symbol {
            proof {
                assert(lookup_symbol(pairs@, symbol) == Some(current.value));
            }
            return Some(current.value);
        }
        proof {
            assert(pairs@[index as int].key != symbol);
            assert(lookup_from(pairs@, symbol, index as nat) == lookup_from(
                pairs@,
                symbol,
                (index + 1) as nat,
            ));
        }
        index = index + 1;
    }
    proof {
        assert(lookup_from(pairs@, symbol, index as nat) == None);
    }
    None
}

/// Executable output conversion matching `to_output_spec`.
///
/// A `Some` result is returned only when the mode needs conversion and at
/// least one symbol was mapped; the output length always equals the input
/// length.
pub fn to_output(
    mode: ScriptMode,
    s2t: &Vec<ScriptPair>,
    t2s: &Vec<ScriptPair>,
    text: &Vec<u32>,
) -> (result: Option<Vec<u32>>)
    ensures
        match result {
            Some(out) => to_output_spec(mode, s2t@, t2s@, text@) == Some(out@)
                && out@.len() == text@.len(),
            None => to_output_spec(mode, s2t@, t2s@, text@) == None,
        },
{
    let direction = conversion_direction(mode);
    if direction == ConversionDirection::None || text.len() == 0 {
        proof {
            assert(to_output_spec(mode, s2t@, t2s@, text@) == None);
        }
        return None;
    }
    let pairs = if direction == ConversionDirection::S2T {
        s2t
    } else {
        t2s
    };
    proof {
        assert(mode_pairs(mode, s2t@, t2s@) == pairs@);
    }
    let mut out: Vec<u32> = Vec::with_capacity(text.len());
    let mut changed = false;
    let mut index: usize = 0;
    while index < text.len()
        invariant
            0 <= index <= text.len(),
            out@ == convert_prefix(pairs@, text@, index as nat),
            changed == has_mapping_prefix(pairs@, text@, index as nat),
            mode_pairs(mode, s2t@, t2s@) == pairs@,
            conversion_direction_spec(mode) != ConversionDirection::None,
        decreases text.len() - index,
    {
        let symbol = text[index];
        let mapped = find_pair(pairs, symbol);
        proof {
            assert(text@[index as int] == symbol);
            assert(convert_symbol(pairs@, symbol) == match mapped {
                Some(value) => value,
                None => symbol,
            });
        }
        match mapped {
            Some(value) => {
                out.push(value);
                changed = true;
            }
            None => {
                out.push(symbol);
            }
        }
        proof {
            assert(out@ == convert_prefix(pairs@, text@, (index + 1) as nat));
            assert(changed == has_mapping_prefix(pairs@, text@, (index + 1) as nat));
        }
        index = index + 1;
    }
    proof {
        assert(out@ == convert_prefix(pairs@, text@, text@.len()));
        lemma_convert_prefix_len(pairs@, text@, text@.len());
        assert(out@.len() == text@.len());
    }
    if changed {
        proof {
            assert(has_mapping_prefix(pairs@, text@, text@.len()));
            assert(to_output_spec(mode, s2t@, t2s@, text@) == Some(out@));
        }
        Some(out)
    } else {
        proof {
            assert(!has_mapping_prefix(pairs@, text@, text@.len()));
            assert(to_output_spec(mode, s2t@, t2s@, text@) == None);
        }
        None
    }
}

/// Property 3: output conversion is strictly deterministic for equal inputs.
pub proof fn lemma_to_output_deterministic(
    mode: ScriptMode,
    s2t: Seq<ScriptPair>,
    t2s: Seq<ScriptPair>,
    text: Seq<u32>,
    mode2: ScriptMode,
    s2t2: Seq<ScriptPair>,
    t2s2: Seq<ScriptPair>,
    text2: Seq<u32>,
)
    requires
        mode == mode2,
        s2t == s2t2,
        t2s == t2s2,
        text == text2,
    ensures
        to_output_spec(mode, s2t, t2s, text) == to_output_spec(
            mode2,
            s2t2,
            t2s2,
            text2,
        ),
{
}

} // verus!
