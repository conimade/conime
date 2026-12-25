//! Pure focus/input guards shared by the TSF implementation and its
//! regression tests. Kept free of Windows dependencies so the test binary can
//! include this file directly with `#[path]`.

/// Number of consecutive `start_composition` failures required before the
/// host is treated as unable to support composition.
pub const COMPOSITION_FAIL_THRESHOLD: u8 = 2;

/// Applies one `start_composition` result to the consecutive failure counter.
///
/// Returns `true` when composition should become unavailable (the threshold
/// has been reached). A successful start always clears the counter.
pub fn note_composition_start(fail_count: &mut u8, succeeded: bool) -> bool {
    if succeeded {
        *fail_count = 0;
        false
    } else {
        *fail_count = fail_count.saturating_add(1);
        *fail_count >= COMPOSITION_FAIL_THRESHOLD
    }
}

/// Records that `OnTestKeyDown` decided to swallow `vk`.
pub fn mark_tested_key(tested: &mut [bool; 256], vk: u32) {
    if let Some(flag) = tested.get_mut(vk as usize) {
        *flag = true;
    }
}

/// Consumes the `OnTestKeyDown` swallow decision for `vk`.
///
/// `OnKeyDown` must only process a normal input key when this returns `true`;
/// otherwise the key was already passed through to the host by
/// `OnTestKeyDown` and processing it again would double-insert the character.
pub fn take_tested_key(tested: &mut [bool; 256], vk: u32) -> bool {
    match tested.get_mut(vk as usize) {
        Some(flag) => std::mem::replace(flag, false),
        None => false,
    }
}

/// Clears the swallow decision for `vk` (for example on key up).
pub fn clear_tested_key(tested: &mut [bool; 256], vk: u32) {
    if let Some(flag) = tested.get_mut(vk as usize) {
        *flag = false;
    }
}

/// Clears all swallow decisions on activation/deactivation reset.
///
/// Focus or context transitions between `OnTestKeyDown` and `OnKeyDown` must
/// not call this: the pending decision belongs to that physical key press.
pub fn clear_all_tested(tested: &mut [bool; 256]) {
    tested.fill(false);
}
