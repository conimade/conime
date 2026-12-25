#![cfg(windows)]

pub mod animation;
mod candidate_window;
mod host_window;
mod layered;
mod virtual_keyboard;
mod voice_capsule;

pub use candidate_window::{
    prewarm_candidate_font, CandidateWindow, WindowJoinEdge, CANDIDATE_STREAM_MESSAGE,
};
pub use virtual_keyboard::{next_virtual_key_color, Attachment, VirtualKeyboard, VIRTUAL_KEY_COLOR_COUNT};
pub use voice_capsule::VoiceCapsule;
