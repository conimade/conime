//! Binary-search helpers for the sorted Zhuyin (Bopomofo) prefix index.
//!
//! Production mirror of `verified::bopomofo_search`. The prefix table is
//! stored as UTF-16 keys in `key_data`; callers provide a small accessor so
//! this module stays free of binary-format details.
//!
//! A key is classified relative to the target prefix into three contiguous
//! groups for a sorted table:
//! - `Less`: the key sorts before every key starting with the prefix.
//! - `Match`: the key starts with the prefix (including exact equality).
//! - `Greater`: the key sorts after every key starting with the prefix.

/// Classification of a key against a target prefix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrefixCmp {
    Less,
    Match,
    Greater,
}

/// Compare a UTF-16 key with a target prefix.
///
/// `unit_at(index)` returns the UTF-16 code unit at `index` of the key.
pub fn compare_key_prefix<F>(key_len: usize, mut unit_at: F, prefix: &[u16]) -> PrefixCmp
where
    F: FnMut(usize) -> u16,
{
    let common = key_len.min(prefix.len());
    for (index, target) in prefix.iter().enumerate().take(common) {
        let unit = unit_at(index);
        if unit < *target {
            return PrefixCmp::Less;
        }
        if unit > *target {
            return PrefixCmp::Greater;
        }
    }
    if key_len >= prefix.len() {
        PrefixCmp::Match
    } else {
        PrefixCmp::Less
    }
}

/// Return the half-open interval `[start, end)` of entries whose keys start
/// with the target prefix.
///
/// `compare_at(index)` must classify entries of the sorted prefix table.
/// Both bounds are found with binary search, so the cost is
/// `O(log count)` regardless of how many entries match.
pub fn search_prefix_range<F>(count: usize, mut compare_at: F) -> (usize, usize)
where
    F: FnMut(usize) -> PrefixCmp,
{
    // Lower bound: first entry that is not `Less`.
    let mut low = 0usize;
    let mut high = count;
    while low < high {
        let mid = low + (high - low) / 2;
        match compare_at(mid) {
            PrefixCmp::Less => low = mid + 1,
            PrefixCmp::Match | PrefixCmp::Greater => high = mid,
        }
    }
    let start = low;

    // Upper bound: first entry after `start` that is `Greater`.
    let mut end = start;
    let mut upper = count;
    while end < upper {
        let mid = end + (upper - end) / 2;
        match compare_at(mid) {
            PrefixCmp::Match => end = mid + 1,
            PrefixCmp::Less | PrefixCmp::Greater => upper = mid,
        }
    }
    (start, end)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn from_keys(keys: &[&[u16]], prefix: &[u16]) -> (usize, usize) {
        search_prefix_range(keys.len(), |index| {
            let key = keys[index];
            compare_key_prefix(key.len(), |i| key[i], prefix)
        })
    }

    #[test]
    fn search_returns_exact_matching_interval() {
        let keys: Vec<&[u16]> = vec![
            &[0x3105],             // a
            &[0x3105, 0x3106],     // a b
            &[0x3105, 0x3109],     // a c
            &[0x3106],             // b
            &[0x3106, 0x3106],     // b b
            &[0x3109],             // c
        ];
        assert_eq!(from_keys(&keys, &[0x3105]), (0, 3));
        assert_eq!(from_keys(&keys, &[0x3105, 0x3106]), (1, 2));
        assert_eq!(from_keys(&keys, &[0x3106]), (3, 5));
        assert_eq!(from_keys(&keys, &[0x3107]), (5, 5));
        assert_eq!(from_keys(&keys, &[0x3105, 0x3106, 0x3106]), (2, 2));
        assert_eq!(from_keys(&keys, &[0x310A]), (6, 6));
    }

    #[test]
    fn search_handles_empty_and_duplicate_keys() {
        let empty: &[&[u16]] = &[];
        assert_eq!(from_keys(empty, &[0x3105]), (0, 0));

        let keys: Vec<&[u16]> = vec![
            &[0x3105],
            &[0x3105],
            &[0x3106],
        ];
        assert_eq!(from_keys(&keys, &[0x3105]), (0, 2));
        assert_eq!(from_keys(&keys, &[0x3106]), (2, 3));
        assert_eq!(from_keys(&keys, &[]), (0, 3));
    }

    #[test]
    fn comparison_classifies_less_match_greater() {
        assert_eq!(
            compare_key_prefix(1, |_| 0x3105, &[0x3106]),
            PrefixCmp::Less
        );
        assert_eq!(
            compare_key_prefix(1, |_| 0x3105, &[0x3105]),
            PrefixCmp::Match
        );
        assert_eq!(
            compare_key_prefix(2, |i| [0x3105, 0x3106][i], &[0x3105]),
            PrefixCmp::Match
        );
        assert_eq!(
            compare_key_prefix(1, |_| 0x3105, &[0x3105, 0x3106]),
            PrefixCmp::Less
        );
        assert_eq!(
            compare_key_prefix(2, |i| [0x3105, 0x3107][i], &[0x3105, 0x3106]),
            PrefixCmp::Greater
        );
        assert_eq!(compare_key_prefix(0, |_| 0, &[]), PrefixCmp::Match);
    }
}
