//! Long-utterance segmentation shared by the Windows and Android chunked
//! commit pipelines.
//!
//! Samples are mono 16 kHz f32 PCM. A segment is flushed on a natural VAD pause
//! (700 ms) or, for continuous speech, at an energy valley inside the
//! 2.7–3.0 s window, with a hard cut at 3.0 s that keeps the last 400 ms as
//! overlap for the next segment. Natural pause cuts are silent boundaries and
//! carry no overlap.

pub const VOICE_SAMPLE_RATE: usize = 16_000;
pub const FRAME_MS: usize = 20;
pub const VAD_PAUSE_MS: u32 = 700;
pub const SOFT_CUT_START_MS: u32 = 2_700;
pub const HARD_CUT_MS: u32 = 3_000;
pub const OVERLAP_MS: usize = 400;
pub const OVERLAP_SAMPLES: usize = VOICE_SAMPLE_RATE * OVERLAP_MS / 1000; // 6400
/// A stopped session must have at least this much new audio beyond the
/// replayed overlap prefix before a trailing chunk is emitted. Shorter tails
/// are just the previous segment's overlap and would otherwise be decoded a
/// second time as spurious extra text after the hotkey is released.
pub const MIN_STOP_TAIL_MS: u32 = 300;
pub const DEFAULT_MAX_SESSION_MS: u64 = 180_000;
/// Short-time RMS below this threshold is treated as a silence valley.
pub const SILENCE_RMS_THRESHOLD: f32 = 0.02;
/// VAD probability at/above which a frame counts as voiced.
pub const VAD_SPEECH_THRESHOLD: f32 = 0.5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlushReason {
    /// Natural pause detected by VAD.
    VadPause,
    /// Continuous speech reached the 2.7 s window and an energy valley was cut.
    MaxDurationSoftCut,
    /// Continuous speech hit the 3.0 s hard limit.
    MaxDurationHardCut,
    /// The user released the hotkey / session stopped.
    SessionStop,
}

