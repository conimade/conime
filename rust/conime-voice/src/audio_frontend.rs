//! Microphone capture front-end: pre-roll/post-roll ring state machine and
//! speech segment extraction shared by the Windows voice daemon.
//!
//! Samples are mono 16 kHz f32 PCM. 300 ms is 4800 samples.

pub const VOICE_SAMPLE_RATE: usize = 16_000;
pub const PRE_ROLL_SAMPLES: usize = (VOICE_SAMPLE_RATE * 300) / 1000;
pub const POST_ROLL_SAMPLES: usize = (VOICE_SAMPLE_RATE * 300) / 1000;
pub const MIN_HOLD_SAMPLES: usize = (VOICE_SAMPLE_RATE * 250) / 1000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VoiceCaptureState {
    PreRolling,
    Recording,
    PostRolling,
}

#[derive(Debug, Default, PartialEq)]
pub struct PushOutcome {
    /// New audio that belongs to the current utterance and should be fed to
    /// the streaming recognizer.
    pub stream_samples: Vec<f32>,
    /// Present when the post-roll window just completed. Contains the whole
    /// utterance: pre-roll + held audio + post-roll.
    pub completed: Option<Vec<f32>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopOutcome {
    /// A tap shorter than 250 ms (or stop while idle). The utterance is
    /// discarded and no recognition should run.
    Discarded,
    /// Keep capturing until the remaining post-roll samples have arrived.
    PostRolling { remaining: usize },
}

pub struct VoiceCapturePipeline {
    pre_roll_enabled: bool,
    state: VoiceCaptureState,
    ring: Vec<f32>,
    ring_len: usize,
    ring_next: usize,
    session: Vec<f32>,
    hold_samples: usize,
    post_remaining: usize,
}

impl Default for VoiceCapturePipeline {
    fn default() -> Self {
        Self::new()
    }
}

impl VoiceCapturePipeline {
    pub fn new() -> Self {
        Self {
            pre_roll_enabled: false,
            state: VoiceCaptureState::PreRolling,
            ring: Vec::new(),
            ring_len: 0,
            ring_next: 0,
            session: Vec::new(),
            hold_samples: 0,
            post_remaining: 0,
        }
    }

    pub fn state(&self) -> VoiceCaptureState {
        self.state
    }

    pub fn pre_roll_enabled(&self) -> bool {
        self.pre_roll_enabled
    }

    pub fn pre_roll_len(&self) -> usize {
        self.ring_len
    }

    pub fn hold_samples(&self) -> usize {
        self.hold_samples
    }

    pub fn post_remaining(&self) -> usize {
        self.post_remaining
    }

    pub fn session_audio(&self) -> &[f32] {
        &self.session
    }

    /// Enable/disable pre-roll capture. Disabling clears the pre-roll so no
    /// microphone audio is retained after focus loss.
    pub fn set_pre_roll_enabled(&mut self, enabled: bool) {
        if self.pre_roll_enabled == enabled {
            if !enabled {
                self.clear_ring();
            }
            return;
        }
        self.pre_roll_enabled = enabled;
        self.clear_ring();
        if enabled {
            self.ring = vec![0.0; PRE_ROLL_SAMPLES];
            self.state = VoiceCaptureState::PreRolling;
        }
    }

    fn clear_ring(&mut self) {
        self.ring_len = 0;
        self.ring_next = 0;
        if self.ring.len() != PRE_ROLL_SAMPLES {
            if self.pre_roll_enabled {
                self.ring.resize(PRE_ROLL_SAMPLES, 0.0);
            } else {
                self.ring.clear();
            }
        }
    }

    fn ensure_ring(&mut self) {
        if self.pre_roll_enabled && self.ring.len() != PRE_ROLL_SAMPLES {
            self.ring.resize(PRE_ROLL_SAMPLES, 0.0);
        }
    }

    fn push_ring(&mut self, samples: &[f32]) {
        if !self.pre_roll_enabled {
            return;
        }
        self.ensure_ring();
        for &sample in samples {
            self.ring[self.ring_next] = sample;
            self.ring_next += 1;
            if self.ring_next >= PRE_ROLL_SAMPLES {
                self.ring_next = 0;
            }
            if self.ring_len < PRE_ROLL_SAMPLES {
                self.ring_len += 1;
            }
        }
    }

    fn ring_snapshot(&self) -> Vec<f32> {
        if !self.pre_roll_enabled || self.ring_len == 0 {
            return Vec::new();
        }
        let mut out = Vec::with_capacity(self.ring_len);
        if self.ring_len < PRE_ROLL_SAMPLES {
            out.extend_from_slice(&self.ring[..self.ring_len]);
        } else {
            out.extend_from_slice(&self.ring[self.ring_next..]);
            out.extend_from_slice(&self.ring[..self.ring_next]);
        }
        out
    }

