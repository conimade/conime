//! Local-only learning from "voice commit -> delete -> retype" corrections,
//! plus tone-tolerant homophone correction applied before voice output.

use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

const MAX_VOICE_TAIL_CHARS: usize = 24;
const LEARN_TIMEOUT: Duration = Duration::from_secs(12);
const MIN_CORE_CHARS: usize = 2;
const MAX_CORE_CHARS: usize = 6;
pub const MAX_LEARNED_WORDS: usize = 300;
const FILE_MAGIC: &[u8; 4] = b"CNVL";
const FILE_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Eq)]
struct LearnedEntry {
    replacement: String,
    weight: u32,
    last_seq: u64,
}

/// Read-only view of one learned correction pair for settings/history UI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VoiceLearnerEntry {
    pub wrong: String,
    pub correct: String,
    pub weight: u32,
    pub last_seq: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LearnState {
    Idle,
    Armed,
    Deleting,
    ReTyping,
}

/// Tone-stripped Zhuyin lookup shared with the dictionary engine.
pub type ZhuyinLookup = Arc<HashMap<char, Vec<String>>>;

#[derive(Clone, Debug)]
pub struct VoiceCorrectionLearner {
    lookup: ZhuyinLookup,
    entries: HashMap<String, LearnedEntry>,
    global_seq: u64,
    dirty: bool,
    state: LearnState,
    voice_tail: Vec<char>,
    deleted_rev: Vec<char>,
    retyped_buf: String,
    last_voice_at: Instant,
}

impl VoiceCorrectionLearner {
    pub fn new(lookup: ZhuyinLookup) -> Self {
        Self {
            lookup,
            entries: HashMap::new(),
            global_seq: 0,
            dirty: false,
            state: LearnState::Idle,
            voice_tail: Vec::new(),
            deleted_rev: Vec::new(),
            retyped_buf: String::new(),
            last_voice_at: Instant::now(),
        }
    }

