//! Verus-verified model of the sorted Zhuyin (Bopomofo) prefix search.
//!
//! Mirrors `crate::bopomofo_search`. For a sorted prefix array, the binary
//! searches terminate (both loops strictly shrink their `[low, high)` search
//! interval) and return the exact half-open interval `[start, end)` whose
//! entries start with the target prefix: every index inside the interval
//! matches, and every index outside it does not match.

use vstd::prelude::*;

verus! {

#[derive(PartialEq, Eq, Structural)]
pub enum PrefixCmp {
    Less,
    Match,
    Greater,
}

pub open spec fn cmp_rank(value: PrefixCmp) -> int {
    match value {
        PrefixCmp::Less => 0,
        PrefixCmp::Match => 1,
        PrefixCmp::Greater => 2,
    }
}

/// Classify `key` against `prefix` starting at UTF-16 unit `i`.
pub open spec fn compare_prefix_at(key: Seq<u16>, prefix: Seq<u16>, i: nat) -> PrefixCmp
    decreases (key.len() - i) + (prefix.len() - i),
{
    if i >= prefix.len() {
        PrefixCmp::Match
    } else if i >= key.len() {
        PrefixCmp::Less
    } else if key[i as int] < prefix[i as int] {
        PrefixCmp::Less
    } else if key[i as int] > prefix[i as int] {
        PrefixCmp::Greater
    } else {
        compare_prefix_at(key, prefix, (i + 1) as nat)
    }
}

pub open spec fn class_at(keys: Seq<Vec<u16>>, prefix: Seq<u16>, index: int) -> PrefixCmp {
    compare_prefix_at(keys[index]@, prefix, 0)
}

/// Sorted-prefix precondition expressed as monotone comparison classes:
/// `Less* Match* Greater*`.
pub open spec fn sorted_for_prefix(keys: Seq<Vec<u16>>, prefix: Seq<u16>) -> bool {
    forall|i: int, j: int|
        0 <= i < j < keys.len() ==> cmp_rank(class_at(keys, prefix, i)) <= cmp_rank(
            class_at(keys, prefix, j),
        )
}

pub proof fn lemma_sorted_implies_le(
    keys: Seq<Vec<u16>>,
    prefix: Seq<u16>,
    i: int,
    j: int,
)
    requires
        sorted_for_prefix(keys, prefix),
        0 <= i < j < keys.len(),
    ensures
        cmp_rank(class_at(keys, prefix, i)) <= cmp_rank(class_at(keys, prefix, j)),
{
    assert(sorted_for_prefix(keys, prefix));
}

pub proof fn lemma_rank_below_match(value: PrefixCmp)
    requires
        cmp_rank(value) < cmp_rank(PrefixCmp::Match),
    ensures
        value == PrefixCmp::Less,
{
}

pub proof fn lemma_rank_at_least_match(value: PrefixCmp)
    requires
        cmp_rank(value) >= cmp_rank(PrefixCmp::Match),
    ensures
        value == PrefixCmp::Match || value == PrefixCmp::Greater,
{
}

pub proof fn lemma_rank_equal_match(value: PrefixCmp)
    requires
        cmp_rank(value) >= cmp_rank(PrefixCmp::Match),
        cmp_rank(value) <= cmp_rank(PrefixCmp::Match),
    ensures
        value == PrefixCmp::Match,
{
}

pub proof fn lemma_rank_above_match(value: PrefixCmp)
    requires
        cmp_rank(value) > cmp_rank(PrefixCmp::Match),
    ensures
        value == PrefixCmp::Greater,
{
}

/// Executable comparison that matches `compare_prefix_at(..., 0)`.
pub fn compare_prefix(key: &Vec<u16>, prefix: &Vec<u16>) -> (result: PrefixCmp)
    ensures
        result == compare_prefix_at(key@, prefix@, 0),
{
    let n = if key.len() < prefix.len() {
        key.len()
    } else {
        prefix.len()
    };
    let mut i: usize = 0;
    while i < n
        invariant
            0 <= i <= n <= key.len(),
            0 <= i <= n <= prefix.len(),
            n as nat == if key@.len() < prefix@.len() {
                key@.len()
            } else {
                prefix@.len()
            },
            forall|k: int| 0 <= k < i ==> key@[k] == prefix@[k],
            compare_prefix_at(key@, prefix@, 0) == compare_prefix_at(
                key@,
                prefix@,
                i as nat,
            ),
        decreases n - i,
    {
        let unit = key[i];
        let target = prefix[i];
        if unit < target {
            proof {
                assert(compare_prefix_at(key@, prefix@, i as nat) == PrefixCmp::Less);
            }
            return PrefixCmp::Less;
        }
        if unit > target {
            proof {
                assert(compare_prefix_at(key@, prefix@, i as nat) == PrefixCmp::Greater);
            }
            return PrefixCmp::Greater;
        }
        proof {
            assert(key@[i as int] == prefix@[i as int]);
            assert(compare_prefix_at(key@, prefix@, i as nat) == compare_prefix_at(
                key@,
                prefix@,
                (i + 1) as nat,
            ));
        }
        i = i + 1;
    }
    proof {
        assert(i == n);
    }
    if key.len() >= prefix.len() {
        proof {
            assert((i as nat) == prefix@.len());
            assert(compare_prefix_at(key@, prefix@, i as nat) == PrefixCmp::Match);
        }
        PrefixCmp::Match
    } else {
        proof {
            assert((i as nat) == key@.len());
            assert((i as nat) < prefix@.len());
            assert(compare_prefix_at(key@, prefix@, i as nat) == PrefixCmp::Less);
        }
        PrefixCmp::Less
    }
}

/// Binary search for the `[start, end)` interval of matching prefixes.
///
/// Under the sorted-prefix precondition the two search loops terminate and
/// the returned range contains exactly the matching entries.
pub fn search_prefix_range(keys: &Vec<Vec<u16>>, prefix: &Vec<u16>) -> (result: (usize, usize))
    requires
        keys.len() <= usize::MAX,
        sorted_for_prefix(keys@, prefix@),
    ensures
        result.0 <= result.1 <= keys.len(),
        forall|i: int|
            result.0 <= i < result.1 ==> class_at(keys@, prefix@, i) == PrefixCmp::Match,
        forall|i: int|
            (0 <= i < result.0 || result.1 <= i < keys.len()) ==> class_at(keys@, prefix@, i)
                != PrefixCmp::Match,
{
    proof {
        assert(sorted_for_prefix(keys@, prefix@));
    }
    let mut low: usize = 0;
    let mut high: usize = keys.len();
    while low < high
        invariant
            sorted_for_prefix(keys@, prefix@),
            low <= high <= keys.len(),
            forall|i: int|
                0 <= i < low ==> cmp_rank(class_at(keys@, prefix@, i)) < cmp_rank(
                    PrefixCmp::Match,
                ),
            forall|i: int|
                high <= i < keys.len() ==> cmp_rank(class_at(keys@, prefix@, i)) >= cmp_rank(
                    PrefixCmp::Match,
                ),
        decreases high - low,
    {
        let mid = low + (high - low) / 2;
        let cmp = compare_prefix(&keys[mid], prefix);
        proof {
            assert(keys@[mid as int] == keys@[mid as int]);
            assert(class_at(keys@, prefix@, mid as int) == cmp);
        }
        if cmp == PrefixCmp::Less {
            proof {
                assert forall|i: int| 0 <= i < mid + 1 implies cmp_rank(
                    class_at(keys@, prefix@, i),
                ) < cmp_rank(PrefixCmp::Match) by {
                    if i < low {
                    } else if i == mid {
                        assert(class_at(keys@, prefix@, i) == PrefixCmp::Less);
                    } else {
                        assert(low <= i < mid);
                        lemma_sorted_implies_le(keys@, prefix@, i, mid as int);
                        assert(cmp_rank(class_at(keys@, prefix@, i)) <= cmp_rank(
                            class_at(keys@, prefix@, mid as int),
                        ));
                    }
                };
            }
            low = mid + 1;
        } else {
            proof {
                assert forall|i: int| mid <= i < keys.len() implies cmp_rank(
                    class_at(keys@, prefix@, i),
                ) >= cmp_rank(PrefixCmp::Match) by {
                    if i == mid {
                        assert(class_at(keys@, prefix@, i) != PrefixCmp::Less);
                        lemma_rank_at_least_match(class_at(keys@, prefix@, i));
                        assert(cmp_rank(class_at(keys@, prefix@, i)) >= cmp_rank(
                            PrefixCmp::Match,
                        ));
                    } else if mid < i < high {
                        lemma_sorted_implies_le(keys@, prefix@, mid as int, i);
                        assert(cmp_rank(class_at(keys@, prefix@, i)) >= cmp_rank(
                            class_at(keys@, prefix@, mid as int),
                        ));
                        assert(cmp_rank(class_at(keys@, prefix@, mid as int)) >= cmp_rank(
                            PrefixCmp::Match,
                        ));
                    } else {
                        assert(high <= i < keys.len());
                        lemma_rank_at_least_match(class_at(keys@, prefix@, i));
                    }
                };
            }
            high = mid;
        }
    }
    let start = low;

    let mut end = start;
    let mut upper = keys.len();
    while end < upper
        invariant
            sorted_for_prefix(keys@, prefix@),
            0 <= start <= end <= upper <= keys.len(),
            forall|i: int|
                0 <= i < start ==> cmp_rank(class_at(keys@, prefix@, i)) < cmp_rank(
                    PrefixCmp::Match,
                ),
            forall|i: int|
                start <= i < keys.len() ==> cmp_rank(class_at(keys@, prefix@, i)) >= cmp_rank(
                    PrefixCmp::Match,
                ),
            forall|i: int|
                start <= i < end ==> class_at(keys@, prefix@, i) == PrefixCmp::Match,
            forall|i: int|
                upper <= i < keys.len() ==> class_at(keys@, prefix@, i) == PrefixCmp::Greater,
        decreases upper - end,
    {
        let mid = end + (upper - end) / 2;
        let cmp = compare_prefix(&keys[mid], prefix);
        proof {
            assert(class_at(keys@, prefix@, mid as int) == cmp);
            assert(cmp_rank(class_at(keys@, prefix@, mid as int)) >= cmp_rank(PrefixCmp::Match));
        }
        if cmp == PrefixCmp::Match {
            proof {
                assert forall|i: int| start <= i < mid + 1 implies class_at(keys@, prefix@, i)
                    == PrefixCmp::Match by {
                    if i < end {
                    } else if i == mid {
                        assert(class_at(keys@, prefix@, i) == PrefixCmp::Match);
                    } else {
                        assert(end <= i < mid);
                        lemma_sorted_implies_le(keys@, prefix@, i, mid as int);
                        assert(cmp_rank(class_at(keys@, prefix@, i)) <= cmp_rank(
                            class_at(keys@, prefix@, mid as int),
                        ));
                        assert(cmp_rank(class_at(keys@, prefix@, i)) >= cmp_rank(
                            PrefixCmp::Match,
                        ));
                        lemma_rank_equal_match(class_at(keys@, prefix@, i));
                        assert(class_at(keys@, prefix@, i) == PrefixCmp::Match);
                    }
                };
            }
            end = mid + 1;
        } else {
            proof {
                assert(cmp_rank(class_at(keys@, prefix@, mid as int)) > cmp_rank(
                    PrefixCmp::Match,
                ));
                assert(class_at(keys@, prefix@, mid as int) == PrefixCmp::Greater);
                assert forall|i: int| mid <= i < keys.len() implies class_at(
                    keys@,
                    prefix@,
                    i,
                ) == PrefixCmp::Greater by {
                    if i == mid {
                        assert(class_at(keys@, prefix@, i) == PrefixCmp::Greater);
                    } else if i < upper {
                        lemma_sorted_implies_le(keys@, prefix@, mid as int, i);
                        assert(cmp_rank(class_at(keys@, prefix@, i)) >= cmp_rank(
                            class_at(keys@, prefix@, mid as int),
                        ));
                    } else {
                        assert(upper <= i < keys.len());
                        assert(class_at(keys@, prefix@, i) == PrefixCmp::Greater);
                    }
                };
            }
            upper = mid;
        }
    }
    proof {
        assert(end == upper);
        assert forall|i: int| 0 <= i < start implies class_at(keys@, prefix@, i)
            != PrefixCmp::Match by {
            assert(cmp_rank(class_at(keys@, prefix@, i)) < cmp_rank(PrefixCmp::Match));
        };
        assert forall|i: int| end <= i < keys.len() implies class_at(keys@, prefix@, i)
            != PrefixCmp::Match by {
            assert(upper <= i < keys.len());
            assert(class_at(keys@, prefix@, i) == PrefixCmp::Greater);
        };
    }
    (start, end)
}

} // verus!