    /// Reset the active utterance and return to PreRolling. Pre-roll stays
    /// enabled/disabled as configured, but its ring is cleared.
    pub fn reset(&mut self) {
        self.state = VoiceCaptureState::PreRolling;
        self.session.clear();
        self.hold_samples = 0;
        self.post_remaining = 0;
        self.ring_len = 0;
        self.ring_next = 0;
        self.ensure_ring();
    }

    /// Begin a dictation utterance. Returns all available pre-roll samples
    /// (oldest first) that must be prepended to the stream.
    pub fn begin_session(&mut self) -> Vec<f32> {
        if self.state != VoiceCaptureState::PreRolling {
            return Vec::new();
        }
        let pre_roll = self.ring_snapshot();
        self.ring_len = 0;
        self.ring_next = 0;
        self.session.clear();
        self.session.extend_from_slice(&pre_roll);
        self.hold_samples = 0;
        self.post_remaining = 0;
        self.state = VoiceCaptureState::Recording;
        pre_roll
    }

    /// Feed one microphone chunk. While idle it refreshes the pre-roll ring;
    /// while recording/post-rolling it appends to the session and reports
    /// which samples should go to the streaming recognizer.
    pub fn push(&mut self, samples: &[f32]) -> PushOutcome {
        if samples.is_empty() {
            return PushOutcome::default();
        }
        match self.state {
            VoiceCaptureState::PreRolling => {
                self.push_ring(samples);
                PushOutcome::default()
            }
            VoiceCaptureState::Recording => {
                self.session.extend_from_slice(samples);
                self.hold_samples += samples.len();
                PushOutcome {
                    stream_samples: samples.to_vec(),
                    completed: None,
                }
            }
            VoiceCaptureState::PostRolling => {
                let take = samples.len().min(self.post_remaining);
                let tail = &samples[..take];
                self.session.extend_from_slice(tail);
                self.post_remaining -= take;
                let stream_samples = tail.to_vec();
                if self.post_remaining == 0 {
                    let completed = std::mem::take(&mut self.session);
                    let leftover = &samples[take..];
                    self.hold_samples = 0;
                    self.state = VoiceCaptureState::PreRolling;
                    self.ring_len = 0;
                    self.ring_next = 0;
                    self.ensure_ring();
                    self.push_ring(leftover);
                    PushOutcome {
                        stream_samples,
                        completed: Some(completed),
                    }
                } else {
                    PushOutcome {
                        stream_samples,
                        completed: None,
                    }
                }
            }
        }
    }

