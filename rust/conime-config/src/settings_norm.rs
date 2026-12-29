//! Pure `settings.ini` key/value parsing and value range clamping shared by
//! the settings snapshot loader.
//!
//! Mirrors `crate::verified::settings_norm`: parsing never panics on truncated
//! or garbled lines (blank/comment lines and lines without a non-empty key are
//! skipped), and every clamped value stays inside its legal range.

/// Clamp `value` into `min..=max`. Callers pass `min <= max`.
pub fn clamp_range(value: i32, min: i32, max: i32) -> i32 {
    if value < min {
        min
    } else if value > max {
        max
    } else {
        value
    }
}

/// Smallest longitude/latitude badge coordinate (经纬角标).
pub const MIN_BADGE_INDEX: i32 = 1;
/// Largest longitude/latitude badge coordinate (经纬角标).
pub const MAX_BADGE_INDEX: i32 = 8;

/// Clamp a 经纬角标 coordinate into `1..=8`.
pub fn clamp_badge_index(value: i32) -> i32 {
    clamp_range(value, MIN_BADGE_INDEX, MAX_BADGE_INDEX)
}

/// Parse one `settings.ini` line into a trimmed `(key, value)` pair.
///
/// Returns `None` for blank lines, `#`/`;` comments, lines without `=`, and
/// lines whose key is empty after trimming. A trailing `\r` is ignored.
pub fn parse_key_value(line: &str) -> Option<(String, String)> {
    let line = line.trim_end_matches('\r');
    if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
        return None;
    }
    let (key, value) = line.split_once('=')?;
    let key = key.trim();
    if key.is_empty() {
        return None;
    }
    Some((key.to_string(), value.trim().to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamp_range_stays_within_bounds() {
        assert_eq!(clamp_range(-100, 14, 30), 14);
        assert_eq!(clamp_range(0, 14, 30), 14);
        assert_eq!(clamp_range(14, 14, 30), 14);
        assert_eq!(clamp_range(21, 14, 30), 21);
        assert_eq!(clamp_range(30, 14, 30), 30);
        assert_eq!(clamp_range(31, 14, 30), 30);
        assert_eq!(clamp_range(i32::MAX, 14, 30), 30);
        assert_eq!(clamp_range(i32::MIN, 14, 30), 14);
        for value in [-5, 0, 1, 8, 9, 100] {
            let clamped = clamp_badge_index(value);
            assert!((MIN_BADGE_INDEX..=MAX_BADGE_INDEX).contains(&clamped));
        }
        assert_eq!(clamp_badge_index(0), 1);
        assert_eq!(clamp_badge_index(5), 5);
        assert_eq!(clamp_badge_index(9), 8);
    }

    #[test]
    fn parse_key_value_tolerates_truncated_and_garbled_lines() {
        assert_eq!(
            parse_key_value("CandidateFontSize = 24 \r"),
            Some(("CandidateFontSize".to_string(), "24".to_string()))
        );
        assert_eq!(
            parse_key_value("ScriptMode=sc_tc"),
            Some(("ScriptMode".to_string(), "sc_tc".to_string()))
        );
        // Value may contain '='; only the first one splits.
        assert_eq!(
            parse_key_value("Key=a=b=c"),
            Some(("Key".to_string(), "a=b=c".to_string()))
        );
        assert_eq!(
            parse_key_value("  Key  =  value  "),
            Some(("Key".to_string(), "value".to_string()))
        );
        // Empty value is kept as an empty string for the clamps to default.
        assert_eq!(
            parse_key_value("ScriptMode="),
            Some(("ScriptMode".to_string(), String::new()))
        );
        // Blank, comments, missing '=', empty key, lone CR: skipped.
        for line in [
            "",
            "\r",
            "# comment=1",
            "; comment=2",
            "no equals sign",
            "=value",
            "   =value",
            "CandidateFontSize",
        ] {
            assert_eq!(parse_key_value(line), None, "line={line:?}");
        }
        // Garbled unicode text without '=' is skipped, never panics.
        assert_eq!(parse_key_value("乱码\x00垃圾"), None);
        assert_eq!(
            parse_key_value("乱码=值"),
            Some(("乱码".to_string(), "值".to_string()))
        );
    }
}