    pub fn from_lookup(lookup: HashMap<char, Vec<String>>) -> Self {
        Self::new(Arc::new(lookup))
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn reset_state(&mut self) {
        self.state = LearnState::Idle;
        self.voice_tail.clear();
        self.deleted_rev.clear();
        self.retyped_buf.clear();
    }

    fn on_voice_committed_at(&mut self, text: &str, now: Instant) {
        if text.is_empty() {
            return;
        }
        // Starting a new voice commit after a delete/retype session settles
        // the pending correction before recording the new baseline.
        if matches!(self.state, LearnState::Deleting | LearnState::ReTyping) {
            self.settle();
        } else if self.state != LearnState::Armed {
            self.reset_state();
        }
        for ch in text.chars() {
            self.voice_tail.push(ch);
            if self.voice_tail.len() > MAX_VOICE_TAIL_CHARS {
                let drop = self.voice_tail.len() - MAX_VOICE_TAIL_CHARS;
                self.voice_tail.drain(0..drop);
            }
        }
        self.state = LearnState::Armed;
        self.last_voice_at = now;
    }

    pub fn on_voice_committed(&mut self, text: &str) {
        self.on_voice_committed_at(text, Instant::now());
    }

    fn on_backspace_at(&mut self, now: Instant) {
        match self.state {
            LearnState::Idle => return,
            LearnState::ReTyping => {
                self.retyped_buf.pop();
                return;
            }
            LearnState::Armed | LearnState::Deleting => {}
        }
        if now.saturating_duration_since(self.last_voice_at) > LEARN_TIMEOUT {
            self.reset_state();
            return;
        }
        match self.voice_tail.pop() {
            Some(ch) => {
                self.deleted_rev.push(ch);
                self.state = LearnState::Deleting;
            }
            None => self.reset_state(),
        }
    }

    pub fn on_backspace(&mut self) {
        self.on_backspace_at(Instant::now());
    }

    fn is_boundary_only(text: &str) -> bool {
        !text.is_empty()
            && text.chars().all(|c| {
                c.is_whitespace()
                    || c.is_ascii_punctuation()
                    || matches!(
                        c,
                        '，' | '。' | '、' | '；' | '：' | '！' | '？' | '“' | '”' | '‘' | '’'
                            | '（' | '）' | '《' | '》' | '「' | '」' | '『' | '』' | '…'
                            | '—' | '·' | '～'
                    )
            })
    }

    fn is_boundary_char(c: char) -> bool {
        c.is_whitespace()
            || c.is_ascii_punctuation()
            || matches!(
                c,
                '，' | '。' | '、' | '；' | '：' | '！' | '？' | '“' | '”' | '‘' | '’'
                    | '（' | '）' | '《' | '》' | '「' | '」' | '『' | '』' | '…' | '—'
                    | '·' | '～'
            )
    }

    pub fn on_manual_commit(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        match self.state {
            LearnState::Idle => {}
            LearnState::Armed => {
                // Typing right after a voice commit without deleting anything
                // is not a correction; do not learn from it.
                self.reset_state();
            }
            LearnState::Deleting | LearnState::ReTyping => {
                if Self::is_boundary_only(text) {
                    self.settle();
                    return;
                }
                let boundary = text
                    .char_indices()
                    .find(|&(_, c)| Self::is_boundary_char(c));
                match boundary {
                    Some((index, _)) => {
                        let prefix = &text[..index];
                        if !prefix.is_empty() {
                            self.retyped_buf.push_str(prefix);
                            self.state = LearnState::ReTyping;
                        }
                        self.settle();
                    }
                    None => {
                        self.retyped_buf.push_str(text);
                        self.state = LearnState::ReTyping;
                    }
                }
            }
        }
    }

    pub fn flush(&mut self) {
        match self.state {
            LearnState::Deleting | LearnState::ReTyping => self.settle(),
            _ => self.reset_state(),
        }
    }

    fn settle(&mut self) {
        if matches!(self.state, LearnState::Deleting | LearnState::ReTyping)
            && !self.deleted_rev.is_empty()
            && !self.retyped_buf.is_empty()
        {
            let deleted: Vec<char> = self.deleted_rev.iter().rev().copied().collect();
            let retyped: Vec<char> = self.retyped_buf.chars().collect();
            let mut prefix = 0usize;
            let max_prefix = deleted.len().min(retyped.len());
            while prefix < max_prefix && deleted[prefix] == retyped[prefix] {
                prefix += 1;
            }
            let mut suffix = 0usize;
            let max_suffix = (deleted.len() - prefix).min(retyped.len() - prefix);
            while suffix < max_suffix
                && deleted[deleted.len() - 1 - suffix] == retyped[retyped.len() - 1 - suffix]
            {
                suffix += 1;
            }
            let old_core: String = deleted[prefix..deleted.len() - suffix].iter().collect();
            let new_core: String = retyped[prefix..retyped.len() - suffix].iter().collect();
            let old_len = old_core.chars().count();
            let new_len = new_core.chars().count();
            if old_len >= MIN_CORE_CHARS
                && old_len <= MAX_CORE_CHARS
                && new_len >= MIN_CORE_CHARS
                && new_len <= MAX_CORE_CHARS
                && old_core != new_core
            {
                self.record_pair(&old_core, &new_core);
            }
        }
        self.reset_state();
    }

    fn record_pair(&mut self, wrong: &str, correct: &str) {
        let delta = if self.is_homophone_pair(wrong, correct) {
            2
        } else {
            1
        };
        self.global_seq = self.global_seq.wrapping_add(1);
        let seq = self.global_seq;
        if let Some(entry) = self.entries.get_mut(wrong) {
            if entry.replacement != correct {
                entry.replacement = correct.to_string();
            }
            entry.weight = crate::learning_rank::bump_weight(entry.weight, delta);
            entry.last_seq = seq;
        } else {
            self.entries.insert(
                wrong.to_string(),
                LearnedEntry {
                    replacement: correct.to_string(),
                    weight: delta,
                    last_seq: seq,
                },
            );
            self.enforce_capacity();
        }
        self.dirty = true;
    }

    fn enforce_capacity(&mut self) {
        while self.entries.len() > MAX_LEARNED_WORDS {
            let victim = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| {
                    crate::learning_rank::priority_key(entry.weight, entry.last_seq)
                })
                .map(|(key, _)| key.clone());
            match victim {
                Some(key) => {
                    self.entries.remove(&key);
                }
                None => break,
            }
        }
    }

