//! Suffix-prefix overlap deduplication shared by the Android and Windows
//! streaming voice pipelines.
//!
//! Forced cuts replay the last few frames of audio at the start of the next
//! segment, so the previous segment's tail and the current segment's head can
//! contain the same text. `longest_overlap` finds the longest suffix of `prev`
//! equal to a prefix of `next`; `merge_slices` concatenates `prev` with the
//! non-overlapping suffix of `next`.
//!
//! The executable logic mirrors `crate::verified::overlap_merge` and never
//! slices out of bounds: the overlap length is always bounded by both input
//! lengths.

/// Longest `k` (`0 <= k <= min(prev.len(), next.len())`) such that
/// `prev[prev.len() - k..] == next[..k]`.
pub fn longest_overlap<T: PartialEq>(prev: &[T], next: &[T]) -> usize {
    let max = prev.len().min(next.len());
    let mut k = max;
    while k > 0 {
        if prev[prev.len() - k..] == next[..k] {
            return k;
        }
        k -= 1;
    }
    0
}

/// Concatenate `prev` with the suffix of `next` that does not repeat the
/// overlapping prefix. The output length is always between
/// `max(prev.len(), next.len())` and `prev.len() + next.len()`.
pub fn merge_slices<T: Clone + PartialEq>(prev: &[T], next: &[T]) -> Vec<T> {
    let k = longest_overlap(prev, next);
    let mut out = Vec::with_capacity(prev.len() + next.len() - k);
    out.extend_from_slice(prev);
    out.extend_from_slice(&next[k..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_longest_suffix_prefix_overlap() {
        let prev: Vec<u8> = b"abcabc".to_vec();
        let next: Vec<u8> = b"abcxyz".to_vec();
        assert_eq!(longest_overlap(&prev, &next), 3);
        assert_eq!(longest_overlap(b"hello" as &[u8], b"world"), 0);
        assert_eq!(longest_overlap(b"aaaa" as &[u8], b"aa"), 2);
        assert_eq!(longest_overlap(b"" as &[u8], b"abc"), 0);
        assert_eq!(longest_overlap(b"abc" as &[u8], b""), 0);
    }

    #[test]
    fn merge_preserves_length_bounds() {
        let cases: &[(&str, &str)] = &[
            ("今天天气真不错", "不错，我们出去走走"),
            ("", "你好"),
            ("你好", ""),
            ("", ""),
            ("不错", "不错"),
            ("一二三", "三四五"),
            ("abcdef", "defghi"),
        ];
        for &(prev, next) in cases {
            let out = merge_slices(prev.as_bytes(), next.as_bytes());
            assert!(out.len() >= prev.len().max(next.len()));
            assert!(out.len() <= prev.len() + next.len());
            assert_eq!(longest_overlap(prev.as_bytes(), next.as_bytes()), {
                let mut k = prev.len().min(next.len());
                while k > 0 && prev.as_bytes()[prev.len() - k..] != next.as_bytes()[..k] {
                    k -= 1;
                }
                k
            });
        }
        assert_eq!(merge_slices(b"abcabc", b"abcxyz"), b"abcabcxyz");
        assert_eq!(merge_slices(b"hello", b"world"), b"helloworld");
    }
}
