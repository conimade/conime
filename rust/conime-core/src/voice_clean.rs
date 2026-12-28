//! Normalisation for local dictation output.
//!
//! Speech is transcribed verbatim: hesitation sounds ("嗯", "额", "um") and
//! repeated words ("我我我", "like like") are kept as heard instead of being
//! removed.  This module only normalises spacing and punctuation conventions
//! and applies the segment-ending punctuation policy.  Chinese and English
//! may appear in the same utterance on either keyboard; the chinese_style flag
//! only selects punctuation conventions, never which languages are kept.  It
//! deliberately uses only std: conime-core is linked into both the Android JNI
//! library and the Windows text services.

#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    Word(String),
    Punct(char),
}

fn is_han(c: char) -> bool {
    matches!(
        c as u32,
        0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x2FA1F | 0x3005 | 0x3007
    )
}

fn is_cn_punct_char(c: char) -> bool {
    matches!(
        c,
        '，' | '。' | '、' | '；' | '：' | '！' | '？' | '“' | '”' | '‘' | '’' | '（' | '）'
            | '《' | '》' | '〈' | '〉' | '【' | '】' | '〔' | '〕' | '「' | '」' | '『' | '』'
            | '…' | '—' | '·' | '～'
    )
}

fn is_fullwidth_punct(c: char) -> bool {
    is_cn_punct_char(c)
}

fn normalize_cn_punct(c: char) -> char {
    match c {
        ',' => '，',
        '.' => '。',
        ';' => '；',
        ':' => '：',
        '!' => '！',
        '?' => '？',
        '~' => '～',
        other => other,
    }
}

fn is_clause_punct(c: char) -> bool {
    matches!(
        c,
        '，' | '。' | '、' | '；' | '：' | '！' | '？' | ',' | '.' | ';' | ':' | '!' | '?'
    )
}

fn is_pause_punct(c: char) -> bool {
    matches!(c, '，' | '、' | '；' | '：' | ',' | ';' | ':')
}

fn is_sentence_end(c: char) -> bool {
    matches!(c, '。' | '！' | '？' | '.' | '!' | '?')
}

fn is_strong_end(c: char) -> bool {
    matches!(c, '！' | '？' | '!' | '?')
}

fn flush_word(tokens: &mut Vec<Token>, buffer: &mut String) {
    if !buffer.is_empty() {
        tokens.push(Token::Word(std::mem::take(buffer)));
    }
}

/// Split mixed Chinese/English text into Han characters (one per word), Latin
/// word runs (keeping 3.5, v2.0, don't and well-known together) and
/// punctuation.  In Chinese style ASCII punctuation is normalized to the
/// full-width forms; English style keeps punctuation untouched.
fn tokenize(input: &str, chinese_style: bool) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut word = String::new();
    let mut chars = input.chars().peekable();

    while let Some(c) = chars.next() {
        if c.is_whitespace() {
            flush_word(&mut tokens, &mut word);
            continue;
        }
        if is_han(c) {
            flush_word(&mut tokens, &mut word);
            tokens.push(Token::Word(c.to_string()));
            continue;
        }
        if c.is_ascii_punctuation() || is_cn_punct_char(c) {
            // Keep a decimal/version point inside a word ("3.5", "v2.0").
            if c == '.'
                && word
                    .chars()
                    .last()
                    .is_some_and(|last| last.is_ascii_digit())
                && chars.peek().is_some_and(|next| next.is_ascii_digit())
            {
                word.push(c);
                continue;
            }
            // Keep a thousands separator inside a number ("1,000").
            if c == ','
                && !word.is_empty()
                && word.chars().all(|ch| ch.is_ascii_digit())
                && chars.peek().is_some_and(|next| next.is_ascii_digit())
            {
                word.push(c);
                continue;
            }
            // Keep contractions and hyphenated words together ("don't",
            // "well-known") when surrounded by alphanumeric characters.
            if (c == '\'' || c == '’' || c == '-')
                && word
                    .chars()
                    .last()
                    .is_some_and(|last| last.is_alphanumeric())
                && chars.peek().is_some_and(|next| next.is_alphanumeric())
            {
                word.push(c);
                continue;
            }
            flush_word(&mut tokens, &mut word);
            let punct = if chinese_style {
                normalize_cn_punct(c)
            } else {
                c
            };
            tokens.push(Token::Punct(punct));
            continue;
        }
        if c.is_alphanumeric() {
            word.push(c);
        } else {
            flush_word(&mut tokens, &mut word);
            tokens.push(Token::Word(c.to_string()));
        }
    }
    flush_word(&mut tokens, &mut word);
    tokens
}

fn is_han_word(word: &str) -> bool {
    let mut chars = word.chars();
    matches!((chars.next(), chars.next()), (Some(c), None) if is_han(c))
}

fn is_ascii_single_letter(word: &str) -> bool {
    let mut chars = word.chars();
    matches!((chars.next(), chars.next()), (Some(c), None) if c.is_ascii_alphabetic())
}

fn is_ascii_opening_bracket(c: char) -> bool {
    matches!(c, '(' | '[' | '{')
}

