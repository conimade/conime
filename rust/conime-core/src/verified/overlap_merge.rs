//! Verus-verified model of the suffix-prefix overlap deduplication used by
//! the streaming voice segment merge (`crate::overlap_merge`).
//!
//! For any two symbol sequences `prev` and `next`:
//! 1. `search_overlap` returns the longest `k <= min(prev.len, next.len)`
//!    whose suffix of `prev` equals the prefix of `next`.
//! 2. The merged output appends only `next[k..]` after `prev`, so its length
//!    always satisfies
//!    `max(prev.len, next.len) <= out.len <= prev.len + next.len`.
//! 3. Every index used while comparing or copying is proved in bounds, so no
//!    slicing panic can ever occur.

use vstd::prelude::*;

verus! {

pub open spec fn min_len(prev: Seq<int>, next: Seq<int>) -> nat {
    if prev.len() < next.len() {
        prev.len()
    } else {
        next.len()
    }
}

/// True when the last `k` symbols of `prev` equal the first `k` of `next`.
pub open spec fn overlap_matches(prev: Seq<int>, next: Seq<int>, k: nat) -> bool {
    &&& k <= prev.len()
    &&& k <= next.len()
    &&& forall|i: nat| i < k ==> prev[(prev.len() - k + i) as int] == next[i as int]
}

/// Spec search: scan `k` downwards from the given starting bound until a
/// suffix/prefix match is found (0 always matches an empty overlap).
pub open spec fn search_overlap(prev: Seq<int>, next: Seq<int>, k: nat) -> nat
    decreases k,
{
    if overlap_matches(prev, next, k) {
        k
    } else if k == 0 {
        0
    } else {
        search_overlap(prev, next, (k - 1) as nat)
    }
}

/// The overlap chosen from the maximum possible bound.
pub open spec fn longest_overlap_spec(prev: Seq<int>, next: Seq<int>) -> nat {
    search_overlap(prev, next, min_len(prev, next))
}

/// Spec copy of the first `i` symbols of `src`.
pub open spec fn prefix_build(src: Seq<int>, i: nat) -> Seq<int>
    decreases i,
{
    if i == 0 {
        Seq::empty()
    } else {
        prefix_build(src, (i - 1) as nat).push(src[(i - 1) as int])
    }
}

pub proof fn lemma_prefix_build_len(src: Seq<int>, i: nat)
    requires
        i <= src.len(),
    ensures
        prefix_build(src, i).len() == i,
    decreases i,
{
    if i > 0 {
        lemma_prefix_build_len(src, (i - 1) as nat);
    }
}

pub proof fn lemma_prefix_build_index(src: Seq<int>, i: nat, j: nat)
    requires
        j < i <= src.len(),
    ensures
        prefix_build(src, i)[j as int] == src[j as int],
    decreases i,
{
    if i > 0 {
        let prev_i: nat = (i - 1) as nat;
        if j == prev_i {
            lemma_prefix_build_len(src, prev_i);
            let pushed = prefix_build(src, prev_i).push(src[prev_i as int]);
            assert(prefix_build(src, i) == pushed);
            assert(pushed.len() == prev_i + 1);
            assert(j as int >= 0);
            assert((j as int) < pushed.len());
            assert(pushed[j as int] == src[j as int]);
        } else {
            lemma_prefix_build_len(src, prev_i);
            lemma_prefix_build_index(src, prev_i, j);
            assert(prefix_build(src, i) == prefix_build(src, prev_i).push(src[prev_i as int]));
        }
    }
}

pub proof fn lemma_prefix_build_eq(src: Seq<int>, i: nat)
    requires
        i <= src.len(),
    ensures
        prefix_build(src, i) =~= src.subrange(0, i as int),
    decreases i,
{
    lemma_prefix_build_len(src, i);
    if i > 0 {
        lemma_prefix_build_eq(src, (i - 1) as nat);
        let j: nat = (i - 1) as nat;
        assert(prefix_build(src, i) == prefix_build(src, (i - 1) as nat).push(src[j as int]));
        assert(prefix_build(src, i)[j as int] == src[j as int]);
    }
}

/// Spec merge: start from `prev` and append `next[k..j]` incrementally.
pub open spec fn merge_build(
    prev: Seq<int>,
    next: Seq<int>,
    k: nat,
    j: nat,
) -> Seq<int>
    decreases j - k,
{
    if j <= k {
        prev
    } else {
        merge_build(prev, next, k, (j - 1) as nat).push(next[(j - 1) as int])
    }
}

pub open spec fn merge_spec(prev: Seq<int>, next: Seq<int>) -> Seq<int> {
    merge_build(
        prev,
        next,
        longest_overlap_spec(prev, next),
        next.len(),
    )
}

/// The spec search returns a matching overlap and no larger candidate (up to
/// the starting bound) matches.
pub proof fn lemma_search_overlap_is_longest(
    prev: Seq<int>,
    next: Seq<int>,
    k: nat,
)
    requires
        k <= min_len(prev, next),
    ensures
        overlap_matches(prev, next, search_overlap(prev, next, k)),
        search_overlap(prev, next, k) <= k,
        forall|m: nat|
            search_overlap(prev, next, k) < m <= k ==> !overlap_matches(prev, next, m),
    decreases k,
{
    if overlap_matches(prev, next, k) {
        assert(search_overlap(prev, next, k) == k);
    } else if k == 0 {
        assert(search_overlap(prev, next, k) == 0);
    } else {
        lemma_search_overlap_is_longest(prev, next, (k - 1) as nat);
        let r = search_overlap(prev, next, (k - 1) as nat);
        assert(search_overlap(prev, next, k) == r);
        assert forall|m: nat| r < m <= k implies !overlap_matches(prev, next, m) by {
            if m < k {
                assert(m <= (k - 1) as nat);
            } else {
                assert(m == k);
            }
        };
    }
}

/// If `k` matches and every larger bound up to `max` fails, the descending
/// search started at `max` stops exactly at `k`.
pub proof fn lemma_search_descends_to_match(
    prev: Seq<int>,
    next: Seq<int>,
    max: nat,
    k: nat,
)
    requires
        k <= max,
        overlap_matches(prev, next, k),
        forall|m: nat| k < m <= max ==> !overlap_matches(prev, next, m),
    ensures
        search_overlap(prev, next, max) == k,
    decreases max - k,
{
    if max > k {
        assert(!overlap_matches(prev, next, max));
        assert(search_overlap(prev, next, max) == search_overlap(
            prev,
            next,
            (max - 1) as nat,
        ));
        lemma_search_descends_to_match(prev, next, (max - 1) as nat, k);
    }
}

/// Executable check whether the last `k` symbols of `prev` equal the first
/// `k` of `next`. All indexing is guarded by `i < k`.
fn overlaps_at(prev: &Vec<int>, next: &Vec<int>, k: usize) -> (result: bool)
    requires
        k <= prev.len(),
        k <= next.len(),
    ensures
        result == overlap_matches(prev@, next@, k as nat),
{
    let mut i: usize = 0;
    while i < k
        invariant
            0 <= i <= k,
            k <= prev.len(),
            k <= next.len(),
            forall|j: nat| j < i ==> prev@[(prev@.len() - k as nat + j) as int] == next@[j as int],
        decreases k - i,
    {
        let left = prev[prev.len() - k + i];
        let right = next[i];
        proof {
            assert(prev@[(prev@.len() - k as nat + i as nat) as int] == left);
            assert(next@[i as int] == right);
        }
        if left != right {
            proof {
                assert(!overlap_matches(prev@, next@, k as nat));
            }
            return false;
        }
        i = i + 1;
    }
    proof {
        assert(overlap_matches(prev@, next@, k as nat));
    }
    true
}

/// Executable longest suffix-prefix overlap search.
pub fn longest_overlap(prev: &Vec<int>, next: &Vec<int>) -> (result: usize)
    ensures
        result as nat == longest_overlap_spec(prev@, next@),
        result <= prev@.len(),
        result <= next@.len(),
{
    let max = if prev.len() < next.len() {
        prev.len()
    } else {
        next.len()
    };
    proof {
        assert(max as nat == min_len(prev@, next@));
    }
    let mut k: usize = max;
    while k > 0
        invariant
            k <= max,
            max as nat == min_len(prev@, next@),
            forall|m: nat| k < m <= max as nat ==> !overlap_matches(prev@, next@, m),
        decreases k,
    {
        if overlaps_at(prev, next, k) {
            proof {
                lemma_search_descends_to_match(prev@, next@, max as nat, k as nat);
                assert(longest_overlap_spec(prev@, next@) == k as nat);
            }
            return k;
        }
        proof {
            assert(!overlap_matches(prev@, next@, k as nat));
            assert forall|m: nat| (k - 1) < m <= max as nat implies !overlap_matches(
                prev@,
                next@,
                m,
            ) by {
                if m < k as nat {
                    assert(m == (k - 1) as nat);
                }
            };
        }
        k = k - 1;
    }
    proof {
        assert(overlap_matches(prev@, next@, 0));
        lemma_search_descends_to_match(prev@, next@, max as nat, 0);
        assert(longest_overlap_spec(prev@, next@) == 0);
    }
    0
}

pub proof fn lemma_merge_build_len(
    prev: Seq<int>,
    next: Seq<int>,
    k: nat,
    j: nat,
)
    requires
        k <= j <= next.len(),
    ensures
        merge_build(prev, next, k, j).len() == prev.len() + (j - k),
    decreases j - k,
{
    if j > k {
        lemma_merge_build_len(prev, next, k, (j - 1) as nat);
        assert(merge_build(prev, next, k, j) == merge_build(
            prev,
            next,
            k,
            (j - 1) as nat,
        ).push(next[(j - 1) as int]));
    }
}

/// Executable overlap merge: `prev` followed by the non-overlapping suffix of
/// `next`. Length is guaranteed to stay within
/// `[max(prev.len, next.len), prev.len + next.len]`.
pub fn merge(prev: &Vec<int>, next: &Vec<int>) -> (out: Vec<int>)
    ensures
        out@ == merge_spec(prev@, next@),
        if prev@.len() >= next@.len() {
            out@.len() >= prev@.len()
        } else {
            out@.len() >= next@.len()
        },
        out@.len() <= prev@.len() + next@.len(),
{
    let k = longest_overlap(prev, next);
    let mut out: Vec<int> = Vec::new();
    let mut i: usize = 0;
    while i < prev.len()
        invariant
            0 <= i <= prev.len(),
            out@ == prefix_build(prev@, i as nat),
        decreases prev.len() - i,
    {
        let value = prev[i];
        out.push(value);
        proof {
            assert(prefix_build(prev@, (i + 1) as nat) == prefix_build(
                prev@,
                i as nat,
            ).push(value));
        }
        i = i + 1;
    }
    proof {
        lemma_prefix_build_eq(prev@, prev@.len());
        assert(prefix_build(prev@, prev@.len()) == prev@);
    }
    let mut j: usize = k;
    while j < next.len()
        invariant
            k <= j <= next.len(),
            k as nat == longest_overlap_spec(prev@, next@),
            out@ == merge_build(prev@, next@, k as nat, j as nat),
        decreases next.len() - j,
    {
        let value = next[j];
        out.push(value);
        proof {
            assert(merge_build(prev@, next@, k as nat, (j + 1) as nat) == merge_build(
                prev@,
                next@,
                k as nat,
                j as nat,
            ).push(value));
        }
        j = j + 1;
    }
    proof {
        assert(out@ == merge_build(
            prev@,
            next@,
            k as nat,
            next@.len(),
        ));
        assert(out@ == merge_spec(prev@, next@));
        lemma_merge_build_len(prev@, next@, k as nat, next@.len());
        lemma_search_overlap_is_longest(prev@, next@, min_len(prev@, next@));
        let overlap = longest_overlap_spec(prev@, next@);
        assert(overlap <= min_len(prev@, next@));
        assert(overlap <= prev@.len());
        assert(overlap <= next@.len());
        assert(out@.len() == prev@.len() + (next@.len() - overlap));
        if prev@.len() >= next@.len() {
            assert(out@.len() >= prev@.len());
        } else {
            assert(out@.len() >= next@.len());
        }
    }
    out
}

/// Length-bound property stated explicitly for both inputs.
pub proof fn lemma_merge_length_bounds(prev: Seq<int>, next: Seq<int>)
    ensures
        merge_spec(prev, next).len() <= prev.len() + next.len(),
        merge_spec(prev, next).len() >= prev.len() || merge_spec(prev, next).len() >= next.len(),
{
    let overlap = longest_overlap_spec(prev, next);
    lemma_search_overlap_is_longest(prev, next, min_len(prev, next));
    assert(overlap <= min_len(prev, next));
    lemma_merge_build_len(prev, next, overlap, next.len());
    assert(merge_spec(prev, next).len() == prev.len() + (next.len() - overlap));
}

} // verus!
