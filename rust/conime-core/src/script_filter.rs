//! Pure four-mode Chinese script selection, candidate filtering and output
//! conversion helpers.
//!
//! Production mirror of `verified::script_filter`. The four modes are:
//! - `Simplified`: simplified candidates, simplified output.
//! - `Traditional`: traditional candidates, traditional output.
//! - `TraditionalToSimplified` (繁简): traditional candidates, simplified output.
//! - `SimplifiedToTraditional` (简繁): simplified candidates, traditional output.

/// Four-way Chinese script mode shared by display filtering and output conversion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScriptMode {
    Simplified,
    Traditional,
    TraditionalToSimplified,
    SimplifiedToTraditional,
}

/// Output conversion direction implied by a script mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConversionDirection {
    None,
    S2T,
    T2S,
}

/// Script membership of one dictionary character.
///
/// A character may be displayable in both scripts (shared characters), in only
/// one script (strictly simplified / strictly traditional), or in neither.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CharScript {
    pub simplified: bool,
    pub traditional: bool,
}

impl CharScript {
    /// True only for characters that belong exclusively to the simplified set.
    pub fn is_strictly_simplified(self) -> bool {
        self.simplified && !self.traditional
    }

    /// True only for characters that belong exclusively to the traditional set.
    pub fn is_strictly_traditional(self) -> bool {
        self.traditional && !self.simplified
    }
}

impl ScriptMode {
    /// Whether candidate lists must be filtered against the traditional set.
    pub fn display_traditional(self) -> bool {
        matches!(
            self,
            ScriptMode::Traditional | ScriptMode::TraditionalToSimplified
        )
    }

    /// Whether committed output must be traditional.
    pub fn output_traditional(self) -> bool {
        matches!(
            self,
            ScriptMode::Traditional | ScriptMode::SimplifiedToTraditional
        )
    }

    /// Conversion applied to the selected candidate before committing it.
    pub fn conversion_direction(self) -> ConversionDirection {
        match self {
            ScriptMode::TraditionalToSimplified => ConversionDirection::T2S,
            ScriptMode::SimplifiedToTraditional => ConversionDirection::S2T,
            ScriptMode::Simplified | ScriptMode::Traditional => ConversionDirection::None,
        }
    }
}

/// Candidate-set invariant: a character is allowed only when it belongs to
/// the currently displayed script.
pub fn is_allowed(mode: ScriptMode, script: CharScript) -> bool {
    if mode.display_traditional() {
        script.traditional
    } else {
        script.simplified
    }
}

/// Convert selected display text according to `mode`.
///
/// `map(symbol, direction)` returns `Some(converted)` when the dictionary has
/// a conversion pair for `symbol`, otherwise `None`. The result is `Some` only
/// when the mode needs conversion and at least one symbol changed, mirroring
/// `Core::to_output`.
pub fn to_output<T: Copy, F>(
    mode: ScriptMode,
    text: &[T],
    mut map: F,
) -> Option<Vec<T>>
where
    F: FnMut(T, ConversionDirection) -> Option<T>,
{
    let direction = mode.conversion_direction();
    if direction == ConversionDirection::None || text.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity(text.len());
    let mut changed = false;
    for &symbol in text {
        match map(symbol, direction) {
            Some(converted) => {
                out.push(converted);
                changed = true;
            }
            None => out.push(symbol),
        }
    }
    if changed {
        Some(out)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SC_ONLY: CharScript = CharScript {
        simplified: true,
        traditional: false,
    };
    const TC_ONLY: CharScript = CharScript {
        simplified: false,
        traditional: true,
    };
    const SHARED: CharScript = CharScript {
        simplified: true,
        traditional: true,
    };
    const NEITHER: CharScript = CharScript {
        simplified: false,
        traditional: false,
    };

    #[test]
    fn four_mode_display_and_output_flags_match_contract() {
        assert!(!ScriptMode::Simplified.display_traditional());
        assert!(ScriptMode::Traditional.display_traditional());
        assert!(ScriptMode::TraditionalToSimplified.display_traditional());
        assert!(!ScriptMode::SimplifiedToTraditional.display_traditional());

        assert!(!ScriptMode::Simplified.output_traditional());
        assert!(ScriptMode::Traditional.output_traditional());
        assert!(!ScriptMode::TraditionalToSimplified.output_traditional());
        assert!(ScriptMode::SimplifiedToTraditional.output_traditional());

        assert_eq!(
            ScriptMode::Simplified.conversion_direction(),
            ConversionDirection::None
        );
        assert_eq!(
            ScriptMode::Traditional.conversion_direction(),
            ConversionDirection::None
        );
        assert_eq!(
            ScriptMode::TraditionalToSimplified.conversion_direction(),
            ConversionDirection::T2S
        );
        assert_eq!(
            ScriptMode::SimplifiedToTraditional.conversion_direction(),
            ConversionDirection::S2T
        );
    }

    #[test]
    fn traditional_filter_never_allows_strictly_simplified() {
        for mode in [
            ScriptMode::Traditional,
            ScriptMode::TraditionalToSimplified,
        ] {
            assert!(!is_allowed(mode, SC_ONLY));
            assert!(is_allowed(mode, TC_ONLY));
            assert!(is_allowed(mode, SHARED));
            assert!(!is_allowed(mode, NEITHER));
        }
    }

    #[test]
    fn simplified_filter_never_allows_strictly_traditional() {
        for mode in [
            ScriptMode::Simplified,
            ScriptMode::SimplifiedToTraditional,
        ] {
            assert!(is_allowed(mode, SC_ONLY));
            assert!(!is_allowed(mode, TC_ONLY));
            assert!(is_allowed(mode, SHARED));
            assert!(!is_allowed(mode, NEITHER));
        }
    }

    #[test]
    fn strict_script_helpers_require_exclusive_membership() {
        assert!(SC_ONLY.is_strictly_simplified());
        assert!(!SC_ONLY.is_strictly_traditional());
        assert!(TC_ONLY.is_strictly_traditional());
        assert!(!TC_ONLY.is_strictly_simplified());
        assert!(!SHARED.is_strictly_simplified());
        assert!(!SHARED.is_strictly_traditional());
        assert!(!NEITHER.is_strictly_simplified());
        assert!(!NEITHER.is_strictly_traditional());
    }

    #[test]
    fn output_conversion_only_reports_real_changes() {
        // Fake pairs: 1 -> 10 (S2T), 2 -> 20 (T2S), symbol 3 unchanged.
        let map = |symbol: u32, direction: ConversionDirection| match (symbol, direction) {
            (1, ConversionDirection::S2T) => Some(10),
            (2, ConversionDirection::T2S) => Some(20),
            _ => None,
        };

        assert_eq!(to_output(ScriptMode::Simplified, &[1, 2, 3], map), None);
        assert_eq!(to_output(ScriptMode::Traditional, &[1, 2, 3], map), None);
        assert_eq!(
            to_output(ScriptMode::SimplifiedToTraditional, &[1, 3], map),
            Some(vec![10, 3])
        );
        assert_eq!(
            to_output(ScriptMode::TraditionalToSimplified, &[2, 3], map),
            Some(vec![20, 3])
        );
        assert_eq!(
            to_output(ScriptMode::SimplifiedToTraditional, &[3, 4], map),
            None
        );
        assert_eq!(
            to_output(ScriptMode::SimplifiedToTraditional, &[] as &[u32], map),
            None
        );
    }
}
