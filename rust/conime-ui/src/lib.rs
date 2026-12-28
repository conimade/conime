#![cfg(windows)]

pub mod animation;
mod candidate_window;
mod floating_bar;
mod layered;
mod virtual_keyboard;
mod voice_capsule;
mod window_band;

pub use candidate_window::{
    prewarm_candidate_font, CandidateWindow, WindowJoinEdge, CANDIDATE_STREAM_MESSAGE,
};
pub use floating_bar::{FloatingBarAction, FloatingBarState, FloatingBarWindow};
pub use virtual_keyboard::{
    next_virtual_key_color, Attachment, VirtualKeyboard, VIRTUAL_KEY_COLOR_COUNT,
};
pub use voice_capsule::{
    caret_anchor, host_window_anchor, resolve_voice_anchor, screen_ext_anchor, text_ext_anchor,
    VoiceCapsule, VoiceCapsuleWindow,
};
pub use window_band::{
    create_ime_window, create_ime_window_for_band, create_window_matching_host_band,
    foreground_window_band, host_window_band, normalize_band, query_window_band,
    raise_overlay_topmost, window_band,
    BandAwareWindow, BandWindowAction, IME_OVERLAY_EX_STYLE, ZBID_DEFAULT, ZBID_DESKTOP,
    ZBID_IMMERSIVE_INAPP, ZBID_IMMERSIVE_SYSTEM, ZBID_SYSTEM_TOOLS, ZBID_UIACCESS,
};