fn ascii_punct_allows_space_after(c: char) -> bool {
    matches!(c, ',' | '.' | ';' | ':' | '!' | '?' | ')' | ']' | '}' | '%')
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TrailingPolicy {
    /// Whole utterance / session final: drop trailing commas and non-emphatic
    /// periods as before.
    Final,
    /// Segment closed by a natural pause: keep sentence-ending punctuation so
    /// concatenated segments remain properly punctuated.
    SegmentNatural,
    /// Segment force-cut at the 3 s soft/hard limit: strip all sentence-ending
    /// punctuation but preserve commas so a half-finished sentence is not
    /// artificially terminated.
    ForcedCut,
}

fn is_sentence_terminal(c: char) -> bool {
    matches!(c, '。' | '！' | '？' | '.' | '!' | '?')
}

fn strip_terminal_sentence_punctuation(text: &str) -> String {
    let mut out = text.trim_end().to_string();
    loop {
        let before = out.len();
        if let Some(ch) = out.chars().last() {
            if is_sentence_terminal(ch) {
                out.pop();
            }
        }
        out.truncate(out.trim_end().len());
        if out.len() == before {
            break;
        }
    }
    out
}

fn clean_punctuation(
    tokens: Vec<Token>,
    chinese_style: bool,
    trailing: TrailingPolicy,
) -> String {
    // Merge adjacent clause punctuation.  A terminal mark replaces a comma
    // before it; duplicates collapse, with Chinese style preferring ?/! over
    // a preceding full stop.
    let mut merged: Vec<Token> = Vec::with_capacity(tokens.len());
    for token in tokens {
        match token {
            Token::Word(word) => merged.push(Token::Word(word)),
            Token::Punct(punct) => {
                if let Some(Token::Punct(previous)) = merged.last_mut() {
                    if is_clause_punct(*previous) && is_clause_punct(punct) {
                        if chinese_style {
                            if is_strong_end(punct) && !is_strong_end(*previous) {
                                *previous = punct;
                            }
                        } else if is_pause_punct(*previous) && is_sentence_end(punct) {
                            *previous = punct;
                        }
                        continue;
                    }
                }
                merged.push(Token::Punct(punct));
            }
        }
    }

    let first_word = match merged.iter().position(|t| matches!(t, Token::Word(_))) {
        Some(index) => index,
        None => return String::new(),
    };
    let last_word = merged
        .iter()
        .rposition(|t| matches!(t, Token::Word(_)))
        .unwrap_or(first_word);

    let start = if chinese_style {
        first_word
    } else {
        let mut index = 0;
        while index < merged.len() {
            match merged[index] {
                Token::Punct(punct) if is_clause_punct(punct) => index += 1,
                _ => break,
            }
        }
        index
    };

    let mut out = String::with_capacity(merged.len() * 2);
    let mut prev_is_word = false;
    let mut prev_word_han = false;
    let mut prev_is_punct = false;
    let mut prev_punct = '\0';
    let mut prev_punct_space_after = false;
    let mut last_word_single_letter = false;
    let mut double_quote_open = false;
    let mut single_quote_open = false;

    for (index, token) in merged.into_iter().enumerate() {
        if index < start {
            continue;
        }
        if index > last_word {
            if let Token::Punct(punct) = token {
                let strip = match trailing {
                    TrailingPolicy::Final => {
                        if chinese_style {
                            is_clause_punct(punct) && !is_strong_end(punct)
                        } else {
                            is_pause_punct(punct)
                        }
                    }
                    TrailingPolicy::SegmentNatural => {
                        if chinese_style {
                            is_clause_punct(punct) && !is_sentence_end(punct)
                        } else {
                            is_pause_punct(punct)
                        }
                    }
                    TrailingPolicy::ForcedCut => is_sentence_terminal(punct),
                };
                if strip {
                    continue;
                }
            }
        }
        match token {
            Token::Word(word) => {
                let han = is_han_word(&word);
                let single_letter = is_ascii_single_letter(&word);
                let mut need_space = false;
                if prev_is_word {
                    need_space = !(prev_word_han && han);
                } else if prev_is_punct && !chinese_style && prev_punct_space_after {
                    let abbreviation =
                        prev_punct == '.' && last_word_single_letter && single_letter;
                    need_space = !abbreviation;
                }
                if need_space && !out.is_empty() && !out.ends_with(' ') {
                    out.push(' ');
                }
                out.push_str(&word);
                prev_is_word = true;
                prev_word_han = han;
                prev_is_punct = false;
                last_word_single_letter = single_letter;
            }
            Token::Punct(punct) => {
                if !chinese_style && !is_fullwidth_punct(punct) {
                    let (is_open, is_quote) = if punct == '"' {
                        if double_quote_open {
                            double_quote_open = false;
                            (false, true)
                        } else {
                            double_quote_open = true;
                            (true, true)
                        }
                    } else if punct == '\'' {
                        if single_quote_open {
                            single_quote_open = false;
                            (false, true)
                        } else {
                            single_quote_open = true;
                            (true, true)
                        }
                    } else {
                        (is_ascii_opening_bracket(punct), false)
                    };
                    let space_after = if is_open || is_ascii_opening_bracket(punct) {
                        false
                    } else if is_quote || ascii_punct_allows_space_after(punct) {
                        true
                    } else {
                        false
                    };
                    if is_open && !out.is_empty() {
                        let prev_allows = prev_is_word || (prev_is_punct && prev_punct_space_after);
                        if prev_allows && !out.ends_with(' ') {
                            out.push(' ');
                        }
                    }
                    out.push(punct);
                    prev_is_punct = true;
                    prev_is_word = false;
                    prev_punct = punct;
                    prev_punct_space_after = space_after;
                } else {
                    out.push(punct);
                    prev_is_punct = true;
                    prev_is_word = false;
                    prev_punct = punct;
                    prev_punct_space_after = false;
                }
                prev_word_han = false;
            }
        }
    }
    out.trim().to_string()
}

fn clean_tokens(tokens: Vec<Token>, chinese_style: bool, trailing: TrailingPolicy) -> String {
    let cleaned = clean_punctuation(tokens, chinese_style, trailing);
    let cleaned = if trailing == TrailingPolicy::ForcedCut {
        strip_terminal_sentence_punctuation(&cleaned)
    } else {
        cleaned
    };
    apply_itn(&cleaned)
}

// ---------------------------------------------------------------------------
// Chinese inverse text normalisation (ITN)
//
// Pure-std post pass that turns spoken Chinese numbers, times, money and
// URL/email connectors into their written forms.  It runs after punctuation
// cleanup so the replacement text is emitted verbatim without extra spacing
// being inserted between digits and Chinese units ("3.5元", "20.5%").
// ---------------------------------------------------------------------------

fn cn_digit(c: char) -> Option<u32> {
    match c {
        '零' | '〇' => Some(0),
        '一' => Some(1),
        '二' | '两' => Some(2),
        '三' => Some(3),
        '四' => Some(4),
        '五' => Some(5),
        '六' => Some(6),
        '七' => Some(7),
        '八' => Some(8),
        '九' => Some(9),
        _ => None,
    }
}

fn is_number_body(c: char) -> bool {
    cn_digit(c).is_some()
        || matches!(c, '十' | '百' | '千' | '万' | '亿' | '点')
}

fn is_cn_num_start(c: char) -> bool {
    cn_digit(c).is_some() || c == '十'
}

fn is_itn_boundary(chars: &[char], index: usize) -> bool {
    match chars.get(index) {
        None => true,
        Some(&c) => c.is_whitespace() || (!is_han(c) && !c.is_alphanumeric()),
    }
}

fn parse_cn_integer(chars: &[char]) -> Option<u64> {
    if chars.is_empty() {
        return None;
    }
    if chars.iter().all(|&c| cn_digit(c).is_some()) {
        let mut value = 0u64;
        for &c in chars {
            value = value.checked_mul(10)?.checked_add(cn_digit(c)? as u64)?;
        }
        return Some(value);
    }
    let mut total = 0u64;
    let mut section = 0u64;
    let mut number: Option<u64> = None;
    let mut any = false;
    for &c in chars {
        if let Some(digit) = cn_digit(c) {
            number = Some(digit as u64);
            any = true;
            continue;
        }
        match c {
            '十' => {
                let n = number.take().unwrap_or(1);
                section = section.checked_add(n.checked_mul(10)?)?;
                any = true;
            }
            '百' => {
                let n = number.take().unwrap_or(1);
                section = section.checked_add(n.checked_mul(100)?)?;
                any = true;
            }
            '千' => {
                let n = number.take().unwrap_or(1);
                section = section.checked_add(n.checked_mul(1000)?)?;
                any = true;
            }
            '万' => {
                let n = number.take().unwrap_or(0);
                section = section.checked_add(n)?;
                total = total.checked_add(section.checked_mul(10_000)?)?;
                section = 0;
                any = true;
            }
            '亿' => {
                let n = number.take().unwrap_or(0);
                section = section.checked_add(n)?;
                total = total.checked_add(section)?.checked_mul(100_000_000)?;
                section = 0;
                any = true;
            }
            _ => return None,
        }
    }
    if !any {
        return None;
    }
    total.checked_add(section)?.checked_add(number.unwrap_or(0))
}

fn parse_cn_number(chars: &[char]) -> Option<String> {
    if chars.is_empty() {
        return None;
    }
    let dot = chars.iter().position(|&c| c == '点');
    let (int_part, frac_part) = match dot {
        Some(index) => (&chars[..index], Some(&chars[index + 1..])),
        None => (chars, None),
    };
    if int_part.is_empty() {
        return None;
    }
    let integer = parse_cn_integer(int_part)?;
    let mut out = integer.to_string();
    if let Some(frac) = frac_part {
        if frac.is_empty() {
            return None;
        }
        let mut digits = String::with_capacity(frac.len());
        for &c in frac {
            let digit = cn_digit(c)?;
            digits.push(char::from_digit(digit, 10)?);
        }
        out.push('.');
        out.push_str(&digits);
    }
    Some(out)
}

fn starts_with_str(chars: &[char], index: usize, needle: &str) -> bool {
    let needle: Vec<char> = needle.chars().collect();
    if index + needle.len() > chars.len() {
        return false;
    }
    chars[index..index + needle.len()] == needle[..]
}

fn match_word_ci(chars: &[char], index: usize, word: &str) -> Option<usize> {
    let mut pos = index;
    for wc in word.chars() {
        let c = *chars.get(pos)?;
        if !c.eq_ignore_ascii_case(&wc) {
            return None;
        }
        pos += 1;
    }
    Some(pos)
}

fn skip_spaces(chars: &[char], mut index: usize) -> usize {
    while index < chars.len() && chars[index] == ' ' {
        index += 1;
    }
    index
}

fn match_percent(chars: &[char], index: usize) -> Option<(usize, String)> {
    if !starts_with_str(chars, index, "百分之") {
        return None;
    }
    let start = index + 3;
    let mut end = start;
    while end < chars.len() && is_number_body(chars[end]) {
        end += 1;
    }
    if end == start {
        return None;
    }
    let value = parse_cn_number(&chars[start..end])?;
    Some((end, format!("{}%", value)))
}

fn has_time_prefix(chars: &[char], index: usize) -> bool {
    let mut pos = index;
    while pos > 0 {
        let prev = chars[pos - 1];
        if prev == ' ' {
            pos -= 1;
            continue;
        }
        return matches!(prev, '午' | '晨' | '上' | '晚' | '中' | '凌');
    }
    false
}

fn match_time(chars: &[char], index: usize) -> Option<(usize, String)> {
    if !is_cn_num_start(chars[index]) {
        return None;
    }
    let mut pos = index;
    let mut hour_chars = Vec::new();
    while pos < chars.len() && (cn_digit(chars[pos]).is_some() || chars[pos] == '十') {
        hour_chars.push(chars[pos]);
        pos += 1;
        if hour_chars.len() > 4 {
            return None;
        }
    }
    if pos >= chars.len() || chars[pos] != '点' {
        return None;
    }
    let mut hour = parse_cn_integer(&hour_chars)?;
    if hour > 24 {
        return None;
    }
    let had_prefix = has_time_prefix(chars, index);
    let mut k = pos + 1;
    let mut minute = 0u32;
    let mut explicit = false;

    if k < chars.len() {
        if chars[k] == '半' {
            minute = 30;
            k += 1;
            explicit = true;
        } else if starts_with_str(chars, k, "一刻") {
            minute = 15;
            k += 2;
            explicit = true;
        } else if starts_with_str(chars, k, "三刻") {
            minute = 45;
            k += 2;
            explicit = true;
        } else if chars[k] == '整' {
            minute = 0;
            k += 1;
            explicit = true;
        } else if chars[k] == '差' {
            k += 1;
            let start = k;
            while k < chars.len() && (cn_digit(chars[k]).is_some() || chars[k] == '十') {
                k += 1;
            }
            if k == start || k >= chars.len() || chars[k] != '分' {
                return None;
            }
            let diff = parse_cn_integer(&chars[start..k])?;
            if diff == 0 || diff >= 60 {
                return None;
            }
            k += 1;
            minute = (60 - diff as u32) as u32;
            hour = if hour == 0 { 23 } else { hour - 1 };
            explicit = true;
        } else if is_cn_num_start(chars[k]) {
            let start = k;
            while k < chars.len() && (cn_digit(chars[k]).is_some() || chars[k] == '十') {
                k += 1;
            }
            let value = parse_cn_integer(&chars[start..k])?;
            if value >= 60 {
                return None;
            }
            if k < chars.len() && chars[k] == '分' {
                k += 1;
                if k < chars.len() && chars[k] == '钟' {
                    k += 1;
                }
            } else if k < chars.len() && chars[k] == '钟' {
                k += 1;
            } else {
                return None;
            }
            minute = value as u32;
            explicit = true;
        }
    }

    if !explicit {
        if !is_itn_boundary(chars, k) {
            return None;
        }
        if hour == 1 && !had_prefix {
            return None;
        }
    }
    Some((k, format!("{}:{:02}", hour, minute)))
}

fn match_wan_shorthand(chars: &[char], index: usize) -> Option<(usize, String)> {
    if !is_cn_num_start(chars[index]) {
        return None;
    }
    let mut pos = index;
    let mut num_chars = Vec::new();
    while pos < chars.len() && (cn_digit(chars[pos]).is_some() || chars[pos] == '十' || chars[pos] == '百' || chars[pos] == '千') {
        num_chars.push(chars[pos]);
        pos += 1;
        if num_chars.len() > 8 {
            return None;
        }
    }
    if num_chars.is_empty() || pos >= chars.len() || chars[pos] != '万' {
        return None;
    }
    let base = parse_cn_integer(&num_chars)?;
    pos += 1;
    if pos >= chars.len() {
        return None;
    }
    let digit = cn_digit(chars[pos])?;
    pos += 1;
    if !is_itn_boundary(chars, pos) {
        return None;
    }
    Some((pos, format!("{}.{}万", base, digit)))
}

fn match_money(chars: &[char], index: usize) -> Option<(usize, String)> {
    if !is_cn_num_start(chars[index]) {
        return None;
    }
    let mut pos = index;
    let mut int_chars = Vec::new();
    while pos < chars.len()
        && (cn_digit(chars[pos]).is_some()
            || matches!(chars[pos], '十' | '百' | '千' | '万'))
    {
        int_chars.push(chars[pos]);
        pos += 1;
        if int_chars.len() > 12 {
            return None;
        }
    }
    if int_chars.is_empty() || pos >= chars.len() {
        return None;
    }
    if !matches!(chars[pos], '元' | '块' | '圆') {
        return None;
    }
    let integer = parse_cn_integer(&int_chars)?;
    let int_str = integer.to_string();
    pos += 1;

    if pos < chars.len() {
        if let Some(digit) = cn_digit(chars[pos]) {
            let mut k = pos + 1;
            let mut had_fraction_unit = false;
            if k < chars.len() && matches!(chars[k], '毛' | '角') {
                k += 1;
                had_fraction_unit = true;
            }
            if k < chars.len() && chars[k] == '钱' {
                k += 1;
                return Some((k, format!("{}.{}元", int_str, digit)));
            }
            if is_itn_boundary(chars, k) {
                let _ = had_fraction_unit;
                return Some((k, format!("{}.{}元", int_str, digit)));
            }
        }
    }

    let k = pos;
    if k < chars.len() && chars[k] == '钱' {
        return Some((k + 1, format!("{}元", int_str)));
    }
    if is_itn_boundary(chars, k) {
        return Some((k, format!("{}元", int_str)));
    }
    None
}

fn is_domain_label_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '-' || c == '_'
}

