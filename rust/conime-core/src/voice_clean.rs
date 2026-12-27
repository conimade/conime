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
    if trailing == TrailingPolicy::ForcedCut {
        strip_terminal_sentence_punctuation(&cleaned)
    } else {
        cleaned
    }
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
    fn mixed_scripts_are_kept_and_spaced_in_english_style() {
        assert_eq!(en("请帮我发一个PDF文件，好吗？"), "请帮我发一个 PDF 文件，好吗？");
        assert_eq!(en("Please 帮我发一个PDF文件."), "Please 帮我发一个 PDF 文件.");
        assert_eq!(en("请发PDF, thanks!"), "请发 PDF, thanks!");
        assert_eq!(en("版本v2.0发布。"), "版本 v2.0 发布。");
        assert_eq!(en("嗯，今天去Apple Store."), "嗯，今天去 Apple Store.");
    }
}
