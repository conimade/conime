//! Formal-verification-only modules for `conime-core`.
//!
//! This module is compiled only when Verus enables `verus_keep_ghost`.
//! Production builds (Android JNI / Windows TSF) exclude it entirely, so no
//! Verus-only dependency or syntax enters the shipped binaries.

use vstd::prelude::*;

verus! {

/// Placeholder proof item used to keep the verification skeleton valid before
/// concrete verified modules are added.
pub proof fn verified_skeleton_placeholder()
    ensures true,
{
}

} // verus!
