pub use conime_voice_protocol as protocol;

pub mod audio_frontend;
pub mod segmenter;

#[cfg(feature = "engine")]
pub mod audio_capture;

#[cfg(all(windows, feature = "engine"))]
pub mod engine;

#[cfg(all(windows, feature = "engine"))]
pub use engine::{
    model_files_present, resolve_assets_root, start_voice_host, DaemonConfig, DaemonSender,
    ModelStats, VoiceDaemon, VoiceHost,
};