    fn readings(&self, ch: char) -> Option<&Vec<String>> {
        self.lookup.get(&ch)
    }

    fn char_exact_homophone(&self, a: char, b: char) -> bool {
        if a == b {
            return true;
        }
        let (Some(ra), Some(rb)) = (self.readings(a), self.readings(b)) else {
            return false;
        };
        ra.iter().any(|left| rb.iter().any(|right| left == right))
    }

    fn char_fuzzy_homophone(&self, a: char, b: char) -> bool {
        if a == b {
            return true;
        }
        let (Some(ra), Some(rb)) = (self.readings(a), self.readings(b)) else {
            return false;
        };
        ra.iter().any(|left| {
            rb.iter().any(|right| {
                let left_n = normalize_fuzzy(left);
                let right_n = normalize_fuzzy(right);
                left_n == right_n
            })
        })
    }

    fn is_homophone_pair(&self, wrong: &str, correct: &str) -> bool {
        let a: Vec<char> = wrong.chars().collect();
        let b: Vec<char> = correct.chars().collect();
        if a.len() != b.len() || a.is_empty() {
            return false;
        }
        a.iter()
            .zip(b.iter())
            .all(|(&x, &y)| self.char_fuzzy_homophone(x, y))
    }

    fn window_matches(&self, window: &[char], wrong: &[char], fuzzy_allowed: bool) -> bool {
        if window.len() != wrong.len() {
            return false;
        }
        let mut fuzzy_used = 0usize;
        for (&src, &target) in window.iter().zip(wrong.iter()) {
            if self.char_exact_homophone(src, target) {
                continue;
            }
            if src == target {
                continue;
            }
            // Latin/non-Han replacement learned explicitly: allow exact
            // case-insensitive character matching.
            if !self.lookup.contains_key(&src) || !self.lookup.contains_key(&target) {
                if src.to_lowercase().eq(target.to_lowercase()) {
                    continue;
                }
                return false;
            }
            if !fuzzy_allowed || !self.char_fuzzy_homophone(src, target) {
                return false;
            }
            fuzzy_used += 1;
            if fuzzy_used > 1 {
                return false;
            }
        }
        true
    }