fn read_label(chars: &[char], mut pos: usize) -> Option<(usize, String)> {
    let start = pos;
    let mut label = String::new();
    while pos < chars.len() && is_domain_label_char(chars[pos]) {
        label.push(chars[pos]);
        pos += 1;
    }
    if pos == start || label.is_empty() {
        return None;
    }
    Some((pos, label))
}

/// Match a domain separator at `end`.  Spoken separators ("点" / "dot") may
/// have spaces around them from Han/Latin spacing, while literal `.` / `。`
/// must stay tight so a sentence like "U.S.A. is" is not glued together.
/// Returns the next index (after any allowed spaces) and the connector dot.
fn match_domain_connector(chars: &[char], end: usize) -> Option<usize> {
    match chars.get(end) {
        Some('.') | Some('。') => Some(end + 1),
        _ => {
            let pos = skip_spaces(chars, end);
            match chars.get(pos) {
                Some('点') => Some(skip_spaces(chars, pos + 1)),
                _ => {
                    let after = match_word_ci(chars, pos, "dot")?;
                    Some(skip_spaces(chars, after))
                }
            }
        }
    }
}

fn is_tld(label: &str) -> bool {
    label.len() >= 2 && label.chars().all(|c| c.is_ascii_alphabetic())
}

/// Parse a domain tail starting at `start` (spaces allowed before it).
/// Returns the end index (before trailing spaces) and the compact dotted
/// domain.  When `single_tld_ok` is true a lone TLD (e.g. after `www.`) is
/// accepted.
fn parse_domain_tail(chars: &[char], start: usize, single_tld_ok: bool) -> Option<(usize, String)> {
    let (mut end, first) = read_label(chars, start)?;
    let mut labels = vec![first];
    loop {
        let Some(next_pos) = match_domain_connector(chars, end) else {
            break;
        };
        let Some((next_end, label)) = read_label(chars, next_pos) else {
            break;
        };
        labels.push(label);
        end = next_end;
    }
    if labels.len() < 2 && !single_tld_ok {
        return None;
    }
    if !is_tld(labels.last().unwrap()) {
        return None;
    }
    Some((end, labels.join(".")))
}

