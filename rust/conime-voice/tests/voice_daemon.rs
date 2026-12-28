use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use conime_voice::audio_capture::{AudioBackend, LinearResampler, SimulatedAudio};
use conime_voice::audio_frontend::{
    extract_speech_segments, POST_ROLL_SAMPLES, VOICE_SAMPLE_RATE,
};
use conime_voice::protocol::{
    send_command, Command, PipeServer, PipeStream, PollResult, ScriptMode, StartOptions,
    VoiceError, VoiceEvent, VoiceState,
};
use conime_voice::{DaemonConfig, VoiceDaemon};
use sherpa_onnx::{SileroVadModelConfig, VadModelConfig, VoiceActivityDetector};

static TEST_LOCK: Mutex<()> = Mutex::new(());

fn guard() -> std::sync::MutexGuard<'static, ()> {
    TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .canonicalize()
        .expect("repo root")
}

fn assets_root() -> PathBuf {
    let root = repo_root();
    static ENSURE_MODELS: OnceLock<()> = OnceLock::new();
    ENSURE_MODELS.get_or_init(|| {
        let script = root.join("tools").join("ensure_sherpa_models.ps1");
        let status = std::process::Command::new("powershell")
            .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
            .arg(&script)
            .arg("-Root")
            .arg(&root)
            .status()
            .expect("run ensure_sherpa_models.ps1");
        assert!(status.success(), "ensure sherpa model assets failed");
        // The daemon loads both models and `conime_core.bin` from one asset
        // root. Raw models live under app/models_raw while the generated core
        // dictionary stays in app/src/main/assets, so stage the latest copy.
        let assets = root.join("app").join("models_raw");
        let source = root
            .join("app")
            .join("src")
            .join("main")
            .join("assets")
            .join("conime_core.bin");
        let destination = assets.join("conime_core.bin");
        let same = match (std::fs::read(&source), std::fs::read(&destination)) {
            (Ok(left), Ok(right)) => left == right,
            (Ok(_), Err(_)) => false,
            _ => true,
        };
        if !same {
            std::fs::copy(&source, &destination).expect("stage conime_core.bin for voice tests");
        }
    });
    root.join("app").join("models_raw")
}

fn test_wav(name: &str) -> Vec<f32> {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("assets");
    let path = assets.join(name);
    if !path.is_file() {
        static ENSURE_FIXTURES: Mutex<()> = Mutex::new(());
        let _guard = ENSURE_FIXTURES.lock().unwrap_or_else(|e| e.into_inner());
        if !path.is_file() {
            let script = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("..")
                .join("scripts")
                .join("gen-voice-test-assets.ps1");
            let status = std::process::Command::new("powershell")
                .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
                .arg(&script)
                .arg("-AssetsDir")
                .arg(&assets)
                .status()
                .expect("run gen-voice-test-assets.ps1");
            assert!(status.success(), "generate voice test fixture failed: {name}");
        }
    }
    load_wav(&path)
}

