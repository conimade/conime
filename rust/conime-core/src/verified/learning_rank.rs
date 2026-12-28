//! Verus-verified model of the learned-entry weight update and re-ranking
//! priority helpers (`crate::learning_rank`).
//!
//! Properties proved for every `weight`, `delta`:
//! 1. Monotonicity: `bump_weight(weight, delta) >= weight`.
//! 2. No wraparound: for `weight <= MAX_WEIGHT` the result stays in
//!    `0..=MAX_WEIGHT` and is `>= 1` whenever `weight > 0 || delta > 0`, so
//!    long-term use can never wrap a `u32` back to zero and drop a frequent
//!    entry to the end of the ranking.
//! 3. Cap: once `weight >= MAX_WEIGHT`, `bump_weight` returns `weight`.
//! 4. Priority order: `priority_key` compares weight first, then `last_seq`;
//!    a positive bump never lowers the key.

use vstd::prelude::*;

verus! {

pub const MAX_WEIGHT: u32 = 1000;

pub open spec fn bump_weight_spec(weight: u32, delta: u32) -> u32 {
    if weight >= MAX_WEIGHT {
        weight
    } else if (weight as nat) + (delta as nat) >= (MAX_WEIGHT as nat) {
        MAX_WEIGHT
    } else {
        ((weight as nat) + (delta as nat)) as u32
    }
}

pub open spec fn priority_key_spec(weight: u32, last_seq: u64) -> (u32, u64) {
    (weight, last_seq)
}

pub open spec fn priority_le(a: (u32, u64), b: (u32, u64)) -> bool {
    a.0 < b.0 || (a.0 == b.0 && a.1 <= b.1)
}

/// Property 1: a weight bump never decreases the weight.
pub proof fn lemma_bump_weight_monotonic(weight: u32, delta: u32)
    ensures
        bump_weight_spec(weight, delta) >= weight,
{
}

/// Property 3: at or above the cap the weight is unchanged.
pub proof fn lemma_bump_weight_capped(weight: u32, delta: u32)
    requires
        weight >= MAX_WEIGHT,
    ensures
        bump_weight_spec(weight, delta) == weight,
{
}

/// Property 2 (bounded + monotonic): weights at or below the cap stay in range.
pub proof fn lemma_bump_weight_bounded(weight: u32, delta: u32)
    requires
        weight <= MAX_WEIGHT,
    ensures
        bump_weight_spec(weight, delta) <= MAX_WEIGHT,
        bump_weight_spec(weight, delta) >= weight,
{
    lemma_bump_weight_monotonic(weight, delta);
}

/// Property 2 (no wraparound): a nonzero weight or a nonzero bump can never
/// land on zero, so a frequent entry cannot wrap around and fall to the end.
pub proof fn lemma_bump_weight_no_wrap(weight: u32, delta: u32)
    requires
        weight <= MAX_WEIGHT,
    ensures
        weight > 0 || delta > 0 ==> bump_weight_spec(weight, delta) >= 1,
        bump_weight_spec(weight, delta) <= MAX_WEIGHT,
{
    lemma_bump_weight_bounded(weight, delta);
}

/// Below the cap, a positive bump strictly increases the weight.
pub proof fn lemma_bump_weight_strict_increase(weight: u32, delta: u32)
    requires
        weight < MAX_WEIGHT,
        delta > 0,
    ensures
        bump_weight_spec(weight, delta) > weight,
{
    lemma_bump_weight_monotonic(weight, delta);
}

/// Executable weight bump matching `bump_weight_spec`.
pub fn bump_weight(weight: u32, delta: u32) -> (result: u32)
    ensures
        result == bump_weight_spec(weight, delta),
        result >= weight,
        weight <= MAX_WEIGHT ==> result <= MAX_WEIGHT,
        weight <= MAX_WEIGHT && (weight > 0 || delta > 0) ==> result >= 1,
{
    if weight >= MAX_WEIGHT {
        weight
    } else if delta >= MAX_WEIGHT - weight {
        proof {
            assert((weight as nat) + (delta as nat) >= (MAX_WEIGHT as nat));
        }
        MAX_WEIGHT
    } else {
        let result = weight + delta;
        proof {
            assert((weight as nat) + (delta as nat) < (MAX_WEIGHT as nat));
            assert(result as nat == (weight as nat) + (delta as nat));
            assert(result == bump_weight_spec(weight, delta));
        }
        result
    }
}

/// Executable priority key matching `priority_key_spec`.
pub fn priority_key(weight: u32, last_seq: u64) -> (result: (u32, u64))
    ensures
        result == priority_key_spec(weight, last_seq),
        result.0 == weight,
        result.1 == last_seq,
{
    (weight, last_seq)
}

/// Property 4: the priority key order is lexicographic (weight, last_seq).
pub proof fn lemma_priority_key_order(
    weight_a: u32,
    seq_a: u64,
    weight_b: u32,
    seq_b: u64,
)
    ensures
        priority_le(
            priority_key_spec(weight_a, seq_a),
            priority_key_spec(weight_b, seq_b),
        ) <==> (weight_a < weight_b || (weight_a == weight_b && seq_a <= seq_b)),
{
}

/// A weight bump never lowers the re-ranking priority key of an entry.
pub proof fn lemma_bumped_key_not_lower(weight: u32, delta: u32, last_seq: u64)
    ensures
        priority_le(
            priority_key_spec(weight, last_seq),
            priority_key_spec(bump_weight_spec(weight, delta), last_seq),
        ),
{
    lemma_bump_weight_monotonic(weight, delta);
}

} // verus!