fn match_url(chars: &[char], index: usize) -> Option<(usize, String)> {
    if !chars
        .get(index)
        .is_some_and(|&c| is_domain_label_char(c) || c == '三')
    {
        return None;
    }
    let mut start = index;
    let mut out = String::new();
    let mut had_www = false;

    // Spoken "三W点" / "三w点" (spaces may have been inserted by punctuation
    // cleanup between Han and Latin characters).
    if chars.get(start) == Some(&'三') {
        let after_san = skip_spaces(chars, start + 1);
        if after_san < chars.len() && matches!(chars[after_san], 'W' | 'w') {
            let after_w = skip_spaces(chars, after_san + 1);
            if after_w < chars.len() && chars[after_w] == '点' {
                start = skip_spaces(chars, after_w + 1);
                out.push_str("www.");
                had_www = true;
            }
        }
    }
    if !had_www {
        if let Some(after_www) = match_word_ci(chars, start, "www") {
            let after_space = skip_spaces(chars, after_www);
            if after_space < chars.len() && chars[after_space] == '点' {
                start = skip_spaces(chars, after_space + 1);
                out.push_str("www.");
                had_www = true;
            }
        }
    }

    if had_www {
        let (end, tail) = parse_domain_tail(chars, start, true)?;
        out.push_str(&tail);
        Some((end, out))
    } else {
        let (end, domain) = parse_domain_tail(chars, start, false)?;
        Some((end, domain))
    }
}