    /// Apply activated learned corrections to finalized ASR text.
    pub fn apply_correction(&self, asr_text: &str) -> String {
        if asr_text.is_empty() || self.entries.is_empty() {
            return asr_text.to_string();
        }
        let mut active: Vec<(&String, &LearnedEntry)> = self
            .entries
            .iter()
            .filter(|(_, entry)| entry.weight >= 2)
            .collect();
        if active.is_empty() {
            return asr_text.to_string();
        }
        active.sort_by(|(ka, ea), (kb, eb)| {
            kb.chars()
                .count()
                .cmp(&ka.chars().count())
                .then_with(|| eb.weight.cmp(&ea.weight))
                .then_with(|| eb.last_seq.cmp(&ea.last_seq))
        });
        let source: Vec<char> = asr_text.chars().collect();
        let mut locked = vec![false; source.len()];
        let mut replacements: Vec<(usize, usize, String)> = Vec::new();
        for (wrong, entry) in active {
            let wrong_chars: Vec<char> = wrong.chars().collect();
            let n = wrong_chars.len();
            if n == 0 || n > source.len() {
                continue;
            }
            let fuzzy_allowed = n >= 3;
            for start in 0..=(source.len() - n) {
                let end = start + n;
                if locked[start..end].iter().any(|&v| v) {
                    continue;
                }
                if self.window_matches(&source[start..end], &wrong_chars, fuzzy_allowed) {
                    for slot in &mut locked[start..end] {
                        *slot = true;
                    }
                    replacements.push((start, end, entry.replacement.clone()));
                }
            }
        }
        if replacements.is_empty() {
            return asr_text.to_string();
        }
        replacements.sort_by_key(|(start, _, _)| *start);
        let mut out = String::with_capacity(asr_text.len() + 8);
        let mut cursor = 0usize;
        for (start, end, replacement) in replacements {
            for &ch in &source[cursor..start] {
                out.push(ch);
            }
            out.push_str(&replacement);
            cursor = end;
        }
        for &ch in &source[cursor..] {
            out.push(ch);
        }
        out
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.global_seq = 0;
        // Nothing remains to persist after an explicit reset; keep the file
        // deleted instead of recreating an empty word list on the next save.
        self.dirty = false;
        self.reset_state();
    }

    pub fn entry_count(&self) -> usize {
        self.entries.len()
    }

    pub fn lookup_entry(&self, wrong: &str) -> Option<(String, u32)> {
        self.entries
            .get(wrong)
            .map(|entry| (entry.replacement.clone(), entry.weight))
    }

    /// Return learned pairs newest-first for paginated settings display.
    pub fn entries_page(&self, offset: usize, limit: usize) -> Vec<VoiceLearnerEntry> {
        if limit == 0 {
            return Vec::new();
        }
        let mut ordered: Vec<(&String, &LearnedEntry)> = self.entries.iter().collect();
        ordered.sort_by(|(ka, ea), (kb, eb)| {
            eb.last_seq
                .cmp(&ea.last_seq)
                .then_with(|| eb.weight.cmp(&ea.weight))
                .then_with(|| ka.cmp(kb))
        });
        ordered
            .into_iter()
            .skip(offset)
            .take(limit)
            .map(|(wrong, entry)| VoiceLearnerEntry {
                wrong: wrong.clone(),
                correct: entry.replacement.clone(),
                weight: entry.weight,
                last_seq: entry.last_seq,
            })
            .collect()
    }

