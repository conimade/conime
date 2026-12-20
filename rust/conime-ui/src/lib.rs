#![cfg(windows)]

pub mod animation;
mod candidate_window;
mod layered;
mod virtual_keyboard;

pub use candidate_window::{CandidateWindow, WindowJoinEdge};
pub use virtual_keyboard::{next_virtual_key_color, Attachment, VirtualKeyboard, VIRTUAL_KEY_COLOR_COUNT};
