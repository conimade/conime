//! Windows voice daemon: microphone capture, streaming Zipformer previews,
//! Silero VAD, SenseVoice finalisation, startup model preloading and resident
//! model retention while voice input remains enabled.
//!
//! This module is linked only into `conime-tray`; the TSF implementation DLL
//! talks to it through the named pipe in `conime-voice-protocol`.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use conime_core::{
    clean_voice_segment, merge_segment_overlap, read_entries_from_file, write_hotwords_file, Core,
};
use conime_voice_protocol::{
    Command, PipeEvent, PipeServer, ScriptMode, StartOptions, VoiceError, VoiceEvent, VoiceState,
    DEFAULT_PIPE_NAME,
};
use sherpa_onnx::{
    OfflineRecognizer, OfflineRecognizerConfig, OfflineSenseVoiceModelConfig, OnlineRecognizer,
    OnlineRecognizerConfig, OnlineTransducerModelConfig, SileroVadModelConfig, VadModelConfig,
    VoiceActivityDetector,
};

use crate::audio_capture::{AudioBackend, AudioCapture};
use crate::audio_frontend::{
    extract_speech_segments, VoiceCapturePipeline, VoiceCaptureState, StopOutcome,
    POST_ROLL_SAMPLES, VOICE_SAMPLE_RATE,
};
use crate::segmenter::{frame_rms, AudioChunk, ChunkedAudioAccumulator, FlushReason};

const LOOP_TICK: Duration = Duration::from_millis(5);
const LEVEL_EMIT_INTERVAL: Duration = Duration::from_millis(60);
/// Maximum microphone chunks folded into one daemon tick (32 × ~10 ms).
/// Keeping each tick bounded lets control commands and pipe broadcasts stay
/// responsive even under a burst of captured audio, without dropping samples.
const MAX_AUDIO_BATCH: usize = 32;
/// Bounded SenseVoice queue capacity and backlog at which the daemon degrades
/// to the streaming fallback text instead of queueing more audio.
pub const CHUNK_QUEUE_CAPACITY: usize = 3;
pub const BACKLOG_DEGRADE_THRESHOLD: usize = 2;
/// Frames quieter than this RMS are treated as silence by the lightweight
/// online VAD proxy feeding the accumulator.
const ONLINE_SPEECH_RMS_THRESHOLD: f32 = 0.005;

#[derive(Default)]
pub struct ModelStats {
    loaded: AtomicBool,
    load_count: AtomicU64,
    unload_count: AtomicU64,
}

impl ModelStats {
    pub fn loaded(&self) -> bool {
        self.loaded.load(Ordering::SeqCst)
    }

    pub fn load_count(&self) -> u64 {
        self.load_count.load(Ordering::SeqCst)
    }

    pub fn unload_count(&self) -> u64 {
        self.unload_count.load(Ordering::SeqCst)
    }
}

pub struct DaemonConfig {
    pub assets_root: PathBuf,
    /// `None` keeps the loaded models resident for the daemon's whole life;
    /// `Some` is only used by tests to exercise explicit idle release.
    pub unload_after_idle: Option<Duration>,
    pub audio: AudioBackend,
    /// Dynamic enable flag; settings can be toggled while the tray lives.
    pub enabled: Arc<dyn Fn() -> bool + Send + Sync>,
}

impl DaemonConfig {
    pub fn new(assets_root: PathBuf, audio: AudioBackend) -> Self {
        Self {
            assets_root,
            unload_after_idle: None,
            audio,
            enabled: Arc::new(|| true),
        }
    }
}

#[derive(Clone)]
pub struct DaemonSender {
    tx: Sender<DaemonMsg>,
}

impl DaemonSender {
    pub fn send_command(&self, command: Command) -> bool {
        self.tx.send(DaemonMsg::Command(command)).is_ok()
    }

    pub fn start(&self, options: StartOptions) -> bool {
        self.send_command(Command::Start(options))
    }

    pub fn stop(&self) -> bool {
        self.send_command(Command::Stop)
    }

    /// Flush the last in-progress segment and end the session. The engine
    /// drains queued SenseVoice chunks, emits the remaining `SegmentCommit`
    /// events and only then sends `Final` + `State(Idle)`.
    pub fn flush_and_stop(&self) -> bool {
        self.send_command(Command::Stop)
    }

    pub fn cancel(&self) -> bool {
        self.send_command(Command::Cancel)
    }

    pub fn focus(&self, focused: bool) -> bool {
        self.send_command(Command::Focus(focused))
    }

    /// Load the speech models ahead of the first hotkey press.
    pub fn preload(&self) -> bool {
        self.tx.send(DaemonMsg::Preload).is_ok()
    }

    /// Release resident models (used when voice input is disabled).
    pub fn release_models(&self) -> bool {
        self.tx.send(DaemonMsg::ReleaseModels).is_ok()
    }
}

enum DaemonMsg {
    Command(Command),
    Preload,
    ReleaseModels,
    ModelsLoaded {
        result: Option<Arc<RecognizerSet>>,
    },
    SegmentReady {
        generation: u64,
        seq: u64,
        result: Result<String, VoiceError>,
        final_chunk: bool,
        was_forced_cut: bool,
    },
    WorkerDrained {
        generation: u64,
    },
    Shutdown,
}

pub struct VoiceDaemon {
    sender: DaemonSender,
    stats: Arc<ModelStats>,
    join: Option<JoinHandle<()>>,
}

impl VoiceDaemon {
    pub fn spawn<F>(config: DaemonConfig, event_sink: F) -> Self
    where
        F: Fn(VoiceEvent) + Send + Sync + 'static,
    {
        let (tx, rx) = mpsc::channel::<DaemonMsg>();
        let (audio_tx, audio_rx) = mpsc::channel::<Vec<f32>>();
        let stats = Arc::new(ModelStats::default());
        let stats_thread = stats.clone();
        let sink: Arc<dyn Fn(VoiceEvent) + Send + Sync> = Arc::new(event_sink);
        let tx_thread = tx.clone();
        let join = thread::Builder::new()
            .name("conime-voice-daemon".to_string())
            .spawn(move || {
                run_daemon(
                    config,
                    sink,
                    rx,
                    audio_rx,
                    audio_tx,
                    tx_thread,
                    stats_thread,
                );
            })
            .ok();
        Self {
            sender: DaemonSender { tx },
            stats,
            join,
        }
    }

    pub fn sender(&self) -> DaemonSender {
        self.sender.clone()
    }

    pub fn stats(&self) -> Arc<ModelStats> {
        self.stats.clone()
    }
}