    /// Called when the hotkey is released. Short taps (< 250 ms held) are
    /// discarded immediately; otherwise the pipeline waits for 300 ms of
    /// post-roll audio before producing the complete utterance.
    pub fn stop_voice(&mut self) -> StopOutcome {
        match self.state {
            VoiceCaptureState::PreRolling => StopOutcome::Discarded,
            VoiceCaptureState::Recording => {
                if self.hold_samples < MIN_HOLD_SAMPLES {
                    self.reset();
                    StopOutcome::Discarded
                } else {
                    self.state = VoiceCaptureState::PostRolling;
                    self.post_remaining = POST_ROLL_SAMPLES;
                    StopOutcome::PostRolling {
                        remaining: self.post_remaining,
                    }
                }
            }
            VoiceCaptureState::PostRolling => StopOutcome::PostRolling {
                remaining: self.post_remaining,
            },
        }
    }
}

/// Collect speech segments from Silero VAD for the complete utterance.
/// Returns None when no speech was detected so the caller must not feed
/// background noise into the offline recognizer.
pub fn extract_speech_segments(
    vad: &sherpa_onnx::VoiceActivityDetector,
    samples: &[f32],
) -> Option<Vec<f32>> {
    if samples.is_empty() {
        return None;
    }
    vad.reset();
    // Feed small windows; the detector itself keeps the internal state.
    for chunk in samples.chunks(512) {
        vad.accept_waveform(chunk);
    }
    vad.flush();
    let mut speech = Vec::new();
    while let Some(segment) = vad.front() {
        if segment.n() > 0 {
            speech.extend_from_slice(segment.samples());
        }
        vad.pop();
    }
    vad.clear();
    vad.reset();
    if speech.is_empty() {
        None
    } else {
        Some(speech)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seq(start: usize, len: usize) -> Vec<f32> {
        (0..len).map(|i| (start + i) as f32).collect()
    }

    #[test]
    fn pre_roll_ring_overflows_keeping_latest_in_order() {
        let mut pipeline = VoiceCapturePipeline::new();
        pipeline.set_pre_roll_enabled(true);
        pipeline.push(&seq(0, 6000));
        assert_eq!(pipeline.pre_roll_len(), PRE_ROLL_SAMPLES);
        let pre = pipeline.begin_session();
        assert_eq!(pre.len(), PRE_ROLL_SAMPLES);
        assert_eq!(pre[0], 1200.0);
        assert_eq!(*pre.last().unwrap(), 5999.0);
        assert_eq!(pipeline.state(), VoiceCaptureState::Recording);
    }

    #[test]
    fn concatenates_pre_roll_hold_and_post_roll() {
        let mut pipeline = VoiceCapturePipeline::new();
        pipeline.set_pre_roll_enabled(true);
        pipeline.push(&seq(0, PRE_ROLL_SAMPLES));
        let pre = pipeline.begin_session();
        assert_eq!(pre.len(), PRE_ROLL_SAMPLES);

        let hold = seq(10_000, 8_000);
        let outcome = pipeline.push(&hold);
        assert_eq!(outcome.stream_samples, hold);
        assert!(outcome.completed.is_none());
        assert_eq!(pipeline.hold_samples(), 8_000);
        assert_eq!(
            pipeline.stop_voice(),
            StopOutcome::PostRolling {
                remaining: POST_ROLL_SAMPLES
            }
        );

        let tail = seq(20_000, POST_ROLL_SAMPLES);
        let outcome = pipeline.push(&tail);
        assert_eq!(outcome.stream_samples, tail);
        let completed = outcome.completed.expect("post-roll completion");
        assert_eq!(
            completed.len(),
            PRE_ROLL_SAMPLES + 8_000 + POST_ROLL_SAMPLES
        );
        assert_eq!(completed[0], 0.0);
        assert_eq!(completed[PRE_ROLL_SAMPLES], 10_000.0);
        assert_eq!(completed[PRE_ROLL_SAMPLES + 8_000], 20_000.0);
        assert_eq!(pipeline.state(), VoiceCaptureState::PreRolling);
    }

    #[test]
    fn short_tap_below_250ms_is_discarded() {
        let mut pipeline = VoiceCapturePipeline::new();
        pipeline.set_pre_roll_enabled(true);
        pipeline.push(&seq(0, PRE_ROLL_SAMPLES));
        let _ = pipeline.begin_session();
        pipeline.push(&seq(100, MIN_HOLD_SAMPLES - 1));
        assert_eq!(pipeline.stop_voice(), StopOutcome::Discarded);
        assert_eq!(pipeline.state(), VoiceCaptureState::PreRolling);
        assert!(pipeline.session_audio().is_empty());

        // Exactly 250 ms is accepted.
        let _ = pipeline.begin_session();
        pipeline.push(&seq(200, MIN_HOLD_SAMPLES));
        assert_eq!(
            pipeline.stop_voice(),
            StopOutcome::PostRolling {
                remaining: POST_ROLL_SAMPLES
            }
        );
    }

    #[test]
    fn post_roll_split_across_chunks_and_leftover_refills_pre_roll() {
        let mut pipeline = VoiceCapturePipeline::new();
        pipeline.set_pre_roll_enabled(true);
        let _ = pipeline.begin_session();
        pipeline.push(&seq(0, 6_000));
        assert_eq!(
            pipeline.stop_voice(),
            StopOutcome::PostRolling {
                remaining: POST_ROLL_SAMPLES
            }
        );

        let first = seq(30_000, 2_000);
        let out = pipeline.push(&first);
        assert!(out.completed.is_none());
        assert_eq!(
            pipeline.state(),
            VoiceCaptureState::PostRolling
        );

        // 2800 tail samples plus 150 samples that belong to the next pre-roll.
        let mut second = seq(32_000, 2_800);
        second.extend(seq(40_000, 150));
        let out = pipeline.push(&second);
        assert_eq!(out.stream_samples, seq(32_000, 2_800));
        let completed = out.completed.expect("completed at exact tail");
        assert_eq!(completed.len(), 6_000 + POST_ROLL_SAMPLES);
        assert_eq!(pipeline.state(), VoiceCaptureState::PreRolling);
        assert_eq!(pipeline.pre_roll_len(), 150);
        let next_pre = pipeline.begin_session();
        assert_eq!(next_pre, seq(40_000, 150));
    }

    #[test]
    fn disabled_pre_roll_retains_no_audio_while_idle() {
        let mut pipeline = VoiceCapturePipeline::new();
        pipeline.push(&seq(0, 2_000));
        assert_eq!(pipeline.pre_roll_len(), 0);
        assert!(pipeline.begin_session().is_empty());
        pipeline.set_pre_roll_enabled(true);
        pipeline.push(&seq(5, 100));
        pipeline.set_pre_roll_enabled(false);
        assert_eq!(pipeline.pre_roll_len(), 0);
        assert!(pipeline.begin_session().is_empty());
    }
}