fn read_u16_le(data: &[u8], offset: usize) -> Option<u16> {
    data.get(offset..offset + 2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
}

fn read_u32_le(data: &[u8], offset: usize) -> Option<u32> {
    data.get(offset..offset + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn load_wav(path: &Path) -> Vec<f32> {
    let data = std::fs::read(path).unwrap_or_else(|e| panic!("read {:?}: {e}", path));
    assert_eq!(&data[0..4], b"RIFF");
    assert_eq!(&data[8..12], b"WAVE");
    let mut offset = 12usize;
    let mut format = 1u16;
    let mut channels = 1u16;
    let mut sample_rate = 16_000u32;
    let mut bits = 16u16;
    let mut payload: Option<&[u8]> = None;
    while offset + 8 <= data.len() {
        let id = &data[offset..offset + 4];
        let size = read_u32_le(&data, offset + 4).unwrap() as usize;
        let body = &data[offset + 8..(offset + 8 + size).min(data.len())];
        if id == b"fmt " {
            format = read_u16_le(body, 0).unwrap();
            channels = read_u16_le(body, 2).unwrap().max(1);
            sample_rate = read_u32_le(body, 4).unwrap();
            bits = read_u16_le(body, 14).unwrap();
        } else if id == b"data" {
            payload = Some(body);
        }
        offset += 8 + size + (size & 1);
    }
    let payload = payload.expect("data chunk");
    let mut mono = Vec::new();
    match (format, bits) {
        (1, 16) => {
            for frame in payload.chunks_exact(2 * channels as usize) {
                let mut sum = 0.0f32;
                for c in 0..channels as usize {
                    let sample = i16::from_le_bytes([frame[c * 2], frame[c * 2 + 1]]) as f32 / 32768.0;
                    sum += sample;
                }
                mono.push(sum / channels as f32);
            }
        }
        (3, 32) => {
            for frame in payload.chunks_exact(4 * channels as usize) {
                let mut sum = 0.0f32;
                for c in 0..channels as usize {
                    let sample = f32::from_le_bytes([
                        frame[c * 4],
                        frame[c * 4 + 1],
                        frame[c * 4 + 2],
                        frame[c * 4 + 3],
                    ]);
                    sum += sample;
                }
                mono.push(sum / channels as f32);
            }
        }
        other => panic!("unsupported WAV format {other:?}"),
    }
    if sample_rate as usize == VOICE_SAMPLE_RATE {
        mono
    } else {
        LinearResampler::new(sample_rate, VOICE_SAMPLE_RATE as u32).process(&mono)
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    Final(String),
    Error(VoiceError),
}

struct EventLog {
    events: Mutex<Vec<VoiceEvent>>,
}

impl EventLog {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            events: Mutex::new(Vec::new()),
        })
    }

    fn push(&self, event: VoiceEvent) {
        self.events.lock().unwrap().push(event);
    }

    fn snapshot(&self) -> Vec<VoiceEvent> {
        self.events.lock().unwrap().clone()
    }

    fn len(&self) -> usize {
        self.events.lock().unwrap().len()
    }

    fn wait_outcome(&self, from: usize, timeout: Duration) -> Outcome {
        let deadline = Instant::now() + timeout;
        loop {
            let events = self.snapshot();
            for event in events.iter().skip(from) {
                match event {
                    VoiceEvent::Final(text) => return Outcome::Final(text.clone()),
                    VoiceEvent::Error(error) => return Outcome::Error(*error),
                    _ => {}
                }
                if Instant::now() >= deadline {
                    break;
                }
            }
            if Instant::now() >= deadline {
                panic!("timed out waiting for final, events={:?}", self.snapshot());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn wait_event(&self, from: usize, timeout: Duration, predicate: impl Fn(&VoiceEvent) -> bool) {
        let deadline = Instant::now() + timeout;
        loop {
            let events = self.snapshot();
            if events.iter().skip(from).any(|event| predicate(event)) {
                return;
            }
            if Instant::now() >= deadline {
                panic!("timed out waiting for event, events={:?}", self.snapshot());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

fn run_dictation(
    sender: &conime_voice::DaemonSender,
    audio: &SimulatedAudio,
    log: &Arc<EventLog>,
    wav: &[f32],
    options: StartOptions,
    expect_partial: bool,
) -> Outcome {
    let from = log.len();
    assert!(sender.start(options));
    log.wait_event(from, Duration::from_secs(90), |event| {
        matches!(
            event,
            VoiceEvent::State(VoiceState::Listening) | VoiceEvent::Error(_)
        )
    });
    let events = log.snapshot();
    if let Some(VoiceEvent::Error(error)) = events.iter().skip(from).find_map(|event| {
        if let VoiceEvent::Error(error) = event {
            Some(VoiceEvent::Error(*error))
        } else {
            None
        }
    }) {
        return Outcome::Error(error);
    }

    audio.inject_chunks(wav, 1600);
    if expect_partial {
        log.wait_event(from, Duration::from_secs(10), |event| {
            matches!(event, VoiceEvent::Partial { text, .. } if !text.is_empty())
        });
    } else {
        // Let the daemon drain the injected chunks before Stop.
        std::thread::sleep(Duration::from_millis(80));
    }
    assert!(sender.stop());
    log.wait_event(from, Duration::from_secs(10), |event| {
        matches!(event, VoiceEvent::State(VoiceState::Recognizing))
    });
    audio.inject_chunks(&vec![0.0f32; POST_ROLL_SAMPLES], 1600);
    let outcome = log.wait_outcome(from, Duration::from_secs(90));
    log.wait_event(from, Duration::from_secs(10), |event| {
        matches!(event, VoiceEvent::State(VoiceState::Idle))
    });
    outcome
}

#[test]
fn dictation_cleans_fillers_mixed_scripts_and_four_script_modes() {
    let _lock = guard();
    let audio = SimulatedAudio::new();
    let log = EventLog::new();
    let log_sink = log.clone();
    let config = DaemonConfig {
        assets_root: assets_root(),
        unload_after_idle: None,
        audio: AudioBackend::Simulated(audio.clone()),
        enabled: Arc::new(|| true),
    };
    let daemon = VoiceDaemon::spawn(config, move |event| log_sink.push(event));
    let sender = daemon.sender();

    let zh = test_wav("zh_filler.wav");
    let simplified = run_dictation(
        &sender,
        &audio,
        &log,
        &zh,
        StartOptions {
            chinese: true,
            script_mode: ScriptMode::Simplified,
        },
        true,
    );
    eprintln!("zh simplified => {simplified:?}, events={:?}", log.snapshot());
    let simplified_text = match simplified {
        Outcome::Final(text) => text,
        Outcome::Error(error) => panic!("unexpected error {error:?}"),
    };
    // The 3 s continuous window force-cuts this fixture, stripping the
    // sentence-ending period (V01 segment policy).
    assert_eq!(simplified_text, "啊，我觉得明天可以去公园");

    let traditional = run_dictation(
        &sender,
        &audio,
        &log,
        &zh,
        StartOptions {
            chinese: true,
            script_mode: ScriptMode::Traditional,
        },
        false,
    );
    eprintln!("zh traditional => {traditional:?}");
    assert_eq!(
        match traditional {
            Outcome::Final(text) => text,
            Outcome::Error(error) => panic!("unexpected error {error:?}"),
        },
        "啊，我覺得明天可以去公園"
    );

    let mixed = test_wav("mixed_ok.wav");
    let mixed_outcome = run_dictation(
        &sender,
        &audio,
        &log,
        &mixed,
        StartOptions {
            chinese: true,
            script_mode: ScriptMode::Simplified,
        },
        false,
    );
    eprintln!("mixed => {mixed_outcome:?}");
    let mixed_text = match mixed_outcome {
        Outcome::Final(text) => text,
        Outcome::Error(error) => panic!("unexpected error {error:?}"),
    };
    assert_eq!(mixed_text, "这个 wifi 信号很好。");

    // tc_sc keeps display traditional while output is simplified; sc_tc
    // outputs traditional regardless of the display script.
    let tc_sc = run_dictation(
        &sender,
        &audio,
        &log,
        &zh,
        StartOptions {
            chinese: true,
            script_mode: ScriptMode::TraditionalDisplaySimplifiedOutput,
        },
        false,
    );
    assert_eq!(
        match tc_sc {
            Outcome::Final(text) => text,
            Outcome::Error(error) => panic!("unexpected error {error:?}"),
        },
        "啊，我觉得明天可以去公园"
    );
    let sc_tc = run_dictation(
        &sender,
        &audio,
        &log,
        &zh,
        StartOptions {
            chinese: true,
            script_mode: ScriptMode::SimplifiedDisplayTraditionalOutput,
        },
        false,
    );
    assert_eq!(
        match sc_tc {
            Outcome::Final(text) => text,
            Outcome::Error(error) => panic!("unexpected error {error:?}"),
        },
        "啊，我覺得明天可以去公園"
    );
    assert_eq!(daemon.stats().load_count(), 1);
}

#[test]
fn english_dictation_keeps_period_and_silence_is_rejected() {
    let _lock = guard();
    let audio = SimulatedAudio::new();
    let log = EventLog::new();
    let log_sink = log.clone();
    let config = DaemonConfig {
        assets_root: assets_root(),
        unload_after_idle: None,
        audio: AudioBackend::Simulated(audio.clone()),
        enabled: Arc::new(|| true),
    };
    let daemon = VoiceDaemon::spawn(config, move |event| log_sink.push(event));
    let sender = daemon.sender();

    let english = test_wav("en_think.wav");
    let outcome = run_dictation(
        &sender,
        &audio,
        &log,
        &english,
        StartOptions {
            chinese: false,
            script_mode: ScriptMode::Simplified,
        },
        false,
    );
    eprintln!("english => {outcome:?}");
    assert_eq!(
        match outcome {
            Outcome::Final(text) => text,
            Outcome::Error(error) => panic!("unexpected error {error:?}"),
        },
        "I think tomorrow is fine."
    );

    let silence = vec![0.0f32; 24_000];
    let no_speech = run_dictation(
        &sender,
        &audio,
        &log,
        &silence,
        StartOptions {
            chinese: true,
            script_mode: ScriptMode::Traditional,
        },
        false,
    );
    eprintln!("silence => {no_speech:?}");
    assert_eq!(no_speech, Outcome::Final(String::new()));
}

#[test]
fn pipe_roundtrip_finalizes_and_idle_release_reloads_models() {
    let _lock = guard();
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let id = COUNTER.fetch_add(1, Ordering::SeqCst);
    let pipe_name = format!(
        r"\\.\pipe\conime_voice_engine_test_{}_{}",
        std::process::id(),
        id
    );
    let audio = SimulatedAudio::new();
    let log = EventLog::new();
    let log_sink = log.clone();
    let config = DaemonConfig {
        assets_root: assets_root(),
        unload_after_idle: Some(Duration::from_millis(400)),
        audio: AudioBackend::Simulated(audio.clone()),
        enabled: Arc::new(|| true),
    };

    // Mirror the tray host: broadcast daemon events onto the pipe server.
    let anchor = Arc::new(OnceLock::<Arc<PipeServer>>::new());
    let sink_anchor = anchor.clone();
    let daemon = VoiceDaemon::spawn(config, move |event| {
        if let Some(server) = sink_anchor.get() {
            server.broadcast(&event);
        }
        log_sink.push(event);
    });
    let stats = daemon.stats();
    let sender = daemon.sender();
    let server = PipeServer::start(&pipe_name, move |command| {
        let _ = sender.send_command(command);
    })
    .expect("start pipe server");
    let server = Arc::new(server);
    let _ = anchor.set(server.clone());

    let mut listener = PipeStream::connect(&pipe_name, 1500).expect("connect event listener");
    let deadline = Instant::now() + Duration::from_secs(3);
    while server.client_count() == 0 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(server.client_count() > 0, "listener should register");

    let mut polled: Vec<VoiceEvent> = Vec::new();
    let wait_for = |polled: &mut Vec<VoiceEvent>,
                    listener: &mut PipeStream,
                    from: usize,
                    predicate: &dyn Fn(&VoiceEvent) -> bool,
                    timeout: Duration| {
        let deadline = Instant::now() + timeout;
        loop {
            if polled.get(from..).unwrap_or(&[]).iter().any(predicate) {
                return;
            }
            if Instant::now() >= deadline {
                panic!("timed out polling pipe events: {polled:?}");
            }
            match listener.poll_events() {
                PollResult::Events(batch) => polled.extend(batch),
                PollResult::Closed => panic!("listener pipe closed unexpectedly"),
                PollResult::Empty => std::thread::sleep(Duration::from_millis(10)),
            }
        }
    };

    let from = polled.len();
    assert!(send_command(
        &pipe_name,
        &Command::Start(StartOptions {
            chinese: false,
            script_mode: ScriptMode::Simplified,
        }),
        1500
    ));
    wait_for(
        &mut polled,
        &mut listener,
        from,
        &|event| matches!(event, VoiceEvent::State(VoiceState::Listening) | VoiceEvent::Error(_)),
        Duration::from_secs(120),
    );
    assert!(
        !polled[from..].iter().any(|event| matches!(event, VoiceEvent::Error(_))),
        "start should not fail: {:?}",
        &polled[from..]
    );

    let stop_from = polled.len();
    let english = test_wav("en_think.wav");
    audio.inject_chunks(&english, 1200);
    std::thread::sleep(Duration::from_millis(120));
    assert!(send_command(&pipe_name, &Command::Stop, 1500));
    wait_for(
        &mut polled,
        &mut listener,
        stop_from,
        &|event| matches!(event, VoiceEvent::State(VoiceState::Recognizing)),
        Duration::from_secs(20),
    );
    audio.inject_chunks(&vec![0.0f32; POST_ROLL_SAMPLES], 1200);
    wait_for(
        &mut polled,
        &mut listener,
        stop_from,
        &|event| matches!(event, VoiceEvent::Final(_) | VoiceEvent::Error(_)),
        Duration::from_secs(120),
    );
    let final_text = polled[stop_from..].iter().find_map(|event| match event {
        VoiceEvent::Final(text) => Some(text.clone()),
        _ => None,
    });
    eprintln!("pipe final => {final_text:?}");
    assert_eq!(final_text.as_deref(), Some("I think tomorrow is fine."));
    assert_eq!(stats.load_count(), 1);
    assert!(stats.loaded());

    // After the short idle timeout the models must be released.
    let deadline = Instant::now() + Duration::from_secs(10);
    while stats.loaded() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!stats.loaded(), "models should be released when idle");
    assert!(stats.unload_count() >= 1);

    // Focus loss while armed disarms pre-roll and stops capture.
    assert!(send_command(&pipe_name, &Command::Focus(true), 1500));
    std::thread::sleep(Duration::from_millis(80));
    assert!(audio.is_running(), "pre-roll capture should be armed");
    assert!(send_command(&pipe_name, &Command::Focus(false), 1500));
    let deadline = Instant::now() + Duration::from_secs(3);
    while audio.is_running() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!audio.is_running(), "capture should stop on focus loss");

    // A later request transparently reloads the models.
    let reload_from = polled.len();
    assert!(send_command(
        &pipe_name,
        &Command::Start(StartOptions {
            chinese: false,
            script_mode: ScriptMode::Simplified,
        }),
        1500
    ));
    wait_for(
        &mut polled,
        &mut listener,
        reload_from,
        &|event| matches!(event, VoiceEvent::State(VoiceState::Listening) | VoiceEvent::Error(_)),
        Duration::from_secs(120),
    );
    assert!(
        !polled[reload_from..].iter().any(|event| matches!(event, VoiceEvent::Error(_))),
        "reload should not fail: {:?}",
        &polled[reload_from..]
    );
    assert_eq!(stats.load_count(), 2);
    assert!(stats.loaded());
    let cancel_from = polled.len();
    assert!(send_command(&pipe_name, &Command::Cancel, 1500));
    wait_for(
        &mut polled,
        &mut listener,
        cancel_from,
        &|event| matches!(event, VoiceEvent::State(VoiceState::Idle)),
        Duration::from_secs(10),
    );
    drop(listener);
    let _ = &log;
}

#[test]
fn preload_keeps_models_resident_and_first_start_reuses_them() {
    let _lock = guard();
    let audio = SimulatedAudio::new();
    let log = EventLog::new();
    let log_sink = log.clone();
    let config = DaemonConfig {
        assets_root: assets_root(),
        unload_after_idle: None,
        audio: AudioBackend::Simulated(audio.clone()),
        enabled: Arc::new(|| true),
    };
    let daemon = VoiceDaemon::spawn(config, move |event| log_sink.push(event));
    let stats = daemon.stats();
    let sender = daemon.sender();

    assert!(sender.preload());
    let deadline = Instant::now() + Duration::from_secs(120);
    while !stats.loaded() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(stats.loaded(), "preload should load models before first use");
    assert_eq!(stats.load_count(), 1);

    // No idle timeout: already loaded models are never dropped between uses.
    std::thread::sleep(Duration::from_millis(300));
    assert!(stats.loaded());
    assert_eq!(stats.unload_count(), 0);

    let zh = test_wav("zh_filler.wav");
    let outcome = run_dictation(
        &sender,
        &audio,
        &log,
        &zh,
        StartOptions {
            chinese: true,
            script_mode: ScriptMode::Simplified,
        },
        false,
    );
    assert!(matches!(outcome, Outcome::Final(ref text) if !text.is_empty()));
    assert_eq!(stats.load_count(), 1, "first start must reuse preloaded models");
    assert!(stats.loaded());

    // Disabling voice input releases the resident models promptly.
    assert!(sender.release_models());
    let deadline = Instant::now() + Duration::from_secs(5);
    while stats.loaded() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!stats.loaded());
    assert_eq!(stats.unload_count(), 1);
}

#[test]
fn start_while_models_load_emits_initializing_and_buffers_audio() {
    let _lock = guard();
    let audio = SimulatedAudio::new();
    let log = EventLog::new();
    let log_sink = log.clone();
    let config = DaemonConfig {
        assets_root: assets_root(),
        unload_after_idle: None,
        audio: AudioBackend::Simulated(audio.clone()),
        enabled: Arc::new(|| true),
    };
    let daemon = VoiceDaemon::spawn(config, move |event| log_sink.push(event));
    let stats = daemon.stats();
    let sender = daemon.sender();

    let from = log.len();
    assert!(sender.start(StartOptions {
        chinese: true,
        script_mode: ScriptMode::Simplified,
    }));
    log.wait_event(from, Duration::from_secs(10), |event| {
        matches!(event, VoiceEvent::State(VoiceState::Initializing))
    });
    assert!(
        !log.snapshot().iter().skip(from).any(|event| matches!(
            event,
            VoiceEvent::Error(_) | VoiceEvent::State(VoiceState::Listening)
        )),
        "start must not fail or claim ready before loading finishes: {:?}",
        log.snapshot()
    );

    // Speak while the models are still loading; the daemon must buffer the
    // audio and replay it into the recognizer once the models are ready.
    let zh = test_wav("zh_filler.wav");
    audio.inject_chunks(&zh, 1600);
    log.wait_event(from, Duration::from_secs(120), |event| {
        matches!(event, VoiceEvent::State(VoiceState::Listening))
    });
    assert!(
        !log.snapshot()
            .iter()
            .skip(from)
            .any(|event| matches!(event, VoiceEvent::Error(_))),
        "loading should not surface as a failure: {:?}",
        log.snapshot()
    );

    assert!(sender.stop());
    log.wait_event(from, Duration::from_secs(10), |event| {
        matches!(event, VoiceEvent::State(VoiceState::Recognizing))
    });
    audio.inject_chunks(&vec![0.0f32; POST_ROLL_SAMPLES], 1600);
    let outcome = log.wait_outcome(from, Duration::from_secs(90));
    assert_eq!(outcome, Outcome::Final("啊，我觉得明天可以去公园".to_string()));
    log.wait_event(from, Duration::from_secs(10), |event| {
        matches!(event, VoiceEvent::State(VoiceState::Idle))
    });
    assert_eq!(stats.load_count(), 1);
    assert!(stats.loaded());
}

#[test]
fn vad_extracts_only_speech_segments() {
    let vad_path = assets_root()
        .join("sherpa")
        .join("silero_vad.onnx");
    let config = VadModelConfig {
        silero_vad: SileroVadModelConfig {
            model: Some(vad_path.to_string_lossy().into_owned()),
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
    let vad = VoiceActivityDetector::create(&config, 30.0).expect("create silero vad");

    assert!(extract_speech_segments(&vad, &[]).is_none());
    assert!(extract_speech_segments(&vad, &vec![0.0f32; 48_000]).is_none());

    // Deterministic low-level background noise must not hallucinate speech.
    let mut state = 0x1234_5678u32;
    let noise: Vec<f32> = (0..48_000)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            ((state & 0xFFFF) as f32 / 32768.0 - 1.0) * 0.002
        })
        .collect();
    assert!(extract_speech_segments(&vad, &noise).is_none());

    let speech = test_wav("zh_filler.wav");
    let extracted = extract_speech_segments(&vad, &speech).expect("speech detected");
    assert!(extracted.len() > 8_000, "extracted {}", extracted.len());

    let mut padded = vec![0.0f32; 8_000];
    padded.extend_from_slice(&speech);
    padded.extend(std::iter::repeat(0.0f32).take(8_000));
    let trimmed = extract_speech_segments(&vad, &padded).expect("padded speech detected");
    assert!(trimmed.len() < padded.len(), "silence should be trimmed");
    assert!(trimmed.len() > 8_000);
}