    /// Remove one learned pair; returns true when an entry was deleted.
    pub fn remove_entry(&mut self, wrong: &str) -> bool {
        if self.entries.remove(wrong).is_some() {
            self.dirty = true;
            true
        } else {
            false
        }
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    fn serialize(&self) -> Vec<u8> {
        let mut ordered: Vec<(&String, &LearnedEntry)> = self.entries.iter().collect();
        ordered.sort_by_key(|(_, entry)| entry.last_seq);
        let mut out = Vec::new();
        out.extend_from_slice(FILE_MAGIC);
        out.extend_from_slice(&FILE_VERSION.to_le_bytes());
        out.extend_from_slice(&self.global_seq.to_le_bytes());
        out.extend_from_slice(&(ordered.len() as u32).to_le_bytes());
        for (wrong, entry) in ordered {
            let wrong_bytes = wrong.as_bytes();
            let right_bytes = entry.replacement.as_bytes();
            if wrong_bytes.len() > u16::MAX as usize || right_bytes.len() > u16::MAX as usize {
                continue;
            }
            out.extend_from_slice(&(wrong_bytes.len() as u16).to_le_bytes());
            out.extend_from_slice(wrong_bytes);
            out.extend_from_slice(&(right_bytes.len() as u16).to_le_bytes());
            out.extend_from_slice(right_bytes);
            out.extend_from_slice(&entry.weight.to_le_bytes());
            out.extend_from_slice(&entry.last_seq.to_le_bytes());
        }
        out
    }

    fn parse(bytes: &[u8]) -> Option<(HashMap<String, LearnedEntry>, u64)> {
        if bytes.len() < 20 || &bytes[0..4] != FILE_MAGIC {
            return None;
        }
        let version = u32::from_le_bytes(bytes[4..8].try_into().ok()?);
        if version != FILE_VERSION {
            return None;
        }
        let global_seq = u64::from_le_bytes(bytes[8..16].try_into().ok()?);
        let count = u32::from_le_bytes(bytes[16..20].try_into().ok()?) as usize;
        if count > MAX_LEARNED_WORDS * 4 || count > 10_000 {
            return None;
        }
        let mut offset = 20usize;
        let mut entries = HashMap::with_capacity(count);
        for _ in 0..count {
            if offset + 2 > bytes.len() {
                return None;
            }
            let wrong_len = u16::from_le_bytes(bytes[offset..offset + 2].try_into().ok()?) as usize;
            offset += 2;
            if offset + wrong_len + 2 > bytes.len() {
                return None;
            }
            let wrong = String::from_utf8(bytes[offset..offset + wrong_len].to_vec()).ok()?;
            offset += wrong_len;
            let right_len = u16::from_le_bytes(bytes[offset..offset + 2].try_into().ok()?) as usize;
            offset += 2;
            if offset + right_len + 12 > bytes.len() {
                return None;
            }
            let right = String::from_utf8(bytes[offset..offset + right_len].to_vec()).ok()?;
            offset += right_len;
            let weight = u32::from_le_bytes(bytes[offset..offset + 4].try_into().ok()?);
            offset += 4;
            let last_seq = u64::from_le_bytes(bytes[offset..offset + 8].try_into().ok()?);
            offset += 8;
            if wrong.is_empty() || right.is_empty() {
                continue;
            }
            entries.insert(
                wrong,
                LearnedEntry {
                    replacement: right,
                    weight,
                    last_seq,
                },
            );
        }
        if offset != bytes.len() {
            return None;
        }
        Some((entries, global_seq))
    }

    /// Load the compact binary word list. Corrupt files are ignored safely
    /// without touching the in-memory state.
    pub fn load_from_file<P: AsRef<Path>>(&mut self, path: P) -> bool {
        let bytes = match fs::read(path.as_ref()) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                self.entries.clear();
                self.global_seq = 0;
                self.dirty = false;
                return false;
            }
            Err(_) => return false,
        };
        match Self::parse(&bytes) {
            Some((entries, global_seq)) => {
                self.entries = entries;
                self.global_seq = global_seq;
                self.dirty = false;
                self.reset_state();
                true
            }
            None => false,
        }
    }

    /// Atomically persist the word list (`.tmp` + fsync + rename) when dirty.
    pub fn save_to_file<P: AsRef<Path>>(&mut self, path: P) -> bool {
        if !self.dirty {
            return false;
        }
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                let _ = fs::create_dir_all(parent);
            }
        }
        let temp = path.with_file_name(format!(
            "{}.tmp",
            path.file_name().and_then(|name| name.to_str()).unwrap_or("user_hotwords.bin")
        ));
        let data = self.serialize();
        use std::io::Write;
        let write_result = (|| -> std::io::Result<()> {
            let mut file = fs::File::create(&temp)?;
            file.write_all(&data)?;
            file.sync_all()?;
            Ok(())
        })();
        if write_result.is_err() {
            let _ = fs::remove_file(&temp);
            return false;
        }
        if fs::rename(&temp, path).is_err() {
            let _ = fs::remove_file(&temp);
            return false;
        }
        self.dirty = false;
        true
    }
}

/// Built-in technical/proper-noun hotwords injected into the streaming
/// Zipformer contextual-biasing word list on every platform.
pub const BUILTIN_VOICE_HOTWORDS: &[&str] = &["TSF", "Rust", "Bopomofo", "Conime"];
const MAX_HOTWORD_CHARS: usize = 32;

