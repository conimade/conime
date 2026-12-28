//! User selection frequency weight update and re-ranking priority helpers.
//!
//! Mirrors `crate::verified::learning_rank`. Weight increments use saturating
//! arithmetic plus the shared `MAX_WEIGHT` cap so a heavily used entry can
//! never wrap around `u32` back to zero and fall to the end of the ranking.

/// Upper bound for learned entry weights.
pub const MAX_WEIGHT: u32 = 1000;

/// Increase one learned entry's weight by `delta` without ever decreasing it
/// or wrapping around on overflow.
pub fn bump_weight(weight: u32, delta: u32) -> u32 {
    if weight >= MAX_WEIGHT {
        weight
    } else {
        weight.saturating_add(delta).min(MAX_WEIGHT)
    }
}

/// Re-ranking priority tuple used by capacity eviction: larger weight wins,
/// ties broken by the newer `last_seq`.
pub fn priority_key(weight: u32, last_seq: u64) -> (u32, u64) {
    (weight, last_seq)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bump_weight_is_monotonic_and_saturating() {
        assert_eq!(bump_weight(0, 0), 0);
        assert_eq!(bump_weight(0, 1), 1);
        assert_eq!(bump_weight(2, 2), 4);
        assert_eq!(bump_weight(999, 1), 1000);
        assert_eq!(bump_weight(999, u32::MAX), 1000);
        assert_eq!(bump_weight(1000, 5), 1000);
        assert_eq!(bump_weight(u32::MAX, u32::MAX), u32::MAX);
        for &weight in &[0u32, 1, 7, 998, 999, 1000, 1001, u32::MAX] {
            for &delta in &[0u32, 1, 2, 500, u32::MAX] {
                let next = bump_weight(weight, delta);
                assert!(next >= weight, "weight={weight} delta={delta} next={next}");
            }
        }
    }

    #[test]
    fn priority_key_orders_by_weight_then_recency() {
        assert!(priority_key(5, 1) > priority_key(4, 99));
        assert!(priority_key(5, 2) > priority_key(5, 1));
    }
}