impl Drop for VoiceDaemon {
    fn drop(&mut self) {
        let _ = self.sender.tx.send(DaemonMsg::Shutdown);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

struct RecognizerSet {
    sherpa: PathBuf,
    online: OnlineRecognizer,
    offline: OfflineRecognizer,
    offline_zh: OnceLock<Option<OfflineRecognizer>>,
    offline_en: OnceLock<Option<OfflineRecognizer>>,
    vad: Option<Mutex<VoiceActivityDetector>>,
}

impl RecognizerSet {
    /// Lazily create and cache the primary-language recognizer used only for
    /// fallback re-decoding of unreliable short `auto` results.
    fn fallback_offline(&self, language: &str) -> Option<&OfflineRecognizer> {
        let cell = match language {
            "zh" => &self.offline_zh,
            "en" => &self.offline_en,
            _ => return None,
        };
        cell.get_or_init(|| create_offline_recognizer_with_language(&self.sherpa, language))
            .as_ref()
    }
}

/// Path of the regenerated contextual-biasing hotword list in the process
/// temp directory (the installed assets directory may be read-only).
fn hotwords_file_path() -> PathBuf {
    std::env::temp_dir().join(format!("conime_voice_hotwords_{}.txt", std::process::id()))
}

/// Regenerate `hotwords.txt` from learned corrections plus built-in technical
/// terms and return its path for the streaming recognizer config.
fn refresh_hotwords_file() -> Option<PathBuf> {
    let learned = conime_config::voice_hotwords_file()
        .map(read_entries_from_file)
        .unwrap_or_default();
    let words = learned.into_iter().map(|entry| entry.correct);
    let path = hotwords_file_path();
    if write_hotwords_file(&path, words) {
        Some(path)
    } else {
        None
    }
}

fn build_online_recognizer_config(
    sherpa: &Path,
    hotwords: Option<&Path>,
) -> OnlineRecognizerConfig {
    let encoder = sherpa.join("encoder.int8.onnx");
    let decoder = sherpa.join("decoder.int8.onnx");
    let joiner = sherpa.join("joiner.int8.onnx");

    let mut online_config = OnlineRecognizerConfig::default();
    online_config.model_config.transducer = OnlineTransducerModelConfig {
        encoder: Some(encoder.to_string_lossy().into_owned()),
        decoder: Some(decoder.to_string_lossy().into_owned()),
        joiner: Some(joiner.to_string_lossy().into_owned()),
    };
    online_config.model_config.tokens =
        Some(sherpa.join("tokens.txt").to_string_lossy().into_owned());
    online_config.model_config.num_threads = 2;
    online_config.model_config.provider = Some("cpu".into());
    online_config.model_config.model_type = Some("zipformer".into());
    // sherpa-onnx exits the process (SHERPA_ONNX_EXIT(-1)) when hotwords are
    // configured while modeling_unit is empty/invalid. Always set an explicit
    // valid unit, matching Android, even if bpe_vocab is absent.
    online_config.model_config.modeling_unit = Some("cjkchar".into());
    // Contextual biasing only works with modified_beam_search.
    online_config.decoding_method = Some("modified_beam_search".into());
    online_config.max_active_paths = 4;
    online_config.enable_endpoint = false;
    if let Some(path) = hotwords {
        online_config.hotwords_file = Some(path.to_string_lossy().into_owned());
        online_config.hotwords_score = 2.0;
    }
    online_config
}

fn create_online_recognizer(sherpa: &Path, hotwords: Option<&Path>) -> Option<OnlineRecognizer> {
    let online_config = build_online_recognizer_config(sherpa, hotwords);
    OnlineRecognizer::create(&online_config)
}

fn create_offline_recognizer(sherpa: &Path) -> Option<OfflineRecognizer> {
    create_offline_recognizer_with_language(sherpa, "auto")
}

fn create_offline_recognizer_with_language(
    sherpa: &Path,
    language: &str,
) -> Option<OfflineRecognizer> {
    let sense = sherpa.join("sensevoice");
    let mut offline_config = OfflineRecognizerConfig::default();
    offline_config.model_config.sense_voice = OfflineSenseVoiceModelConfig {
        model: Some(
            sense
                .join("model.int8.onnx")
                .to_string_lossy()
                .into_owned(),
        ),
        language: Some(language.to_string()),
        use_itn: true,
    };
    offline_config.model_config.tokens =
        Some(sense.join("tokens.txt").to_string_lossy().into_owned());
    offline_config.model_config.num_threads = 2;
    offline_config.model_config.provider = Some("cpu".into());
    offline_config.model_config.model_type = Some("sense_voice".into());
    OfflineRecognizer::create(&offline_config)
}

/// Load the small VAD model first, then initialise the streaming Zipformer
/// and offline SenseVoice recognizers concurrently, and finally run one silent
/// pass through every model so ONNX Runtime allocates its arenas and
/// initialises worker threads before the user's first hotkey press.
fn load_recognizer_set(root: &Path, stats: &ModelStats) -> Option<Arc<RecognizerSet>> {
    if !model_files_present(root) {
        stats.loaded.store(false, Ordering::SeqCst);
        return None;
    }
    let sherpa = root.join("sherpa");
    let hotwords = refresh_hotwords_file();
    let vad = create_vad(&sherpa).map(Mutex::new);
    let (online, offline) = std::thread::scope(|scope| {
        let online = scope.spawn(|| create_online_recognizer(&sherpa, hotwords.as_deref()));
        let offline = scope.spawn(|| create_offline_recognizer(&sherpa));
        (
            online.join().ok().flatten(),
            offline.join().ok().flatten(),
        )
    });
    let set = Arc::new(RecognizerSet {
        sherpa: sherpa.clone(),
        online: online?,
        offline: offline?,
        offline_zh: OnceLock::new(),
        offline_en: OnceLock::new(),
        vad,
    });
    warm_up_models(&set);
    stats.loaded.store(true, Ordering::SeqCst);
    stats.load_count.fetch_add(1, Ordering::SeqCst);
    Some(set)
}

fn warm_up_models(models: &RecognizerSet) {
    let silence = vec![0.0f32; VOICE_SAMPLE_RATE as usize / 2];
    let shared: &[f32] = &silence;
    std::thread::scope(|scope| {
        scope.spawn(move || {
            let online_stream = models.online.create_stream();
            online_stream.accept_waveform(VOICE_SAMPLE_RATE as i32, shared);
            while models.online.is_ready(&online_stream) {
                models.online.decode(&online_stream);
            }
            let _ = models.online.get_result(&online_stream);
        });
        scope.spawn(move || {
            let offline_stream = models.offline.create_stream();
            offline_stream.accept_waveform(VOICE_SAMPLE_RATE as i32, shared);
            models.offline.decode(&offline_stream);
            let _ = offline_stream.get_result();
        });
        if let Some(vad) = models.vad.as_ref() {
            scope.spawn(move || {
                let detector = vad.lock().unwrap_or_else(|e| e.into_inner());
                detector.reset();
                // Silero VAD expects fixed 512-sample windows; forward only
                // complete frames from the 0.5 s silence buffer.
                let full_windows = shared.len() / 512 * 512;
                for chunk in shared[..full_windows].chunks(512) {
                    detector.accept_waveform(chunk);
                }
                detector.flush();
                while detector.front().is_some() {
                    detector.pop();
                }
                detector.clear();
                detector.reset();
            });
        }
    });
}

fn start_model_load(
    root: PathBuf,
    stats: Arc<ModelStats>,
    control_tx: Sender<DaemonMsg>,
) -> bool {
    thread::Builder::new()
        .name("conime-voice-model-loader".to_string())
        .spawn(move || {
            let result = load_recognizer_set(&root, &stats);
            let _ = control_tx.send(DaemonMsg::ModelsLoaded { result });
        })
        .is_ok()
}

fn create_vad(sherpa: &Path) -> Option<VoiceActivityDetector> {
    let vad_model = sherpa.join("silero_vad.onnx");
    if !vad_model.is_file() {
        return None;
    }
    let config = VadModelConfig {
        silero_vad: SileroVadModelConfig {
            model: Some(vad_model.to_string_lossy().into_owned()),
            threshold: 0.5,
            min_silence_duration: 0.5,
            min_speech_duration: 0.2,
            window_size: 512,
            max_speech_duration: 20.0,
        },
        sample_rate: VOICE_SAMPLE_RATE as i32,
        num_threads: 1,
        provider: Some("cpu".into()),
        ..Default::default()
    };
    VoiceActivityDetector::create(&config, 30.0)
}

pub fn model_files_present(root: &Path) -> bool {
    let sherpa = root.join("sherpa");
    let sense = sherpa.join("sensevoice");
    [
        sherpa.join("encoder.int8.onnx"),
        sherpa.join("decoder.int8.onnx"),
        sherpa.join("joiner.int8.onnx"),
        sherpa.join("tokens.txt"),
        sherpa.join("silero_vad.onnx"),
        sense.join("model.int8.onnx"),
        sense.join("tokens.txt"),
    ]
    .iter()
    .all(|path| path.is_file())
}

fn assets_usable(root: &Path) -> bool {
    root.join("conime_core.bin").is_file() && model_files_present(root)
}

/// Find the asset directory both in packaged builds (next to the tray exe)
/// and from Cargo's target directory during development.
pub fn resolve_assets_root() -> Option<PathBuf> {
    if let Ok(value) = std::env::var("CONIME_VOICE_ASSETS") {
        let path = PathBuf::from(value);
        if assets_usable(&path) {
            return Some(path);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for ancestor in dir.ancestors() {
                let direct = ancestor.to_path_buf();
                if assets_usable(&direct) {
                    return Some(direct);
                }
                let dev_assets = ancestor.join("app").join("src").join("main").join("assets");
                if assets_usable(&dev_assets) {
                    return Some(dev_assets);
                }
                let nested_assets = ancestor.join("assets");
                if assets_usable(&nested_assets) {
                    return Some(nested_assets);
                }
                let bin = ancestor.join("bin");
                if assets_usable(&bin) {
                    return Some(bin);
                }
            }
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        for ancestor in cwd.ancestors() {
            let direct = ancestor.to_path_buf();
            if assets_usable(&direct) {
                return Some(direct);
            }
            let dev_assets = ancestor.join("app").join("src").join("main").join("assets");
            if assets_usable(&dev_assets) {
                return Some(dev_assets);
            }
        }
    }
    None
}

/// Host the pipe server and daemon in the tray process.
pub struct VoiceHost {
    _daemon: VoiceDaemon,
    _server: Arc<PipeServer>,
    ime_active: Arc<AtomicBool>,
}

impl VoiceHost {
    pub fn pipe_name(&self) -> &str {
        DEFAULT_PIPE_NAME
    }

    pub fn stats(&self) -> Arc<ModelStats> {
        self._daemon.stats()
    }

    pub fn sender(&self) -> DaemonSender {
        self._daemon.sender()
    }

    /// Whether a focused Conime TSF client currently owns the input context.
    /// The tray low-level keyboard hook uses this so right-Alt stays a normal
    /// menu key whenever Conime is not the active input method.
    pub fn ime_active(&self) -> Arc<AtomicBool> {
        self.ime_active.clone()
    }
}

pub fn start_voice_host(assets_root: &Path) -> Option<VoiceHost> {
    let anchor = Arc::new(std::sync::OnceLock::<Arc<PipeServer>>::new());
    let sink_anchor = anchor.clone();
    let ime_active = Arc::new(AtomicBool::new(false));
    let ime_active_pipe = ime_active.clone();
    let focused_clients = Arc::new(Mutex::new(HashSet::<u64>::new()));
    let focused_pipe = focused_clients.clone();
    let preload_at_start = conime_config::load_voice_enabled();
    let config = DaemonConfig {
        assets_root: assets_root.to_path_buf(),
        // Voice input is latency sensitive: keep the models in RAM instead of
        // unloading them after an idle period.
        unload_after_idle: None,
        audio: AudioBackend::Microphone,
        enabled: Arc::new(conime_config::load_voice_enabled),
    };
    let daemon = VoiceDaemon::spawn(config, move |event| {
        if let Some(server) = sink_anchor.get() {
            server.broadcast(&event);
        }
    });
    if preload_at_start {
        daemon.sender().preload();
    }
    let sender = daemon.sender();
    let server = PipeServer::start_with_events(DEFAULT_PIPE_NAME, move |event| {
        let mut set = focused_pipe.lock().unwrap_or_else(|e| e.into_inner());
        match event {
            PipeEvent::Connected(_) => {}
            PipeEvent::Command(client_id, Command::Focus(focused)) => {
                if focused {
                    set.insert(client_id);
                } else {
                    set.remove(&client_id);
                }
                let active = !set.is_empty();
                ime_active_pipe.store(active, Ordering::SeqCst);
                let _ = sender.send_command(Command::Focus(active));
            }
            PipeEvent::Command(_, command) => {
                let _ = sender.send_command(command);
            }
            PipeEvent::Disconnected(client_id) => {
                if set.remove(&client_id) {
                    let active = !set.is_empty();
                    ime_active_pipe.store(active, Ordering::SeqCst);
                    let _ = sender.send_command(Command::Focus(active));
                }
            }
        }
    })
    .ok()?;
    let server = Arc::new(server);
    let _ = anchor.set(server.clone());
    Some(VoiceHost {
        _daemon: daemon,
        _server: server,
        ime_active,
    })
}

fn ensure_capture(
    capture: &mut Box<dyn AudioCapture>,
    running: &mut bool,
    audio_sink: &Sender<Vec<f32>>,
) -> bool {
    if *running && capture.is_running() {
        return true;
    }
    if capture.start(audio_sink.clone()) {
        *running = true;
        true
    } else {
        *running = false;
        false
    }
}

fn stop_capture(capture: &mut Box<dyn AudioCapture>, running: &mut bool) {
    if *running || capture.is_running() {
        capture.stop();
    }
    *running = false;
}

fn pcm_level(samples: &[f32]) -> u32 {
    if samples.is_empty() {
        return 0;
    }
    let sum: f64 = samples
        .iter()
        .map(|&sample| {
            let value = sample.clamp(-1.0, 1.0) as f64;
            value * value
        })
        .sum();
    let rms = (sum / samples.len() as f64).sqrt();
    if rms <= 1e-5 {
        return 0;
    }
    let db = 20.0 * rms.log10();
    (((db + 60.0) / 60.0).clamp(0.0, 1.0) * 1000.0) as u32
}

fn online_partial(recognizer: &OnlineRecognizer, stream: &sherpa_onnx::OnlineStream) -> Option<String> {
    let mut decoded = false;
    let mut guard = 0usize;
    while recognizer.is_ready(stream) && guard < 256 {
        recognizer.decode(stream);
        decoded = true;
        guard += 1;
    }
    if !decoded {
        return None;
    }
    recognizer
        .get_result(stream)
        .map(|result| result.text.trim().to_string())
        .filter(|text| !text.is_empty())
}

fn language_tag(raw: &str) -> &str {
    let trimmed = raw.trim();
    if let Some(start) = trimmed.find("<|") {
        if let Some(rest) = trimmed.get(start + 2..) {
            if let Some(end) = rest.find("|>") {
                return rest[..end].trim();
            }
        }
    }
    trimmed
}

fn language_accepted(lang: &str) -> bool {
    let value = language_tag(lang).to_ascii_lowercase();
    if value.is_empty() || value == "auto" || value == "unknown" {
        return true;
    }
    if value == "nospeech" || value == "no_speech" {
        return false;
    }
    value == "zh"
        || value.starts_with("zh-")
        || value == "yue"
        || value.starts_with("yue-")
        || value == "en"
        || value.starts_with("en-")
}

fn normalized_language(lang: &str) -> String {
    language_tag(lang).to_ascii_lowercase()
}

/// Whether an `auto` SenseVoice result looks unreliable enough to retry once
/// with the keyboard's primary language explicitly forced.
fn needs_language_fallback(text: &str, lang: &str) -> bool {
    if !language_accepted(lang) {
        return true;
    }
    if text.contains('\u{FFFD}') {
        return true;
    }
    let gated = supported_only(text);
    if gated.is_empty() {
        return true;
    }
    let tag = normalized_language(lang);
    let auto_like = tag.is_empty() || tag == "auto" || tag == "unknown";
    gated.chars().count() <= 1 && auto_like
}

fn language_hint(chinese: bool) -> &'static str {
    if chinese {
        "zh"
    } else {
        "en"
    }
}

fn decode_offline(
    recognizer: &OfflineRecognizer,
    audio: &[f32],
) -> Option<(String, String)> {
    let stream = recognizer.create_stream();
    stream.accept_waveform(VOICE_SAMPLE_RATE as i32, audio);
    recognizer.decode(&stream);
    stream
        .get_result()
        .map(|result| (result.text, result.lang))
}

fn strip_language_tags(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("<|") {
        out.push_str(&rest[..start]);
        if let Some(end) = rest[start + 2..].find("|>") {
            rest = &rest[start + 2 + end + 2..];
        } else {
            rest = "";
            break;
        }
    }
    out.push_str(rest);
    out
}

fn is_cjk(cp: u32) -> bool {
    (0x4E00..=0x9FFF).contains(&cp)
        || (0x3400..=0x4DBF).contains(&cp)
        || (0xF900..=0xFAFF).contains(&cp)
        || (0x20000..=0x2FA1F).contains(&cp)
        || cp == 0x3007
        || cp == 0x3005
}

fn is_kana(cp: u32) -> bool {
    (0x3040..=0x30FF).contains(&cp) || (0x31F0..=0x31FF).contains(&cp)
}

fn is_hangul(cp: u32) -> bool {
    (0xAC00..=0xD7AF).contains(&cp) || (0x1100..=0x11FF).contains(&cp)
}

fn is_latin_or_digit(cp: u32) -> bool {
    (b'0' as u32..=b'9' as u32).contains(&cp)
        || (0xFF10..=0xFF19).contains(&cp)
        || (b'A' as u32..=b'Z' as u32).contains(&cp)
        || (b'a' as u32..=b'z' as u32).contains(&cp)
        || (0xC0..=0x24F).contains(&cp)
}

fn is_allowed_punctuation(cp: u32) -> bool {
    matches!(
        cp,
        0x3001
            | 0x3002
            | 0xFF0C
            | 0xFF01
            | 0xFF1F
            | 0xFF1B
            | 0xFF1A
            | 0x201C
            | 0x201D
            | 0x2018
            | 0x2019
            | 0xFF08
            | 0xFF09
            | 0x300A
            | 0x300B
            | 0x3008
            | 0x3009
            | 0x3010
            | 0x3011
            | 0x3014
            | 0x3015
            | 0x300C
            | 0x300D
            | 0x300E
            | 0x300F
            | 0x2026
            | 0x2014
            | 0x00B7
            | 0xFF5E
            | 0x2C
            | 0x2E
            | 0x21
            | 0x3F
            | 0x3B
            | 0x3A
            | 0x27
            | 0x22
            | 0x28
            | 0x29
            | 0x5B
            | 0x5D
            | 0x2D
            | 0x5F
            | 0x2F
            | 0x25
            | 0x24
            | 0x23
            | 0x40
            | 0x26
            | 0x2A
            | 0x2B
            | 0x3D
            | 0x7E
    )
}

/// Mirror Android's VoiceText.supportedOnly: keep Han, Latin, digits and
/// punctuation, drop kana/hangul and other unsupported scripts, collapse
/// whitespace.
fn supported_only(text: &str) -> String {
    let cleaned = strip_language_tags(text);
    let mut out = String::with_capacity(cleaned.len());
    let mut has_content = false;
    let mut last_space = false;
    for ch in cleaned.chars() {
        let cp = ch as u32;
        if is_kana(cp) || is_hangul(cp) {
            continue;
        }
        if is_cjk(cp) || is_latin_or_digit(cp) {
            out.push(ch);
            has_content = true;
            last_space = false;
            continue;
        }
        if is_allowed_punctuation(cp) {
            out.push(ch);
            last_space = false;
            continue;
        }
        if matches!(ch, ' ' | '\u{3000}' | '\n' | '\r' | '\t') {
            if !last_space && !out.is_empty() {
                out.push(' ');
                last_space = true;
            }
        }
    }
    if !has_content {
        String::new()
    } else {
        out.trim().to_string()
    }
}

fn convert_script(text: String, script_mode: ScriptMode, core_bytes: &[u8]) -> String {
    if text.is_empty() || core_bytes.is_empty() || !script_mode.output_traditional() {
        return text;
    }
    let Some(core) = Core::new(core_bytes) else {
        return text;
    };
    let units: Vec<u16> = text.encode_utf16().collect();
    match core.to_output(&units, 1) {
        Some(converted) => String::from_utf16_lossy(&converted),
        None => text,
    }
}

fn finalize_audio(
    models: &RecognizerSet,
    core_bytes: &[u8],
    options: StartOptions,
    audio: &[f32],
    is_forced_cut: bool,
) -> Result<String, VoiceError> {
    // Silero VAD only gates speech presence. Once speech is confirmed the
    // complete chunk PCM (including the 400 ms overlap prefix on forced cuts)
    // goes to SenseVoice; VAD never trims the segment edges, so weak onsets
    // and tails around a cut boundary are not swallowed. Pure noise/mic clicks
    // still produce an empty segment.
    let speech = match models.vad.as_ref() {
        Some(vad) => {
            let detector = vad.lock().unwrap_or_else(|e| e.into_inner());
            match extract_speech_segments(&detector, audio) {
                Some(samples) if !samples.is_empty() => audio.to_vec(),
                _ => return Ok(String::new()),
            }
        }
        None => audio.to_vec(),
    };
    let Some(mut decoded) = decode_offline(&models.offline, &speech) else {
        return Err(VoiceError::Internal);
    };
    if needs_language_fallback(&decoded.0, &decoded.1) {
        let hint = language_hint(options.chinese);
        if let Some(fallback) = models.fallback_offline(hint) {
            if let Some(retry) = decode_offline(fallback, &speech) {
                if !strip_language_tags(&retry.0).trim().is_empty() {
                    decoded = retry;
                }
            }
        }
    }
    if !language_accepted(&decoded.1) {
        return Ok(String::new());
    }
    let supported = supported_only(&decoded.0);
    if supported.is_empty() {
        return Ok(String::new());
    }
    let cleaned = clean_voice_segment(&supported, options.chinese, is_forced_cut);
    if cleaned.is_empty() {
        return Ok(String::new());
    }
    Ok(convert_script(cleaned, options.script_mode, core_bytes))
}

/// Clean the streaming fallback text when the SenseVoice queue is saturated so
/// the next chunk can be committed without waiting for offline inference.
fn finalize_fallback_text(
    fallback_text: &str,
    core_bytes: &[u8],
    options: StartOptions,
    is_forced_cut: bool,
) -> String {
    let supported = supported_only(fallback_text);
    if supported.is_empty() {
        return String::new();
    }
    let cleaned = clean_voice_segment(&supported, options.chinese, is_forced_cut);
    if cleaned.is_empty() {
        return String::new();
    }
    convert_script(cleaned, options.script_mode, core_bytes)
}

struct QueuedChunk {
    seq: u64,
    pcm: Vec<f32>,
    is_forced_cut: bool,
    final_chunk: bool,
}

struct ChunkWorker {
    tx: Option<SyncSender<QueuedChunk>>,
    backlog: Arc<AtomicUsize>,
    handle: Option<JoinHandle<()>>,
}

impl ChunkWorker {
    fn spawn(
        model: Arc<RecognizerSet>,
        core: Arc<Vec<u8>>,
        options: StartOptions,
        generation: u64,
        control_tx: Sender<DaemonMsg>,
    ) -> Self {
        let (tx, rx) = mpsc::sync_channel::<QueuedChunk>(CHUNK_QUEUE_CAPACITY);
        let backlog = Arc::new(AtomicUsize::new(0));
        let backlog_thread = backlog.clone();
        let handle = thread::Builder::new()
            .name("conime-voice-chunk-worker".to_string())
            .spawn(move || {
                while let Ok(chunk) = rx.recv() {
                    let result = if chunk.pcm.is_empty() {
                        // Final sentinel: return empty so the daemon resolves
                        // Final from the latest committed text after all
                        // queued chunks have drained. Echoing a snapshot here
                        // would repeat an older segment when the worker lags.
                        Ok(String::new())
                    } else {
                        finalize_audio(
                            &model,
                            &core,
                            options,
                            &chunk.pcm,
                            chunk.is_forced_cut,
                        )
                    };
                    let _ = control_tx.send(DaemonMsg::SegmentReady {
                        generation,
                        seq: chunk.seq,
                        result,
                        final_chunk: chunk.final_chunk,
                        was_forced_cut: chunk.is_forced_cut,
                    });
                    backlog_thread.fetch_sub(1, Ordering::SeqCst);
                }
                let _ = control_tx.send(DaemonMsg::WorkerDrained { generation });
            })
            .ok();
        Self {
            tx: Some(tx),
            backlog,
            handle,
        }
    }

    fn backlog(&self) -> usize {
        self.backlog.load(Ordering::SeqCst)
    }

    fn try_enqueue(&self, chunk: QueuedChunk) -> Result<(), QueuedChunk> {
        let Some(tx) = self.tx.as_ref() else {
            return Err(chunk);
        };
        if self.backlog() >= BACKLOG_DEGRADE_THRESHOLD {
            return Err(chunk);
        }
        match tx.try_send(chunk) {
            Ok(()) => {
                self.backlog.fetch_add(1, Ordering::SeqCst);
                Ok(())
            }
            Err(mpsc::TrySendError::Full(chunk)) => Err(chunk),
            Err(mpsc::TrySendError::Disconnected(chunk)) => Err(chunk),
        }
    }

    fn close(&mut self) {
        self.tx.take();
    }

    fn take_handle(&mut self) -> Option<JoinHandle<()>> {
        self.handle.take()
    }
}

struct ActiveSession {
    generation: u64,
    options: StartOptions,
    /// `None` while the speech models are still loading. Microphone audio is
    /// buffered in `pending_audio` and fed to the online stream once ready.
    stream: Option<sherpa_onnx::OnlineStream>,
    last_partial: String,
    recognizing: bool,
    pending_audio: Vec<f32>,
    /// Complete utterance waiting for the still-loading models before offline
    /// finalisation can start.
    completed_audio: Option<Vec<f32>>,
    accumulator: ChunkedAudioAccumulator,
    /// Segment id matching the currently streaming Zipformer text.
    segment_id: u64,
    next_seq: u64,
    worker: Option<ChunkWorker>,
    last_committed_text: String,
    /// Whether the last committed chunk was a forced cut and physically
    /// overlaps the next chunk by 400 ms.
    last_committed_forced_cut: bool,
    /// Set when the final chunk could not be queued and must be emitted after
    /// the worker drains already-queued chunks.
    degraded_final_text: Option<String>,
    finalizing: bool,
}

impl ActiveSession {
    fn reset_streaming_segment(&mut self, model: &RecognizerSet) {
        let stream = model.online.create_stream();
        self.stream = Some(stream);
        self.last_partial.clear();
        self.segment_id = self.next_seq;
    }

    fn enqueue_chunk(
        &mut self,
        chunk: AudioChunk,
        fallback_text: String,
        final_chunk: bool,
        core_bytes: &[u8],
    ) -> Option<VoiceEvent> {
        let seq = self.next_seq;
        if !final_chunk {
            self.next_seq = self.next_seq.wrapping_add(1);
        }
        let is_forced_cut = chunk.is_forced_cut;
        let queued = QueuedChunk {
            seq,
            pcm: chunk.pcm,
            is_forced_cut,
            final_chunk,
        };
        if let Some(worker) = self.worker.as_ref() {
            if worker.try_enqueue(queued).is_ok() {
                return None;
            }
        }
        let mut text =
            finalize_fallback_text(&fallback_text, core_bytes, self.options, is_forced_cut);
        if self.last_committed_forced_cut
            && !self.last_committed_text.is_empty()
            && !text.is_empty()
            && text != self.last_committed_text
        {
            text = merge_segment_overlap(&self.last_committed_text, &text);
        }
        self.last_committed_forced_cut = is_forced_cut;
        if !text.is_empty() {
            self.last_committed_text = text.clone();
        }
        if final_chunk {
            self.degraded_final_text = Some(text);
            None
        } else {
            Some(VoiceEvent::SegmentCommit { seq, text })
        }
    }
}

fn retire_session(session: &mut ActiveSession, handles: &mut Vec<JoinHandle<()>>) {
    if let Some(worker) = session.worker.as_mut() {
        worker.close();
        if let Some(handle) = worker.take_handle() {
            handles.push(handle);
        }
    }
}

fn run_daemon(
    config: DaemonConfig,
    event_sink: Arc<dyn Fn(VoiceEvent) + Send + Sync>,
    control_rx: Receiver<DaemonMsg>,
    audio_rx: Receiver<Vec<f32>>,
    audio_sink: Sender<Vec<f32>>,
    control_tx: Sender<DaemonMsg>,
    stats: Arc<ModelStats>,
) {
    let emit = |event: VoiceEvent| event_sink(event);
    let mut capture = config.audio.create_capture();
    let mut capture_running = false;
    let mut armed = false;
    let mut pipeline = VoiceCapturePipeline::new();
    let mut models: Option<Arc<RecognizerSet>> = None;
    let mut loading = false;
    let mut release_requested = false;
    let mut last_use = Instant::now();
    let mut active: Option<ActiveSession> = None;
    let mut generation = 0u64;
    let mut final_handles: Vec<JoinHandle<()>> = Vec::new();
    let mut final_in_flight = 0usize;
    let mut last_level_at = Instant::now() - LEVEL_EMIT_INTERVAL;
    let mut pending_stop = false;

    let core_bytes: Arc<Vec<u8>> = Arc::new(
        std::fs::read(config.assets_root.join("conime_core.bin")).unwrap_or_default(),
    );

    let join_finished = |final_handles: &mut Vec<JoinHandle<()>>| {
        let mut remaining = Vec::new();
        for handle in final_handles.drain(..) {
            if handle.is_finished() {
                let _ = handle.join();
            } else {
                remaining.push(handle);
            }
        }
        *final_handles = remaining;
    };

    'main: loop {
        let message = match control_rx.recv_timeout(LOOP_TICK) {
            Ok(message) => Some(message),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => break,
        };

        // Drain microphone chunks even when a control message is present so
        // audio keeps chronological order relative to Stop commands.
        let mut audio_batch = Vec::new();
        while audio_batch.len() < MAX_AUDIO_BATCH {
            match audio_rx.try_recv() {
                Ok(chunk) => audio_batch.push(chunk),
                Err(_) => break,
            }
        }

        for chunk in audio_batch {
            if chunk.is_empty() {
                continue;
            }
            let outcome = pipeline.push(&chunk);
            let completed_happened = outcome.completed.is_some();

            if active.is_some() {
                let now = Instant::now();
                if now.duration_since(last_level_at) >= LEVEL_EMIT_INTERVAL {
                    last_level_at = now;
                    emit(VoiceEvent::Level(pcm_level(&chunk)));
                }
            }

            let mut partial_event: Option<(u64, String)> = None;
            if let Some(session) = active.as_mut() {
                if !outcome.stream_samples.is_empty() {
                    if session.stream.is_some() {
                        if let Some(model) = models.as_ref() {
                            if let Some(stream) = session.stream.as_ref() {
                                stream.accept_waveform(
                                    VOICE_SAMPLE_RATE as i32,
                                    &outcome.stream_samples,
                                );
                                if !session.recognizing {
                                    if let Some(text) = online_partial(&model.online, stream) {
                                        if text != session.last_partial {
                                            session.last_partial = text.clone();
                                            partial_event = Some((session.segment_id, text));
                                        }
                                    }
                                }
                            }
                            // Channel B: fixed 20 ms/700 ms pause/3 s valley
                            // accumulator deciding when a chunk is committed.
                            let probability = if frame_rms(&outcome.stream_samples)
                                >= ONLINE_SPEECH_RMS_THRESHOLD
                            {
                                1.0
                            } else {
                                0.0
                            };
                            if let Some(audio_chunk) = session
                                .accumulator
                                .push_frame(&outcome.stream_samples, probability)
                            {
                                let fallback = session.last_partial.clone();
                                let commit_event =
                                    session.enqueue_chunk(audio_chunk, fallback, false, &core_bytes);
                                session.reset_streaming_segment(model);
                                let new_segment = session.segment_id;
                                if let Some(event) = commit_event {
                                    emit(event);
                                }
                                partial_event = Some((new_segment, String::new()));
                            }
                        }
                    } else {
                        session
                            .pending_audio
                            .extend_from_slice(&outcome.stream_samples);
                    }
                }
                if let Some(captured) = outcome.completed {
                    if session.stream.is_some() && models.is_some() {
                        // Only the current streaming preview is a valid
                        // fallback for this tail. Using last_committed_text as
                        // a snapshot would repeat an older segment if earlier
                        // queued chunks finish after this point.
                        let fallback = session.last_partial.clone();
                        let final_event = match session
                            .accumulator
                            .flush_session_stop_with_post_roll(POST_ROLL_SAMPLES)
                        {
                            Some(audio_chunk) => {
                                session.enqueue_chunk(audio_chunk, fallback, true, &core_bytes)
                            }
                            None => {
                                let sentinel = AudioChunk {
                                    pcm: Vec::new(),
                                    reason: FlushReason::SessionStop,
                                    is_forced_cut: false,
                                    duration_ms: 0,
                                };
                                session.enqueue_chunk(sentinel, String::new(), true, &core_bytes)
                            }
                        };
                        if let Some(event) = final_event {
                            emit(event);
                        }
                        if let Some(worker) = session.worker.as_mut() {
                            worker.close();
                        }
                        session.finalizing = true;
                        session.recognizing = true;
                        last_use = Instant::now();
                    } else {
                        // Models are still loading: keep the complete
                        // utterance and finalize it as soon as they arrive.
                        session.completed_audio = Some(captured);
                        session.pending_audio.clear();
                    }
                }
            }
            if let Some((segment_id, text)) = partial_event {
                emit(VoiceEvent::Partial { segment_id, text });
            }
            if completed_happened && !armed {
                stop_capture(&mut capture, &mut capture_running);
            }
        }

        if let Some(message) = message {
            match message {
                DaemonMsg::Shutdown => {
                    stop_capture(&mut capture, &mut capture_running);
                    if let Some(mut session) = active.take() {
                        retire_session(&mut session, &mut final_handles);
                    }
                    break 'main;
                }
                DaemonMsg::Preload => {
                    release_requested = false;
                    if (config.enabled)() && models.is_none() && !loading {
                        loading = start_model_load(
                            config.assets_root.clone(),
                            stats.clone(),
                            control_tx.clone(),
                        );
                    }
                }
                DaemonMsg::ReleaseModels => {
                    release_requested = true;
                }
                DaemonMsg::ModelsLoaded { result } => {
                    loading = false;
                    match result {
                        Some(set) => {
                            models = Some(set);
                            if let Some(model) = models.as_ref().cloned() {
                                let waiting_completed = active
                                    .as_ref()
                                    .map(|session| session.completed_audio.is_some())
                                    .unwrap_or(false);
                                if waiting_completed {
                                    if let Some(session) = active.as_mut() {
                                        let captured = session.completed_audio.take().unwrap_or_default();
                                        session.worker = Some(ChunkWorker::spawn(
                                            model.clone(),
                                            core_bytes.clone(),
                                            session.options,
                                            session.generation,
                                            control_tx.clone(),
                                        ));
                                        final_in_flight += 1;
                                        session.accumulator = ChunkedAudioAccumulator::new();
                                        let chunk = AudioChunk {
                                            pcm: captured,
                                            reason: FlushReason::SessionStop,
                                            is_forced_cut: false,
                                            duration_ms: 0,
                                        };
                                        let _ = session.enqueue_chunk(
                                            chunk,
                                            session.last_committed_text.clone(),
                                            true,
                                            &core_bytes,
                                        );
                                        retire_session(session, &mut final_handles);
                                        session.finalizing = true;
                                        last_use = Instant::now();
                                    }
                                } else if active
                                    .as_ref()
                                    .map(|session| session.stream.is_none())
                                    .unwrap_or(false)
                                {
                                    let mut partial_event = None;
                                    let mut commit_event = None;
                                    let mut listening_now = false;
                                    let mut segment_id = 0u64;
                                    if let Some(session) = active.as_mut() {
                                        session.worker = Some(ChunkWorker::spawn(
                                            model.clone(),
                                            core_bytes.clone(),
                                            session.options,
                                            session.generation,
                                            control_tx.clone(),
                                        ));
                                        final_in_flight += 1;
                                        let stream = model.online.create_stream();
                                        if !session.pending_audio.is_empty() {
                                            stream.accept_waveform(
                                                VOICE_SAMPLE_RATE as i32,
                                                &session.pending_audio,
                                            );
                                            let buffered = std::mem::take(&mut session.pending_audio);
                                            session.accumulator = ChunkedAudioAccumulator::new();
                                            let probability = if frame_rms(&buffered)
                                                >= ONLINE_SPEECH_RMS_THRESHOLD
                                            {
                                                1.0
                                            } else {
                                                0.0
                                            };
                                            if let Some(audio_chunk) = session
                                                .accumulator
                                                .push_frame(&buffered, probability)
                                            {
                                                commit_event = session.enqueue_chunk(
                                                    audio_chunk,
                                                    String::new(),
                                                    false,
                                                    &core_bytes,
                                                );
                                                session.next_seq =
                                                    session.next_seq.wrapping_add(1);
                                                session.segment_id = session.next_seq;
                                                session.last_partial.clear();
                                            }
                                        }
                                        if !session.recognizing {
                                            if let Some(text) =
                                                online_partial(&model.online, &stream)
                                            {
                                                session.last_partial = text.clone();
                                                partial_event = Some(text);
                                            }
                                            listening_now = true;
                                        }
                                        segment_id = session.segment_id;
                                        session.stream = Some(stream);
                                    }
                                    if listening_now {
                                        emit(VoiceEvent::State(VoiceState::Listening));
                                        emit(VoiceEvent::Level(0));
                                        if let Some(event) = commit_event {
                                            emit(event);
                                        }
                                        if let Some(text) = partial_event {
                                            emit(VoiceEvent::Partial { segment_id, text });
                                        }
                                    }
                                }
                            }
                        }
                        None => {
                            if active.take().is_some() {
                                pipeline.reset();
                                generation = generation.wrapping_add(1);
                                emit(VoiceEvent::Error(VoiceError::ModelUnavailable));
                                emit(VoiceEvent::State(VoiceState::Idle));
                                if !armed {
                                    stop_capture(&mut capture, &mut capture_running);
                                }
                            }
                        }
                    }
                }
                DaemonMsg::SegmentReady {
                    generation: done_generation,
                    seq,
                    result,
                    final_chunk,
                    was_forced_cut,
                } => {
                    let matches_active = active
                        .as_ref()
                        .map(|session| session.generation == done_generation)
                        .unwrap_or(false);
                    if matches_active {
                        if final_chunk {
                            let mut last_committed = String::new();
                            let last_forced = active
                                .as_ref()
                                .map(|session| session.last_committed_forced_cut)
                                .unwrap_or(false);
                            if let Some(mut session) = active.take() {
                                last_use = Instant::now();
                                last_committed = session.last_committed_text.clone();
                                retire_session(&mut session, &mut final_handles);
                            }
                            match result {
                                Ok(text) => {
                                    let mut final_text = if last_forced
                                        && !last_committed.is_empty()
                                        && !text.is_empty()
                                        && text != last_committed
                                    {
                                        merge_segment_overlap(&last_committed, &text)
                                    } else {
                                        text
                                    };
                                    if final_text.is_empty() && !last_committed.is_empty() {
                                        final_text = last_committed;
                                    }
                                    emit(VoiceEvent::Final(final_text));
                                    emit(VoiceEvent::State(VoiceState::Idle));
                                }
                                Err(error) => {
                                    emit(VoiceEvent::Error(error));
                                    emit(VoiceEvent::State(VoiceState::Idle));
                                }
                            }
                        } else {
                            let mut deduped = Ok(String::new());
                            match result {
                                Ok(text) => {
                                    if let Some(session) = active.as_mut() {
                                        let mut value = text;
                                        if session.last_committed_forced_cut
                                            && !session.last_committed_text.is_empty()
                                            && !value.is_empty()
                                        {
                                            value = merge_segment_overlap(
                                                &session.last_committed_text,
                                                &value,
                                            );
                                        }
                                        session.last_committed_forced_cut = was_forced_cut;
                                        if !value.is_empty() {
                                            session.last_committed_text = value.clone();
                                        }
                                        deduped = Ok(value);
                                    }
                                }
                                Err(error) => deduped = Err(error),
                            }
                            match deduped {
                                Ok(text) => {
                                    emit(VoiceEvent::SegmentCommit { seq, text });
                                }
                                Err(_) => {
                                    emit(VoiceEvent::SegmentCommit {
                                        seq,
                                        text: String::new(),
                                    });
                                }
                            }
                        }
                    }
                    join_finished(&mut final_handles);
                }
                DaemonMsg::WorkerDrained {
                    generation: done_generation,
                } => {
                    final_in_flight = final_in_flight.saturating_sub(1);
                    let matches_active = active
                        .as_ref()
                        .map(|session| {
                            session.generation == done_generation && session.finalizing
                        })
                        .unwrap_or(false);
                    if matches_active {
                        if let Some(mut session) = active.take() {
                            last_use = Instant::now();
                            let mut text = session.degraded_final_text.take().unwrap_or_default();
                            if text.is_empty() {
                                text = session.last_committed_text.clone();
                            }
                            retire_session(&mut session, &mut final_handles);
                            emit(VoiceEvent::Final(text));
                            emit(VoiceEvent::State(VoiceState::Idle));
                        }
                    }
                    join_finished(&mut final_handles);
                }
                DaemonMsg::Command(command) => match command {
                    Command::Ping => {}
                    Command::Focus(focused) => {
                        if focused {
                            if (config.enabled)() {
                                armed = true;
                                pipeline.set_pre_roll_enabled(true);
                                if !ensure_capture(&mut capture, &mut capture_running, &audio_sink)
                                {
                                    armed = false;
                                    pipeline.set_pre_roll_enabled(false);
                                }
                            }
                        } else {
                            armed = false;
                            pending_stop = false;
                            pipeline.set_pre_roll_enabled(false);
                            let had_voice = active.is_some();
                            if let Some(mut session) = active.take() {
                                generation = generation.wrapping_add(1);
                                pipeline.reset();
                                retire_session(&mut session, &mut final_handles);
                            }
                            stop_capture(&mut capture, &mut capture_running);
                            if had_voice {
                                emit(VoiceEvent::State(VoiceState::Idle));
                            }
                        }
                    }
                    Command::Start(options) => {
                        if !(config.enabled)() {
                            emit(VoiceEvent::Error(VoiceError::Disabled));
                            emit(VoiceEvent::State(VoiceState::Idle));
                            continue;
                        }
                        release_requested = false;
                        if active.is_some() {
                            emit(VoiceEvent::Error(VoiceError::Busy));
                            continue;
                        }
                        pending_stop = false;
                        if !ensure_capture(&mut capture, &mut capture_running, &audio_sink) {
                            emit(VoiceEvent::Error(VoiceError::Microphone));
                            emit(VoiceEvent::State(VoiceState::Idle));
                            continue;
                        }
                        if models.is_none() && !loading {
                            loading = start_model_load(
                                config.assets_root.clone(),
                                stats.clone(),
                                control_tx.clone(),
                            );
                            if !loading {
                                emit(VoiceEvent::Error(VoiceError::ModelUnavailable));
                                emit(VoiceEvent::State(VoiceState::Idle));
                                if !armed {
                                    stop_capture(&mut capture, &mut capture_running);
                                }
                                continue;
                            }
                        }
                        if pipeline.state() != VoiceCaptureState::PreRolling {
                            pipeline.reset();
                        }
                        generation = generation.wrapping_add(1);
                        let session_generation = generation;
                        let pre_roll = pipeline.begin_session();
                        let active_session = if let Some(model) = models.as_ref() {
                            let stream = model.online.create_stream();
                            let mut initial_partial = None;
                            let mut accumulator = ChunkedAudioAccumulator::new();
                            if !pre_roll.is_empty() {
                                stream.accept_waveform(VOICE_SAMPLE_RATE as i32, &pre_roll);
                                let probability =
                                    if frame_rms(&pre_roll) >= ONLINE_SPEECH_RMS_THRESHOLD {
                                        1.0
                                    } else {
                                        0.0
                                    };
                                let _ = accumulator.push_frame(&pre_roll, probability);
                                if let Some(text) = online_partial(&model.online, &stream) {
                                    initial_partial = Some(text);
                                }
                            }
                            let worker = ChunkWorker::spawn(
                                model.clone(),
                                core_bytes.clone(),
                                options,
                                session_generation,
                                control_tx.clone(),
                            );
                            final_in_flight += 1;
                            ActiveSession {
                                generation: session_generation,
                                options,
                                stream: Some(stream),
                                last_partial: initial_partial.clone().unwrap_or_default(),
                                recognizing: false,
                                pending_audio: Vec::new(),
                                completed_audio: None,
                                accumulator,
                                segment_id: 0,
                                next_seq: 0,
                                worker: Some(worker),
                                last_committed_text: String::new(),
                                last_committed_forced_cut: false,
                                degraded_final_text: None,
                                finalizing: false,
                            }
                        } else {
                            ActiveSession {
                                generation: session_generation,
                                options,
                                stream: None,
                                last_partial: String::new(),
                                recognizing: false,
                                pending_audio: pre_roll,
                                completed_audio: None,
                                accumulator: ChunkedAudioAccumulator::new(),
                                segment_id: 0,
                                next_seq: 0,
                                worker: None,
                                last_committed_text: String::new(),
                                last_committed_forced_cut: false,
                                degraded_final_text: None,
                                finalizing: false,
                            }
                        };
                        let initial_partial = if active_session.stream.is_some() {
                            if active_session.last_partial.is_empty() {
                                None
                            } else {
                                Some(active_session.last_partial.clone())
                            }
                        } else {
                            None
                        };
                        let ready = active_session.stream.is_some();
                        active = Some(active_session);
                        last_use = Instant::now();
                        if ready {
                            emit(VoiceEvent::State(VoiceState::Listening));
                            emit(VoiceEvent::Level(0));
                            if let Some(text) = initial_partial {
                                emit(VoiceEvent::Partial {
                                    segment_id: 0,
                                    text,
                                });
                            }
                        } else {
                            emit(VoiceEvent::State(VoiceState::Initializing));
                        }
                    }
                    Command::Stop => {
                        // Defer until queued microphone audio has been folded
                        // into the utterance so audio captured before the key
                        // release is never treated as post-roll.
                        if let Some(session) = active.as_ref() {
                            if !session.recognizing {
                                pending_stop = true;
                            }
                        }
                    }
                    Command::Cancel => {
                        pending_stop = false;
                        let had_voice = active.is_some();
                        if let Some(mut session) = active.take() {
                            pipeline.reset();
                            generation = generation.wrapping_add(1);
                            retire_session(&mut session, &mut final_handles);
                        }
                        if !armed {
                            stop_capture(&mut capture, &mut capture_running);
                        }
                        if had_voice {
                            emit(VoiceEvent::State(VoiceState::Idle));
                        }
                    }
                },
            }
        }

        if pending_stop {
            pending_stop = false;
            let can_stop = active
                .as_ref()
                .map(|session| !session.recognizing)
                .unwrap_or(false);
            if can_stop {
                match pipeline.stop_voice() {
                    StopOutcome::Discarded => {
                        if let Some(mut session) = active.take() {
                            retire_session(&mut session, &mut final_handles);
                        }
                        pipeline.reset();
                        generation = generation.wrapping_add(1);
                        emit(VoiceEvent::State(VoiceState::Recognizing));
                        emit(VoiceEvent::Final(String::new()));
                        emit(VoiceEvent::State(VoiceState::Idle));
                        last_use = Instant::now();
                        if !armed {
                            stop_capture(&mut capture, &mut capture_running);
                        }
                    }
                    StopOutcome::PostRolling { .. } => {
                        if let Some(session) = active.as_mut() {
                            session.recognizing = true;
                        }
                        emit(VoiceEvent::State(VoiceState::Recognizing));
                    }
                }
            }
        }

        let idle_expired = config
            .unload_after_idle
            .map(|timeout| last_use.elapsed() >= timeout)
            .unwrap_or(false);
        if models.is_some()
            && !loading
            && active.is_none()
            && final_in_flight == 0
            && (release_requested || idle_expired)
        {
            models = None;
            release_requested = false;
            stats.loaded.store(false, Ordering::SeqCst);
            stats.unload_count.fetch_add(1, Ordering::SeqCst);
            join_finished(&mut final_handles);
        }
    }

    stop_capture(&mut capture, &mut capture_running);
    for handle in final_handles.drain(..) {
        let _ = handle.join();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_gate_accepts_zh_en_and_rejects_ja_ko() {
        for accepted in [
            "zh", "<|zh|>", "zh-CN", "yue", "<|yue|>", "en", "en-US", "", "auto",
            "unknown",
        ] {
            assert!(language_accepted(accepted), "{accepted}");
        }
        for rejected in ["ja", "<|ja|>", "ko", "nospeech", "no_speech", "fr"] {
            assert!(!language_accepted(rejected), "{rejected}");
        }
    }

    #[test]
    fn language_fallback_triggers_for_empty_rejected_or_single_auto_syllable() {
        assert!(needs_language_fallback("", "zh"));
        assert!(needs_language_fallback("こんにちは", "<|ja|>"));
        assert!(needs_language_fallback("是", ""));
        assert!(needs_language_fallback("a", "auto"));
        assert!(needs_language_fallback("坏\u{FFFD}", "zh"));
        assert!(!needs_language_fallback("是", "<|zh|>"));
        assert!(!needs_language_fallback("hello", "<|en|>"));
        assert!(!needs_language_fallback("你好世界", "zh"));
    }

    #[test]
    fn hotwords_file_path_is_isolated_per_process() {
        let path = hotwords_file_path();
        assert!(path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("")
            .contains(&std::process::id().to_string()));
    }

    #[test]
    fn online_config_sets_valid_modeling_unit_with_hotwords() {
        let sherpa = Path::new("assets").join("sherpa");
        let hotwords = Path::new("hotwords.txt");
        let config = build_online_recognizer_config(&sherpa, Some(hotwords));
        assert_eq!(
            config.model_config.modeling_unit.as_deref(),
            Some("cjkchar")
        );
        assert_eq!(
            config.hotwords_file.as_deref(),
            Some(hotwords.to_string_lossy().as_ref())
        );
        assert_eq!(config.hotwords_score, 2.0);
    }

    #[test]
    fn supported_only_drops_kana_and_hangul() {
        assert_eq!(supported_only("<|zh|>你好，世界！"), "你好，世界！");
        assert_eq!(supported_only("你好 こんにちは 안녕"), "你好");
        assert_eq!(supported_only("hello, 世界."), "hello, 世界.");
        assert_eq!(supported_only("こんにちは"), "");
    }

    #[test]
    fn saturated_queue_degrades_to_streaming_fallback_without_blocking() {
        let (tx, rx) = mpsc::sync_channel::<QueuedChunk>(CHUNK_QUEUE_CAPACITY);
        // Simulate a SenseVoice worker blocked in a 2 s inference call.
        let blocked = thread::spawn(move || {
            thread::sleep(Duration::from_secs(2));
            drop(rx);
        });
        let backlog = Arc::new(AtomicUsize::new(0));
        let worker = ChunkWorker {
            tx: Some(tx),
            backlog: backlog.clone(),
            handle: None,
        };
        let mut session = ActiveSession {
            generation: 1,
            options: StartOptions {
                chinese: true,
                script_mode: ScriptMode::Simplified,
            },
            stream: None,
            last_partial: "你好。".to_string(),
            recognizing: false,
            pending_audio: Vec::new(),
            completed_audio: None,
            accumulator: ChunkedAudioAccumulator::new(),
            segment_id: 0,
            next_seq: 0,
            worker: Some(worker),
            last_committed_text: String::new(),
            last_committed_forced_cut: false,
            degraded_final_text: None,
            finalizing: false,
        };
        let make_chunk = || AudioChunk {
            pcm: vec![0.1f32; 1600],
            reason: FlushReason::MaxDurationHardCut,
            is_forced_cut: true,
            duration_ms: 100,
        };
        assert!(session
            .enqueue_chunk(make_chunk(), "你好。".to_string(), false, &[])
            .is_none());
        assert!(session
            .enqueue_chunk(make_chunk(), "你好。".to_string(), false, &[])
            .is_none());
        assert_eq!(backlog.load(Ordering::SeqCst), BACKLOG_DEGRADE_THRESHOLD);
        let started = Instant::now();
        let event = session
            .enqueue_chunk(make_chunk(), "你好。".to_string(), false, &[])
            .expect("third chunk should degrade immediately");
        assert!(
            started.elapsed() < Duration::from_millis(200),
            "degrade path must not block capture: {:?}",
            started.elapsed()
        );
        assert_eq!(
            event,
            VoiceEvent::SegmentCommit {
                seq: 2,
                text: "你好".to_string()
            }
        );
        blocked.join().expect("blocked worker");
        assert_eq!(session.segment_id, 0);
    }

    #[test]
    fn empty_final_sentinel_does_not_snapshot_stale_committed_text() {
        let mut session = ActiveSession {
            generation: 1,
            options: StartOptions {
                chinese: true,
                script_mode: ScriptMode::Simplified,
            },
            stream: None,
            last_partial: String::new(),
            recognizing: true,
            pending_audio: Vec::new(),
            completed_audio: None,
            accumulator: ChunkedAudioAccumulator::new(),
            segment_id: 2,
            next_seq: 2,
            worker: None,
            last_committed_text: "older segment".to_string(),
            last_committed_forced_cut: true,
            degraded_final_text: None,
            finalizing: true,
        };
        let sentinel = AudioChunk {
            pcm: Vec::new(),
            reason: FlushReason::SessionStop,
            is_forced_cut: false,
            duration_ms: 0,
        };
        assert!(session
            .enqueue_chunk(sentinel, String::new(), true, &[])
            .is_none());
        // The final payload must stay empty so WorkerDrained resolves it from
        // the latest last_committed_text after queued chunks have committed,
        // instead of replaying an older snapshot.
        assert_eq!(session.degraded_final_text.as_deref(), Some(""));
    }

    #[test]
    fn daemon_config_keeps_models_resident_by_default() {
        let config = DaemonConfig::new(
            PathBuf::from("assets"),
            AudioBackend::Simulated(crate::audio_capture::SimulatedAudio::new()),
        );
        assert!(config.unload_after_idle.is_none());
    }

    #[test]
    fn level_is_bounded_and_silence_is_zero() {
        assert_eq!(pcm_level(&[0.0; 64]), 0);
        assert_eq!(pcm_level(&[1.0; 64]), 1000);
        let mid = pcm_level(&[0.05; 64]);
        assert!(mid > 0 && mid < 1000);
    }
}