/// Read the learned correction entries from `user_hotwords.bin` without
/// requiring a dictionary lookup. Corrupt/missing files yield an empty list.
pub fn read_entries_from_file<P: AsRef<Path>>(path: P) -> Vec<VoiceLearnerEntry> {
    let Ok(bytes) = fs::read(path.as_ref()) else {
        return Vec::new();
    };
    let Some((entries, _)) = VoiceCorrectionLearner::parse(&bytes) else {
        return Vec::new();
    };
    let mut ordered: Vec<(String, LearnedEntry)> = entries.into_iter().collect();
    ordered.sort_by(|(wa, ea), (wb, eb)| {
        eb.weight
            .cmp(&ea.weight)
            .then_with(|| eb.last_seq.cmp(&ea.last_seq))
            .then_with(|| wa.cmp(wb))
    });
    ordered
        .into_iter()
        .map(|(wrong, entry)| VoiceLearnerEntry {
            wrong,
            correct: entry.replacement,
            weight: entry.weight,
            last_seq: entry.last_seq,
        })
        .collect()
}

fn sanitize_hotword(word: &str) -> Option<String> {
    let cleaned: String = word
        .trim()
        .chars()
        .filter(|ch| !ch.is_control())
        .collect();
    if cleaned.is_empty() || cleaned.chars().count() > MAX_HOTWORD_CHARS {
        return None;
    }
    if cleaned.contains(':') || cleaned.contains('\n') || cleaned.contains('\r') {
        return None;
    }
    Some(cleaned)
}

/// Build the newline-separated hotword list shared by Android and Windows:
/// built-in technical terms first, followed by deduplicated learned words.
pub fn build_hotwords_text<I>(extra_words: I) -> String
where
    I: IntoIterator<Item = String>,
{
    let mut seen = std::collections::HashSet::new();
    let mut lines = Vec::new();
    for candidate in BUILTIN_VOICE_HOTWORDS
        .iter()
        .map(|word| word.to_string())
        .chain(extra_words.into_iter())
    {
        let Some(clean) = sanitize_hotword(&candidate) else {
            continue;
        };
        if !seen.insert(clean.to_lowercase()) {
            continue;
        }
        lines.push(clean);
        if lines.len() >= 256 {
            break;
        }
    }
    let mut text = lines.join("\n");
    if !text.is_empty() {
        text.push('\n');
    }
    text
}

/// Atomically write the regenerated hotword list (`.tmp` + rename).
pub fn write_hotwords_file<P, I>(path: P, extra_words: I) -> bool
where
    P: AsRef<Path>,
    I: IntoIterator<Item = String>,
{
    let path = path.as_ref();
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            let _ = fs::create_dir_all(parent);
        }
    }
    let data = build_hotwords_text(extra_words);
    let temp = path.with_file_name(format!(
        "{}.tmp",
        path.file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("hotwords.txt")
    ));
    use std::io::Write;
    let result = (|| -> std::io::Result<()> {
        let mut file = fs::File::create(&temp)?;
        file.write_all(data.as_bytes())?;
        file.sync_all()?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
        return false;
    }
    if fs::rename(&temp, path).is_err() {
        let _ = fs::remove_file(&temp);
        return false;
    }
    true
}