fn match_email(chars: &[char], index: usize) -> Option<(usize, String)> {
    let first = *chars.get(index)?;
    if !(first.is_ascii_alphanumeric() || is_han(first)) {
        return None;
    }
    // Local part: Latin/digit run or Han run (stopping before "艾特").
    let mut pos = index;
    let mut local = String::new();
    while pos < chars.len() {
        if starts_with_str(chars, pos, "艾特") {
            break;
        }
        let c = chars[pos];
        if c.is_ascii_alphanumeric() || is_han(c) {
            local.push(c);
            pos += 1;
            if local.chars().count() > 64 {
                return None;
            }
        } else {
            break;
        }
    }
    if local.is_empty() {
        return None;
    }

    let after_local = skip_spaces(chars, pos);
    let domain_start = if starts_with_str(chars, after_local, "艾特") {
        skip_spaces(chars, after_local + 2)
    } else if chars.get(after_local) == Some(&'@') {
        skip_spaces(chars, after_local + 1)
    } else if after_local > pos {
        // Isolated Latin "at" between the local part and the domain.
        if let Some(after_at) = match_word_ci(chars, after_local, "at") {
            let next = chars.get(after_at).copied();
            if next.is_some_and(|c| c == ' ' || is_domain_label_char(c)) {
                skip_spaces(chars, after_at)
            } else {
                return None;
            }
        } else {
            return None;
        }
    } else {
        return None;
    };

    let (end, domain) = parse_domain_tail(chars, domain_start, false)?;
    Some((end, format!("{}@{}", local, domain)))
}

