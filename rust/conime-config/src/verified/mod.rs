//! Formal-verification-only modules for `conime-config`.
//!
//! This module is compiled only when Verus enables `verus_keep_ghost`.
//! Production builds (Windows settings / TSF / tray consumers) exclude it
//! entirely, so no Verus-only dependency or syntax enters the shipped binaries.

use vstd::prelude::*;

verus! {

/// Placeholder proof item used to keep the verification skeleton valid before
/// concrete verified settings parsers are added.
pub proof fn verified_skeleton_placeholder()
    ensures true,
{
}

} // verus!

pub mod settings_norm;