/// Normalize the three fuzzy pairs allowed by the correction rules:
/// retroflex/flat initials, front/back nasal finals and lateral/nasal initials.
fn normalize_fuzzy(zhuyin: &str) -> String {
    zhuyin
        .chars()
        .map(|c| match c {
            'ㄓ' => 'ㄗ',
            'ㄔ' => 'ㄘ',
            'ㄕ' => 'ㄙ',
            'ㄥ' => 'ㄣ',
            'ㄋ' => 'ㄌ',
            other => other,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Core;
    use std::path::PathBuf;

    fn load_core() -> Core<'static> {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../app/src/main/assets/conime_core.bin");
        let data = fs::read(&path).expect("read conime_core.bin");
        let leaked: &'static [u8] = Box::leak(data.into_boxed_slice());
        Core::new(leaked).expect("valid core")
    }

    fn learner() -> VoiceCorrectionLearner {
        let core = load_core();
        VoiceCorrectionLearner::from_lookup(core.build_zhuyin_index())
    }

    #[test]
    fn learns_homophone_correction_with_weight_two() {
        let mut l = learner();
        l.on_voice_committed("打开朱茵输入法");
        for _ in 0.."朱茵输入法".chars().count() {
            l.on_backspace();
        }
        l.on_manual_commit("注音输入法");
        l.flush();
        assert_eq!(l.lookup_entry("朱茵"), Some(("注音".to_string(), 2)));
        assert_eq!(l.apply_correction("打开朱茵输入法"), "打开注音输入法");
    }

    #[test]
    fn new_voice_commit_settles_pending_retype() {
        let mut l = learner();
        l.on_voice_committed("打开朱茵输入法");
        for _ in 0.."朱茵输入法".chars().count() {
            l.on_backspace();
        }
        l.on_manual_commit("注音输入法");
        l.on_voice_committed("下一个词");
        assert_eq!(l.lookup_entry("朱茵"), Some(("注音".to_string(), 2)));
    }

    #[test]
    fn typing_after_voice_without_deleting_resets_idle() {
        let mut l = learner();
        l.on_voice_committed("打开朱茵输入法");
        l.on_manual_commit("哈");
        l.on_backspace();
        l.on_manual_commit("注音");
        l.flush();
        assert!(l.is_empty());
    }

    #[test]
    fn backspace_after_timeout_does_not_learn() {
        let mut l = learner();
        let long_ago = Instant::now() - Duration::from_secs(13);
        l.on_voice_committed_at("打开朱茵输入法", long_ago);
        for _ in 0.."朱茵输入法".chars().count() {
            l.on_backspace();
        }
        l.on_manual_commit("注音输入法");
        l.flush();
        assert!(l.is_empty());
    }

    #[test]
    fn non_homophone_requires_two_occurrences() {
        let mut l = learner();
        for _ in 0..2 {
            l.on_voice_committed("open");
            for _ in 0..4 {
                l.on_backspace();
            }
            l.on_manual_commit("word");
            l.flush();
        }
        let (replacement, weight) = l.lookup_entry("open").expect("learned");
        assert_eq!(replacement, "word");
        assert_eq!(weight, 2);
    }

    #[test]
    fn corrects_three_char_fuzzy_homophone_and_two_char_strict() {
        let mut l = learner();
        l.on_voice_committed("红梦系统");
        for _ in 0..4 {
            l.on_backspace();
        }
        l.on_manual_commit("鸿蒙系统");
        l.flush();
        assert_eq!(
            l.lookup_entry("红梦"),
            Some(("鸿蒙".to_string(), 2)),
            "readings: 红={:?} 鸿={:?} 梦={:?} 蒙={:?}",
            l.lookup.get(&'红'),
            l.lookup.get(&'鸿'),
            l.lookup.get(&'梦'),
            l.lookup.get(&'蒙'),
        );
        assert_eq!(l.apply_correction("正在测试红梦系统"), "正在测试鸿蒙系统");

        let mut l2 = learner();
        l2.on_voice_committed("朱茵");
        l2.on_backspace();
        l2.on_backspace();
        l2.on_manual_commit("注音");
        l2.flush();
        assert_eq!(l2.apply_correction("朱茵输入法"), "注音输入法");
        // Tone-only differences (主因 vs 注音) are allowed for 2-char words,
        // but non-homophones such as 注意 must not be rewritten.
        assert_eq!(l2.apply_correction("注意输入法"), "注意输入法");
    }

    #[test]
    fn persistence_roundtrip_and_corrupt_file_safe() {
        let mut l = learner();
        l.on_voice_committed("红梦系统");
        for _ in 0..4 {
            l.on_backspace();
        }
        l.on_manual_commit("鸿蒙系统");
        l.flush();
        let dir = std::env::temp_dir().join(format!(
            "conime_voice_learn_test_{}_{}",
            std::process::id(),
            Instant::now().elapsed().as_nanos()
        ));
        let path = dir.join("user_hotwords.bin");
        assert!(l.save_to_file(&path));
        assert!(!l.save_to_file(&path));

        let mut restored = learner();
        assert!(restored.load_from_file(&path));
        assert_eq!(restored.apply_correction("正在测试红梦系统"), "正在测试鸿蒙系统");

        fs::write(&path, b"not a valid word list at all").unwrap();
        let mut corrupt = learner();
        assert!(!corrupt.load_from_file(&path));
        assert!(corrupt.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn lists_pages_newest_first_and_removes_entry() {
        let mut l = learner();
        l.record_pair("aa", "bb");
        l.record_pair("cc", "dd");
        l.record_pair("ee", "ff");
        let first = l.entries_page(0, 2);
        assert_eq!(first.len(), 2);
        assert_eq!(first[0].wrong, "ee");
        assert_eq!(first[0].correct, "ff");
        assert_eq!(first[0].last_seq, 3);
        assert_eq!(first[1].wrong, "cc");
        let second = l.entries_page(2, 2);
        assert_eq!(second.len(), 1);
        assert_eq!(second[0].wrong, "aa");
        assert!(l.remove_entry("cc"));
        assert!(!l.remove_entry("cc"));
        assert!(l.is_dirty());
        assert_eq!(l.entries_page(0, 10).len(), 2);
    }

    #[test]
    fn capacity_evicts_lowest_weight_then_oldest() {
        let mut l = learner();
        // Insert 300 non-homophone pairs (weight 1), then one more.
        for i in 0..=MAX_LEARNED_WORDS {
            let wrong = format!("aa{}", i);
            let right = format!("bb{}", i);
            l.record_pair(&wrong, &right);
        }
        assert_eq!(l.len(), MAX_LEARNED_WORDS);
        // First inserted has the oldest last_seq and weight 1.
        assert!(l.lookup_entry("aa0").is_none());
        assert!(l.lookup_entry("aa1").is_some());
    }

    #[test]
    fn hotwords_text_includes_builtins_and_learned_words_deduplicated() {
        let text = build_hotwords_text(vec![
            "鸿蒙系统".to_string(),
            "rust".to_string(),
            "  Conime  ".to_string(),
            "bad:score".to_string(),
            "".to_string(),
        ]);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[0], "TSF");
        assert_eq!(lines[1], "Rust");
        assert_eq!(lines[2], "Bopomofo");
        assert_eq!(lines[3], "Conime");
        assert_eq!(lines[4], "鸿蒙系统");
        assert_eq!(lines.len(), 5);
        assert!(!text.contains("bad:score"));
    }

    #[test]
    fn hotwords_file_roundtrip_and_learned_entries_read() {
        let dir = std::env::temp_dir().join(format!(
            "conime_voice_hotwords_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mut l = learner();
        l.record_pair("redmeng", "鸿蒙系统");
        let bin = dir.join("user_hotwords.bin");
        assert!(l.save_to_file(&bin));
        let entries = read_entries_from_file(&bin);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].correct, "鸿蒙系统");
        let hot = dir.join("hotwords.txt");
        assert!(write_hotwords_file(
            &hot,
            entries.iter().map(|entry| entry.correct.clone())
        ));
        let content = fs::read_to_string(&hot).unwrap();
        assert!(content.contains("鸿蒙系统"));
        assert!(content.contains("TSF"));
        assert!(!dir.join("hotwords.txt.tmp").exists());
        let _ = fs::remove_dir_all(&dir);
    }
}
