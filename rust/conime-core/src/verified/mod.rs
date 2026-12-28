//! Formal-verification-only modules for `conime-core`.
//!
//! This module is compiled only when Verus enables `verus_keep_ghost`.
//! Production builds (Android JNI / Windows TSF) exclude it entirely, so no
//! Verus-only dependency or syntax enters the shipped binaries.

use vstd::prelude::*;

verus! {

/// Placeholder proof item kept so the skeleton remains a valid Verus crate root.
pub proof fn verified_skeleton_placeholder()
    ensures true,
{
}

} // verus!

pub mod bin_bounds;
pub mod bopomofo_search;
pub mod learning_rank;
pub mod overlap_merge;
pub mod script_filter;