fn apply_itn(input: &str) -> String {
    if input.is_empty() {
        return String::new();
    }
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < chars.len() {
        let matched = match_email(&chars, i)
            .or_else(|| match_url(&chars, i))
            .or_else(|| match_percent(&chars, i))
            .or_else(|| match_time(&chars, i))
            .or_else(|| match_wan_shorthand(&chars, i))
            .or_else(|| match_money(&chars, i));
        if let Some((end, replacement)) = matched {
            out.push_str(&replacement);
            i = end;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

/// Clean dictation output.  Both modes accept mixed Chinese and English; the
/// chinese flag selects Chinese punctuation normalisation/trailing period
/// removal versus English punctuation preservation.
pub fn clean_voice_text(raw: &str, chinese: bool) -> String {
    if raw.is_empty() {
        return String::new();
    }
    clean_tokens(tokenize(raw, chinese), chinese, TrailingPolicy::Final)
}

/// Clean one committed voice segment.
///
/// * `is_forced_cut == false` (natural VAD pause): keep sentence-ending
///   punctuation so consecutive segments join naturally.
/// * `is_forced_cut == true` (3 s soft/hard limit): additionally strip
///   trailing sentence-ending punctuation (`。！？.!?`), keeping commas or no
///   punctuation so a mid-sentence cut is not turned into a hard stop.
pub fn clean_voice_segment(raw: &str, chinese: bool, is_forced_cut: bool) -> String {
    if raw.is_empty() {
        return String::new();
    }
    let policy = if is_forced_cut {
        TrailingPolicy::ForcedCut
    } else {
        TrailingPolicy::SegmentNatural
    };
    clean_tokens(tokenize(raw, chinese), chinese, policy)
}

fn is_overlap_ignorable(c: char) -> bool {
    c.is_whitespace()
        || is_cn_punct_char(c)
        || c.is_ascii_punctuation()
        || matches!(c, '“' | '”' | '‘' | '’' | '（' | '）' | '《' | '》' | '「' | '」' | '『' | '』' | '…' | '—' | '·')
}

fn normalize_overlap_char(c: char) -> char {
    if c.is_ascii_uppercase() {
        c.to_ascii_lowercase()
    } else {
        c
    }
}

/// Remove a duplicated boundary prefix from `curr_text` when it repeats the
/// tail of the previously committed segment.
///
/// Forced cuts replay the last 400 ms of audio at the start of the next
/// segment, so 1–4 characters around the cut may be recognised in both
/// segments.  Matching ignores punctuation/whitespace and ASCII case, keeps
/// the longest suffix/prefix overlap, then strips the matched prefix plus any
/// leading punctuation left behind.  When no overlap is found the current
/// text is returned unchanged (verbatim transcription is preserved).
pub fn merge_segment_overlap(prev_tail: &str, curr_text: &str) -> String {
    if prev_tail.is_empty() || curr_text.is_empty() {
        return curr_text.to_string();
    }
    let prev: Vec<char> = prev_tail
        .chars()
        .filter(|&c| !is_overlap_ignorable(c))
        .map(normalize_overlap_char)
        .collect();
    if prev.is_empty() {
        return curr_text.to_string();
    }
    let prev_tail_chars: Vec<char> = {
        let start = prev.len().saturating_sub(6);
        prev[start..].to_vec()
    };
    let curr_filtered: Vec<char> = curr_text
        .chars()
        .filter(|&c| !is_overlap_ignorable(c))
        .map(normalize_overlap_char)
        .collect();
    if curr_filtered.is_empty() {
        return curr_text.to_string();
    }
    let max_overlap = 4usize
        .min(prev_tail_chars.len())
        .min(curr_filtered.len());
    let mut matched = 0usize;
    let mut matched_start = 0usize;
    for k in (1..=max_overlap).rev() {
        let prev_start = prev_tail_chars.len() - k;
        if prev_tail_chars[prev_start..] == curr_filtered[..k] {
            matched = k;
            matched_start = prev_start;
            break;
        }
    }
    if matched == 0 {
        return curr_text.to_string();
    }
    // Walk the original string consuming `matched` content characters, then
    // drop punctuation/whitespace that was attached to the overlap boundary.
    let mut consumed = 0usize;
    let mut split_at = curr_text.len();
    for (index, c) in curr_text.char_indices() {
        if is_overlap_ignorable(c) {
            continue;
        }
        consumed += 1;
        if consumed == matched {
            split_at = index + c.len_utf8();
            break;
        }
    }
    let rest = &curr_text[split_at..];
    // Avoid chopping a Latin word in half ("like" vs "likes"); a whitespace or
    // punctuation boundary after the match is fine.
    let matched_has_latin = prev_tail_chars[matched_start..]
        .iter()
        .any(|c| c.is_ascii_alphanumeric());
    if matched_has_latin
        && rest
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric())
    {
        return curr_text.to_string();
    }
    let trimmed = rest.trim_start_matches(|c: char| {
        c.is_whitespace() || is_clause_punct(c) || is_cn_punct_char(c) || c.is_ascii_punctuation()
    });
    trimmed.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zh(raw: &str) -> String {
        clean_voice_text(raw, true)
    }

    fn en(raw: &str) -> String {
        clean_voice_text(raw, false)
    }

    #[test]
    fn keeps_chinese_fillers_and_terminal_period_policy() {
        assert_eq!(zh("嗯，我想问一下，这个多少钱？"), "嗯，我想问一下，这个多少钱？");
        assert_eq!(
            zh("我觉得，额，我觉得，这个金额不对。"),
            "我觉得，额，我觉得，这个金额不对"
        );
        assert_eq!(zh("我我我明天去，谢谢妈妈。"), "我我我明天去，谢谢妈妈");
        assert_eq!(zh("嗯，额。"), "嗯，额");
        assert_eq!(zh("你好。"), "你好");
        assert_eq!(zh("你好！"), "你好！");
    }

    #[test]
    fn preserves_fillers_inside_words() {
        assert_eq!(zh("这个额度是多少？"), "这个额度是多少？");
        assert_eq!(zh("我非常感恩。"), "我非常感恩");
        assert_eq!(zh("这个金额不对。"), "这个金额不对");
        assert_eq!(zh("额度不够。"), "额度不够");
        assert_eq!(zh("恩人来了。"), "恩人来了");
    }

    #[test]
    fn keeps_discourse_phrases_verbatim() {
        assert_eq!(zh("那个，这个多少钱？"), "那个，这个多少钱？");
        assert_eq!(zh("那个人是谁？"), "那个人是谁？");
        assert_eq!(zh("就是说，我们明天见。"), "就是说，我们明天见");
        assert_eq!(zh("然后呢？"), "然后呢？");
    }

    #[test]
    fn keeps_repeated_phrases_and_single_chars_verbatim() {
        assert_eq!(zh("我我我觉得可以。"), "我我我觉得可以");
        assert_eq!(zh("我觉得，我觉得，这个不行。"), "我觉得，我觉得，这个不行");
        assert_eq!(
            zh("这个，这个，那个，那个，我要。"),
            "这个，这个，那个，那个，我要"
        );
        assert_eq!(zh("我，嗯，我明天去。"), "我，嗯，我明天去");
        assert_eq!(zh("看看，研究研究。"), "看看，研究研究");
        assert_eq!(zh("我要项目项目资料。"), "我要项目项目资料");
    }

    #[test]
    fn cleans_punctuation_without_breaking_quotes_or_numbers() {
        assert_eq!(zh("他说“好的。”"), "他说“好的”");
        assert_eq!(zh("真的吗，？"), "真的吗？");
        assert_eq!(zh("价格是3.5元，可以吗？"), "价格是 3.5 元，可以吗？");
        assert_eq!(zh("你好，。世界。"), "你好，世界");
        assert_eq!(zh("，好的"), "好的");
    }

    #[test]
    fn keeps_english_fillers_and_stutters_verbatim() {
        assert_eq!(en("Um, I I think this is fine."), "Um, I I think this is fine.");
        assert_eq!(en("I think I think it works."), "I think I think it works.");
        assert_eq!(en("I, um, think so."), "I, um, think so.");
        assert_eq!(en("Uh, hello, um."), "Uh, hello, um.");
        assert_eq!(en("I like like this."), "I like like this.");
        assert_eq!(en("Um."), "Um.");
    }

    #[test]
    fn preserves_legitimate_english_and_punctuation() {
        assert_eq!(
            en("The fact that that happened matters."),
            "The fact that that happened matters."
        );
        assert_eq!(en("He had had enough."), "He had had enough.");
        assert_eq!(en("Ha ha, very very funny!"), "Ha ha, very very funny!");
        assert_eq!(en("It costs 3.5 dollars, right?"), "It costs 3.5 dollars, right?");
        assert_eq!(en("Don't worry."), "Don't worry.");
        assert_eq!(en("He said \"hello\" to me."), "He said \"hello\" to me.");
        assert_eq!(en("Call me (tomorrow)."), "Call me (tomorrow).");
        assert_eq!(en("The U.S.A. is big."), "The U.S.A. is big.");
    }

    #[test]
    fn mixed_scripts_are_kept_and_spaced_in_chinese_style() {
        assert_eq!(zh("今天去Apple Store。"), "今天去 Apple Store");
        assert_eq!(zh("帮我发一个PDF文件，可以吗？"), "帮我发一个 PDF 文件，可以吗？");
        assert_eq!(zh("请回复OK，谢谢。"), "请回复 OK，谢谢");
        assert_eq!(zh("Um, 今天去Apple Store."), "Um，今天去 Apple Store");
    }

    #[test]
    fn segment_natural_pause_keeps_sentence_punctuation() {
        assert_eq!(clean_voice_segment("你好。", true, false), "你好。");
        assert_eq!(clean_voice_segment("你好！", true, false), "你好！");
        assert_eq!(clean_voice_segment("真的吗？", true, false), "真的吗？");
        assert_eq!(clean_voice_segment("Hello world.", false, false), "Hello world.");
        assert_eq!(clean_voice_segment("嗯，今天天气很好。", true, false), "嗯，今天天气很好。");
    }

    #[test]
    fn segment_forced_cut_strips_terminal_sentence_punctuation() {
        assert_eq!(clean_voice_segment("你好。", true, true), "你好");
        assert_eq!(clean_voice_segment("你好！", true, true), "你好");
        assert_eq!(clean_voice_segment("真的吗？？", true, true), "真的吗");
        assert_eq!(clean_voice_segment("Hello world.", false, true), "Hello world");
        assert_eq!(clean_voice_segment("Hello world!", false, true), "Hello world");
        assert_eq!(clean_voice_segment("我想说的是，", true, true), "我想说的是，");
        assert_eq!(clean_voice_segment("我想说的是，。", true, true), "我想说的是，");
        assert_eq!(clean_voice_segment("没有标点", true, true), "没有标点");
    }

    #[test]
    fn merge_segment_overlap_strips_boundary_duplicate() {
        assert_eq!(
            merge_segment_overlap("今天天气真不错", "不错，我们出去走走"),
            "我们出去走走"
        );
        assert_eq!(
            merge_segment_overlap("今天天气真不错。", "不错！我们出去走走"),
            "我们出去走走"
        );
        assert_eq!(merge_segment_overlap("一二三四五六", "三四五六七"), "七");
        assert_eq!(merge_segment_overlap("今天天气", "明天去"), "明天去");
        assert_eq!(merge_segment_overlap("", "你好"), "你好");
        assert_eq!(merge_segment_overlap("你好", ""), "");
        assert_eq!(merge_segment_overlap("Hello", "hello world"), "hello world");
        assert_eq!(merge_segment_overlap("beautiful", "ful day"), "day");
        assert_eq!(merge_segment_overlap("like", "likes this"), "likes this");
        assert_eq!(merge_segment_overlap("不错", "不错"), "");
        assert_eq!(merge_segment_overlap("我我我", "明天去"), "明天去");
        assert_eq!(merge_segment_overlap("我我我", "我明天去"), "明天去");
    }

    #[test]
    fn mixed_scripts_are_kept_and_spaced_in_english_style() {
        assert_eq!(en("请帮我发一个PDF文件，好吗？"), "请帮我发一个 PDF 文件，好吗？");
        assert_eq!(en("Please 帮我发一个PDF文件."), "Please 帮我发一个 PDF 文件.");
        assert_eq!(en("请发PDF, thanks!"), "请发 PDF, thanks!");
        assert_eq!(en("版本v2.0发布。"), "版本 v2.0 发布。");
        assert_eq!(en("嗯，今天去Apple Store."), "嗯，今天去 Apple Store.");
    }

    #[test]
    fn itn_converts_percentages_and_decimals() {
        assert_eq!(zh("百分之二十点五"), "20.5%");
        assert_eq!(zh("百分之百"), "100%");
        assert_eq!(zh("百分之三点五"), "3.5%");
        assert_eq!(zh("百分之零点五"), "0.5%");
        assert_eq!(zh("增长了百分之二十点五。"), "增长了20.5%");
        assert_eq!(zh("占比百分之五十，可以吗？"), "占比50%，可以吗？");
    }

    #[test]
    fn itn_converts_spoken_time_and_guards_ambiguity() {
        assert_eq!(zh("三点半"), "3:30");
        assert_eq!(zh("下午两点十五分"), "下午2:15");
        assert_eq!(zh("十点一刻"), "10:15");
        assert_eq!(zh("九点差五分"), "8:55");
        assert_eq!(zh("十点三刻"), "10:45");
        assert_eq!(zh("两点整"), "2:00");
        assert_eq!(zh("三点，我们开会"), "3:00，我们开会");
        // Ambiguous "三点原因" must stay untouched.
        assert_eq!(zh("有道理，三点原因"), "有道理，三点原因");
        assert_eq!(zh("快一点"), "快一点");
        assert_eq!(zh("一点五"), "一点五");
    }

    #[test]
    fn itn_converts_money_and_units() {
        assert_eq!(zh("三块五"), "3.5元");
        assert_eq!(zh("三元五角"), "3.5元");
        assert_eq!(zh("三块五毛钱"), "3.5元");
        assert_eq!(zh("两百五十块钱"), "250元");
        assert_eq!(zh("五万八"), "5.8万");
        assert_eq!(zh("三块钱的东西"), "3元的东西");
        assert_eq!(zh("一块儿去"), "一块儿去");
        assert_eq!(zh("三块石头"), "三块石头");
    }

    #[test]
    fn itn_restores_urls_and_emails() {
        assert_eq!(zh("三W点baidu点com"), "www.baidu.com");
        assert_eq!(zh("www点conime点cn"), "www.conime.cn");
        assert_eq!(zh("请访问三W点baidu点com"), "请访问www.baidu.com");
        assert_eq!(zh("张三艾特gmail点com"), "张三@gmail.com");
        assert_eq!(zh("test at qq点com"), "test@qq.com");
        assert_eq!(zh("发到abc艾特163点com"), "发到 abc@163.com");
        assert_eq!(zh("abc@gmail.com"), "abc@gmail.com");
        assert_eq!(en("Visit www点baidu点com."), "Visit www.baidu.com.");
    }
}