impl FlushReason {
    /// Whether the cut was caused by the 3 s limit rather than a natural
    /// sentence boundary.
    pub fn is_forced_cut(self) -> bool {
        matches!(
            self,
            FlushReason::MaxDurationSoftCut | FlushReason::MaxDurationHardCut
        )
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AudioChunk {
    pub pcm: Vec<f32>,
    pub reason: FlushReason,
    /// True for 3 s soft/hard cuts so trailing sentence punctuation is
    /// stripped from the committed text.
    pub is_forced_cut: bool,
    pub duration_ms: u32,
}

impl AudioChunk {
    pub fn len(&self) -> usize {
        self.pcm.len()
    }

    pub fn is_empty(&self) -> bool {
        self.pcm.is_empty()
    }
}

/// Short-time RMS energy of one frame.
pub fn frame_rms(frame: &[f32]) -> f32 {
    if frame.is_empty() {
        return 0.0;
    }
    let sum: f64 = frame
        .iter()
        .map(|&sample| {
            let value = sample.clamp(-1.0, 1.0) as f64;
            value * value
        })
        .sum();
    (sum / frame.len() as f64).sqrt() as f32
}

/// Find the lowest-energy 20 ms frame inside `[search_start_ms, search_end_ms)`
/// and return its starting sample index. Ties keep the earliest frame.
pub fn find_energy_valley(
    pcm: &[f32],
    sample_rate: usize,
    search_start_ms: usize,
    search_end_ms: usize,
) -> usize {
    if pcm.is_empty() || sample_rate == 0 {
        return 0;
    }
    let frame_len = (sample_rate * FRAME_MS / 1000).max(1);
    let total_ms = pcm.len() * 1000 / sample_rate;
    let start_ms = search_start_ms.min(total_ms);
    let end_ms = search_end_ms.max(start_ms).min(total_ms);
    let start = (start_ms * sample_rate / 1000).min(pcm.len());
    let end = (end_ms * sample_rate / 1000).min(pcm.len());
    if end <= start {
        return start;
    }
    let mut best_index = start;
    let mut best_energy = f32::MAX;
    let mut frame_start = start;
    while frame_start < end {
        let frame_end = (frame_start + frame_len).min(end);
        let energy = frame_rms(&pcm[frame_start..frame_end]);
        if energy < best_energy {
            best_energy = energy;
            best_index = frame_start;
        }
        frame_start += frame_len;
    }
    best_index
}

/// Stateful chunk accumulator receiving 16 kHz mono PCM frames and the VAD
/// speech probability for each frame.
pub struct ChunkedAudioAccumulator {
    sample_rate: usize,
    pending_pcm: Vec<f32>,
    silence_duration_ms: u32,
    has_speech: bool,
    /// Sample offset in `pending_pcm` just past the latest voiced sample.
    last_voice_end: usize,
    session_duration_ms: u64,
    max_session_ms: u64,
    next_session_fuse_ms: u64,
    session_limit_reached: bool,
    fuse_flush_pending: bool,
    /// Samples at the start of `pending_pcm` replayed from the previous
    /// segment's overlap; they do not count toward the next 3 s window.
    overlap_prefix_len: usize,
}

impl Default for ChunkedAudioAccumulator {
    fn default() -> Self {
        Self::new()
    }
}

impl ChunkedAudioAccumulator {
    pub fn new() -> Self {
        Self::with_sample_rate(VOICE_SAMPLE_RATE)
    }

    pub fn with_sample_rate(sample_rate: usize) -> Self {
        Self {
            sample_rate: sample_rate.max(1),
            pending_pcm: Vec::new(),
            silence_duration_ms: 0,
            has_speech: false,
            last_voice_end: 0,
            session_duration_ms: 0,
            max_session_ms: DEFAULT_MAX_SESSION_MS,
            next_session_fuse_ms: DEFAULT_MAX_SESSION_MS,
            session_limit_reached: false,
            fuse_flush_pending: false,
            overlap_prefix_len: 0,
        }
    }

    pub fn set_max_session_ms(&mut self, max_session_ms: u64) {
        self.max_session_ms = max_session_ms;
        self.next_session_fuse_ms = max_session_ms;
    }

    pub fn pending_len(&self) -> usize {
        self.pending_pcm.len()
    }

    pub fn pending_duration_ms(&self) -> u32 {
        self.duration_ms(self.pending_pcm.len())
    }

    pub fn silence_duration_ms(&self) -> u32 {
        self.silence_duration_ms
    }

    pub fn has_speech(&self) -> bool {
        self.has_speech
    }

    pub fn session_duration_ms(&self) -> u64 {
        self.session_duration_ms
    }

    pub fn session_limit_reached(&self) -> bool {
        self.session_limit_reached
    }

    pub fn pending_pcm(&self) -> &[f32] {
        &self.pending_pcm
    }

    fn overlap_prefix_len(&self) -> usize {
        self.overlap_prefix_len.min(self.pending_pcm.len())
    }

    fn duration_ms(&self, samples: usize) -> u32 {
        ((samples as u64 * 1000) / self.sample_rate.max(1) as u64) as u32
    }

    fn ms_to_samples(&self, ms: usize) -> usize {
        ms * self.sample_rate / 1000
    }

    fn overlap_samples(&self) -> usize {
        (self.sample_rate * OVERLAP_MS / 1000).min(OVERLAP_SAMPLES)
    }

    /// Feed another PCM chunk with its VAD speech probability. Returns a
    /// flushed chunk when a pause or duration limit is reached.
    pub fn push_frame(&mut self, pcm: &[f32], speech_probability: f32) -> Option<AudioChunk> {
        if pcm.is_empty() {
            return None;
        }
        // Consume input in 20 ms slices so silence timing and cut points stay
        // sample-accurate even when the capture callback delivers large blocks.
        let slice_len = self.ms_to_samples(FRAME_MS).max(1);
        let mut emitted: Option<AudioChunk> = None;
        let mut offset = 0usize;
        while offset < pcm.len() {
            let end = (offset + slice_len).min(pcm.len());
            let slice = &pcm[offset..end];
            offset = end;
            self.session_duration_ms +=
                (slice.len() as u64 * 1000) / self.sample_rate.max(1) as u64;
            // The 180 s fuse is a rolling bound, not a recording stop: flush
            // the current window once and keep accepting audio afterwards.
            let step = self.max_session_ms.max(1);
            while self.session_duration_ms >= self.next_session_fuse_ms {
                self.session_limit_reached = true;
                self.fuse_flush_pending = true;
                self.next_session_fuse_ms = self.next_session_fuse_ms.saturating_add(step);
            }

            let voiced = speech_probability >= VAD_SPEECH_THRESHOLD;
            self.pending_pcm.extend_from_slice(slice);
            if voiced {
                self.has_speech = true;
                self.silence_duration_ms = 0;
                self.last_voice_end = self.pending_pcm.len();
            } else {
                self.silence_duration_ms = self.silence_duration_ms.saturating_add(FRAME_MS as u32);
            }

            if let Some(chunk) = self.maybe_flush() {
                emitted = Some(chunk);
                break;
            }
        }
        emitted
    }

    fn maybe_flush(&mut self) -> Option<AudioChunk> {
        // Natural pause: require some speech and 700 ms of trailing silence.
        // Pause boundaries are silent, so no overlap is replayed.
        if self.has_speech && self.silence_duration_ms >= VAD_PAUSE_MS {
            let end = if self.last_voice_end > 0 {
                self.last_voice_end
            } else {
                self.pending_pcm.len()
            };
            let pcm = self.pending_pcm[..end].to_vec();
            let has_new_audio = end > self.overlap_prefix_len();
            self.reset_pending();
            // After a forced cut the pending buffer starts with the replayed
            // 400 ms overlap. If only silence followed, don't emit a duplicate
            // overlap-only segment.
            if !pcm.is_empty() && has_new_audio {
                return Some(self.make_chunk(pcm, FlushReason::VadPause));
            }
            return None;
        }

        if self.fuse_flush_pending {
            self.fuse_flush_pending = false;
            if !self.pending_pcm.is_empty() {
                let cut = self.pending_pcm.len();
                return Some(self.flush_forced_cut(cut, FlushReason::MaxDurationHardCut));
            }
        }

        let prefix = self.overlap_prefix_len();
        let content_len = self.pending_pcm.len() - prefix;
        let pending_ms = self.duration_ms(content_len);
        if pending_ms >= SOFT_CUT_START_MS {
            let scan_end_ms = pending_ms.min(HARD_CUT_MS);
            let valley = prefix
                + find_energy_valley(
                    &self.pending_pcm[prefix..],
                    self.sample_rate,
                    SOFT_CUT_START_MS as usize,
                    scan_end_ms as usize,
                );
            let frame_len = self.ms_to_samples(FRAME_MS).max(1);
            let valley_in_range = valley < self.pending_pcm.len();
            let frame_end = (valley + frame_len).min(self.pending_pcm.len());
            let valley_rms = if valley_in_range && frame_end > valley {
                frame_rms(&self.pending_pcm[valley..frame_end])
            } else {
                f32::MAX
            };

            if valley_rms < SILENCE_RMS_THRESHOLD
                && valley >= prefix + self.ms_to_samples(SOFT_CUT_START_MS as usize)
            {
                let cut = valley.max(1);
                return Some(self.flush_forced_cut(cut, FlushReason::MaxDurationSoftCut));
            }

            if pending_ms >= HARD_CUT_MS {
                let raw_cut = (prefix + self.ms_to_samples(HARD_CUT_MS as usize))
                    .min(self.pending_pcm.len());
                return Some(self.flush_forced_cut(raw_cut, FlushReason::MaxDurationHardCut));
            }
        }
        None
    }

    /// Flush a forced cut and keep the last 400 ms before the cut as the
    /// prefix of the next segment so a syllable straddling the boundary stays
    /// intact.
    fn flush_forced_cut(&mut self, cut_index: usize, reason: FlushReason) -> AudioChunk {
        let cut = cut_index.clamp(1, self.pending_pcm.len());
        let overlap = self.overlap_samples().min(cut);
        let pcm = self.pending_pcm[..cut].to_vec();
        let rest = self.pending_pcm[cut - overlap..].to_vec();
        self.pending_pcm = rest;
        self.overlap_prefix_len = overlap;
        self.silence_duration_ms = 0;
        self.last_voice_end = self.pending_pcm.len();
        self.has_speech = true;
        self.make_chunk(pcm, reason)
    }

    /// Flush whatever is buffered because the user released the hotkey.
    /// Trailing-only silence after a pause is discarded rather than sent to
    /// the recognizer as a meaningless final segment.
    pub fn flush_session_stop(&mut self) -> Option<AudioChunk> {
        self.flush_session_stop_with_post_roll(0)
    }

    /// Same as [`Self::flush_session_stop`], but `post_roll_samples` trailing
    /// samples captured after the hotkey release are ignored when deciding
    /// whether the tail contains new speech. Background noise during the
    /// post-roll must not turn a replayed overlap-only prefix into an extra
    /// committed segment.
    pub fn flush_session_stop_with_post_roll(
        &mut self,
        post_roll_samples: usize,
    ) -> Option<AudioChunk> {
        if self.pending_pcm.is_empty() || (!self.has_speech && self.last_voice_end == 0) {
            self.reset_pending();
            return None;
        }
        let end = if self.last_voice_end > 0 && self.last_voice_end < self.pending_pcm.len() {
            self.last_voice_end
        } else {
            self.pending_pcm.len()
        };
        let overlap_prefix = self.overlap_prefix_len();
        let new_audio_end = if overlap_prefix > 0 {
            let pre_post_roll = self.pending_pcm.len().saturating_sub(post_roll_samples);
            end.min(pre_post_roll.max(overlap_prefix))
        } else {
            end
        };
        let new_audio = new_audio_end.saturating_sub(overlap_prefix);
        let min_tail = self.ms_to_samples(MIN_STOP_TAIL_MS as usize);
        let too_short_tail = overlap_prefix > 0 && new_audio < min_tail;
        let pcm = self.pending_pcm[..end].to_vec();
        self.reset_pending();
        if pcm.is_empty() || new_audio == 0 || too_short_tail {
            None
        } else {
            Some(self.make_chunk(pcm, FlushReason::SessionStop))
        }
    }

    /// Explicit flush with a chosen reason (used by cancellation/limit paths).
    pub fn flush(&mut self, reason: FlushReason) -> Option<AudioChunk> {
        if self.pending_pcm.is_empty() {
            return None;
        }
        let pcm = std::mem::take(&mut self.pending_pcm);
        self.reset_pending();
        Some(self.make_chunk(pcm, reason))
    }

    pub fn reset(&mut self) {
        self.reset_pending();
        self.session_duration_ms = 0;
        self.session_limit_reached = false;
        self.fuse_flush_pending = false;
        self.next_session_fuse_ms = self.max_session_ms;
    }

    fn reset_pending(&mut self) {
        self.pending_pcm.clear();
        self.silence_duration_ms = 0;
        self.has_speech = false;
        self.last_voice_end = 0;
        self.overlap_prefix_len = 0;
    }

    fn make_chunk(&self, pcm: Vec<f32>, reason: FlushReason) -> AudioChunk {
        AudioChunk {
            duration_ms: self.duration_ms(pcm.len()),
            pcm,
            reason,
            is_forced_cut: reason.is_forced_cut(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(len: usize, freq_hz: f32, amplitude: f32) -> Vec<f32> {
        (0..len)
            .map(|i| {
                let t = i as f32 / VOICE_SAMPLE_RATE as f32;
                (2.0 * std::f32::consts::PI * freq_hz * t).sin() * amplitude
            })
            .collect()
    }

    #[test]
    fn energy_valley_finds_silence_in_continuous_speech() {
        let mut pcm = sine(VOICE_SAMPLE_RATE * 3, 200.0, 0.3);
        let valley_start = VOICE_SAMPLE_RATE * 285 / 100; // 2.85 s
        let valley_len = VOICE_SAMPLE_RATE * 100 / 1000; // 100 ms
        for sample in &mut pcm[valley_start..valley_start + valley_len] {
            *sample = 0.0;
        }
        let index = find_energy_valley(&pcm, VOICE_SAMPLE_RATE, 2_700, 3_000);
        assert!(
            index >= valley_start && index < valley_start + valley_len,
            "index={index} expected in {}..{}",
            valley_start,
            valley_start + valley_len
        );
    }

    #[test]
    fn energy_valley_on_pure_sine_stays_inside_search_window() {
        let pcm = sine(VOICE_SAMPLE_RATE * 3, 200.0, 0.3);
        let index = find_energy_valley(&pcm, VOICE_SAMPLE_RATE, 2_700, 3_000);
        let frame_len = VOICE_SAMPLE_RATE * FRAME_MS / 1000;
        let window_start = VOICE_SAMPLE_RATE * 2_700 / 1000;
        assert!(index >= window_start);
        assert!(index < VOICE_SAMPLE_RATE * 3);
        assert_eq!((index - window_start) % frame_len, 0);
    }

    #[test]
    fn hard_cut_keeps_exact_400ms_overlap() {
        assert_eq!(OVERLAP_SAMPLES, 6_400);
        let mut acc = ChunkedAudioAccumulator::new();
        let frame = sine(VOICE_SAMPLE_RATE * FRAME_MS / 1000, 200.0, 0.3);
        let mut emitted = None;
        for _ in 0..(HARD_CUT_MS / FRAME_MS as u32 + 1) {
            if let Some(chunk) = acc.push_frame(&frame, 1.0) {
                emitted = Some(chunk);
                break;
            }
        }
        let chunk = emitted.expect("hard cut chunk");
        assert_eq!(chunk.reason, FlushReason::MaxDurationHardCut);
        assert!(chunk.is_forced_cut);
        assert_eq!(acc.pending_len(), OVERLAP_SAMPLES);
        assert_eq!(chunk.pcm.len(), VOICE_SAMPLE_RATE * 3);
        assert_eq!(chunk.duration_ms, 3_000);
        // The retained overlap equals the tail of the emitted chunk.
        assert_eq!(
            &acc.pending_pcm()[..OVERLAP_SAMPLES],
            &chunk.pcm[chunk.pcm.len() - OVERLAP_SAMPLES..]
        );
    }

    #[test]
    fn soft_cut_prefers_low_energy_valley() {
        let mut acc = ChunkedAudioAccumulator::new();
        let frame_len = VOICE_SAMPLE_RATE * FRAME_MS / 1000;
        let mut chunk = None;
        // 2.7 s loud, 0.1 s quiet valley, then loud again.
        for index in 0..600u32 {
            let quiet = index >= 135 && index < 140;
            let frame = if quiet {
                vec![0.0f32; frame_len]
            } else {
                sine(frame_len, 200.0, 0.3)
            };
            if let Some(out) = acc.push_frame(&frame, 1.0) {
                chunk = Some(out);
                break;
            }
        }
        let chunk = chunk.expect("soft cut chunk");
        assert_eq!(chunk.reason, FlushReason::MaxDurationSoftCut);
        assert!(chunk.is_forced_cut);
        assert!(chunk.duration_ms >= SOFT_CUT_START_MS);
        assert!(chunk.duration_ms < HARD_CUT_MS);
        // The next pending segment replays the last 400 ms before the cut.
        assert!(acc.pending_len() >= OVERLAP_SAMPLES);
        let tail_start = chunk.pcm.len() - OVERLAP_SAMPLES.min(chunk.pcm.len());
        assert_eq!(
            &acc.pending_pcm()[..OVERLAP_SAMPLES.min(chunk.pcm.len())],
            &chunk.pcm[tail_start..]
        );
    }

    #[test]
    fn overlap_only_tail_after_forced_cut_is_discarded() {
        let mut acc = ChunkedAudioAccumulator::new();
        let frame_len = VOICE_SAMPLE_RATE * FRAME_MS / 1000;
        let speech = sine(frame_len, 200.0, 0.3);
        let silence = vec![0.0f32; frame_len];
        let mut forced = None;
        for _ in 0..(HARD_CUT_MS / FRAME_MS as u32 + 1) {
            if let Some(chunk) = acc.push_frame(&speech, 1.0) {
                forced = Some(chunk);
                break;
            }
        }
        assert!(forced.is_some());
        assert_eq!(acc.pending_len(), OVERLAP_SAMPLES);
        // Trailing silence must not flush the replayed overlap as a duplicate.
        for _ in 0..50 {
            assert!(acc.push_frame(&silence, 0.0).is_none());
        }
        assert!(acc.flush_session_stop().is_none());
        assert_eq!(acc.pending_len(), 0);
    }

    #[test]
    fn short_tail_after_forced_cut_is_not_committed_as_extra_segment() {
        let frame_len = VOICE_SAMPLE_RATE * FRAME_MS / 1000;
        let speech = sine(frame_len, 200.0, 0.3);
        // 300 ms post-roll captures: 15 frames at 20 ms.
        let post_roll_samples = VOICE_SAMPLE_RATE * 300 / 1000;
        let make_cut = || {
            let mut acc = ChunkedAudioAccumulator::new();
            let mut cut = None;
            for _ in 0..(HARD_CUT_MS / FRAME_MS as u32 + 1) {
                if let Some(chunk) = acc.push_frame(&speech, 1.0) {
                    cut = Some(chunk);
                    break;
                }
            }
            assert!(cut.is_some());
            assert_eq!(acc.pending_len(), OVERLAP_SAMPLES);
            acc
        };

        // Only 200 ms of new speech after the hard cut, followed by 300 ms of
        // voiced post-roll noise that extends last_voice_end: must be dropped.
        let mut short = make_cut();
        for _ in 0..10 {
            assert!(short.push_frame(&speech, 1.0).is_none());
        }
        for _ in 0..15 {
            assert!(short.push_frame(&speech, 1.0).is_none());
        }
        assert!(
            short
                .flush_session_stop_with_post_roll(post_roll_samples)
                .is_none(),
            "overlap-dominated tail must not become an extra segment"
        );
        assert_eq!(short.pending_len(), 0);

        // 300 ms (the minimum tail) of new speech after the cut plus post-roll
        // noise: kept as the real final tail.
        let mut enough = make_cut();
        for _ in 0..15 {
            assert!(enough.push_frame(&speech, 1.0).is_none());
        }
        for _ in 0..15 {
            assert!(enough.push_frame(&speech, 1.0).is_none());
        }
        let tail = enough
            .flush_session_stop_with_post_roll(post_roll_samples)
            .expect("real tail should be committed");
        assert_eq!(tail.reason, FlushReason::SessionStop);
        assert!(!tail.is_forced_cut);
        assert_eq!(
            tail.pcm.len(),
            OVERLAP_SAMPLES + VOICE_SAMPLE_RATE * 600 / 1000
        );
    }

    #[test]
    fn natural_pause_flushes_after_700ms_silence() {
        let mut acc = ChunkedAudioAccumulator::new();
        let frame_len = VOICE_SAMPLE_RATE * FRAME_MS / 1000;
        let speech = sine(frame_len, 200.0, 0.3);
        for _ in 0..100 {
            assert!(acc.push_frame(&speech, 0.9).is_none());
        }
        assert!(acc.has_speech());
        let silence = vec![0.0f32; frame_len];
        let mut chunk = None;
        for index in 0..200u32 {
            if let Some(out) = acc.push_frame(&silence, 0.0) {
                assert_eq!(out.reason, FlushReason::VadPause);
                assert!(!out.is_forced_cut);
                chunk = Some(out);
                assert!(index >= VAD_PAUSE_MS / FRAME_MS as u32 - 1);
                break;
            }
        }
        assert!(chunk.is_some());
    }

    #[test]
    fn twenty_five_second_continuous_stream_yields_nine_chunks() {
        let mut acc = ChunkedAudioAccumulator::new();
        let frame_len = VOICE_SAMPLE_RATE * FRAME_MS / 1000;
        let frame = sine(frame_len, 200.0, 0.3);
        let mut chunks = Vec::new();
        for _ in 0..(25_000 / FRAME_MS as u32) {
            if let Some(chunk) = acc.push_frame(&frame, 1.0) {
                chunks.push(chunk);
            }
        }
        if let Some(chunk) = acc.flush_session_stop() {
            chunks.push(chunk);
        }
        assert_eq!(chunks.len(), 9, "durations={:?}", chunks.iter().map(|c| c.duration_ms).collect::<Vec<_>>());
        let total: u32 = chunks.iter().map(|c| c.duration_ms).sum();
        // Eight 400 ms overlaps are replayed across boundaries while the
        // transcript cut cadence stays at every 3 s of new audio.
        assert!(total >= 28_000 && total <= 28_400, "total={total}");
        assert!(chunks[..8]
            .iter()
            .all(|c| c.reason == FlushReason::MaxDurationHardCut));
        assert_eq!(chunks[8].reason, FlushReason::SessionStop);
        assert!(chunks[0].duration_ms >= 3_000 && chunks[0].duration_ms <= 3_060);
        assert!(chunks[1..8]
            .iter()
            .all(|c| c.duration_ms >= 3_350 && c.duration_ms <= 3_460));
        assert!(chunks[8].duration_ms >= 1_350 && chunks[8].duration_ms <= 1_450);
        assert!(acc.pending_len() == 0);
        assert!(acc.pending_pcm().is_empty());
    }

    #[test]
    fn session_fuse_rolls_over_without_stopping_capture() {
        let mut acc = ChunkedAudioAccumulator::new();
        acc.set_max_session_ms(1_000);
        let frame_len = VOICE_SAMPLE_RATE * FRAME_MS / 1000;
        let frame = sine(frame_len, 200.0, 0.3);
        let mut chunks = Vec::new();
        for _ in 0..200 {
            if let Some(chunk) = acc.push_frame(&frame, 1.0) {
                chunks.push(chunk);
            }
        }
        assert!(acc.session_limit_reached());
        assert!(chunks.len() >= 4, "chunks={}", chunks.len());
        assert!(chunks
            .iter()
            .all(|c| c.reason == FlushReason::MaxDurationHardCut));
        let accepted: usize = chunks.iter().map(|c| c.pcm.len()).sum();
        assert!(accepted > VOICE_SAMPLE_RATE * 4, "accepted={accepted}");
        // Keep speaking past the fuse: audio must still be sliced.
        for _ in 0..100 {
            if let Some(chunk) = acc.push_frame(&frame, 1.0) {
                chunks.push(chunk);
            }
        }
        assert!(chunks.len() >= 6, "chunks={}", chunks.len());
        assert!(acc.pending_len() > 0);
    }
}
