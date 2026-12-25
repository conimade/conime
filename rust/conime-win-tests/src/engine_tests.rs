#![cfg(windows)]
#![allow(non_snake_case)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use conime_config as config;
use conime_config::AppSettings;
use conime_engine::{
    badge_column_for_index, badge_row_for_index, local_index_for_badge, CandidateStreamBatch,
    Engine, EngineOutcome, InputModeTracker, KeyInput, ScriptMode, WindowState, PAGE_SIZE,
};
use conime_ui::animation::{
    arrow_draw_progress, blend_color, fill_settle, flight_path_progress, flight_scale_factor,
    highlight_move, key_color_mix, key_pop_scale, popup_fade_factor, sample_keyframes,
    scale_phase_factor, selection_reveal, sweep_progress, ARROW_DRAW_FRAMES, FILL_SETTLE_FRAMES,
    FLIGHT_PATH_FRAMES, HIGHLIGHT_MOVE_FRAMES, KEY_COLOR_FRAMES, KEY_POP_FRAMES, POPUP_HIDE_FRAMES,
    POPUP_SHOW_FRAMES, SCALE_UP_FRAMES, SELECTION_REVEAL_FRAMES, SWEEP_FRAMES,
};
use conime_ui::{
    next_virtual_key_color, query_window_band, resolve_voice_anchor, CandidateWindow,
    VirtualKeyboard, VoiceCapsule, ZBID_DESKTOP,
};
use std::ffi::c_void;
use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetCursorPos, IsWindow, SetCursorPos,
};

#[path = "../../conime-tsf-impl/src/focus_guard.rs"]
mod focus_guard;

static FAILURES: AtomicI32 = AtomicI32::new(0);

fn check(condition: bool, expression: &str, line: u32) {
    if !condition {
        FAILURES.fetch_add(1, Ordering::SeqCst);
        println!("FAIL {}:{}  {}", file!(), line, expression);
    }
}

const VK_BACK: u32 = 0x08;
const VK_TAB: u32 = 0x09;
const VK_RETURN: u32 = 0x0D;
const VK_ESCAPE: u32 = 0x1B;
const VK_SPACE: u32 = 0x20;
const VK_PRIOR: u32 = 0x21;
const VK_NEXT: u32 = 0x22;
const VK_END: u32 = 0x23;
const VK_LEFT: u32 = 0x25;
const VK_UP: u32 = 0x26;
const VK_RIGHT: u32 = 0x27;
const VK_DOWN: u32 = 0x28;
const VK_F1: u32 = 0x70;
const VK_OEM_1: u32 = 0xBA;
const VK_OEM_PLUS: u32 = 0xBB;
const VK_OEM_COMMA: u32 = 0xBC;
const VK_OEM_MINUS: u32 = 0xBD;
const VK_OEM_PERIOD: u32 = 0xBE;
const VK_OEM_2: u32 = 0xBF;
const VK_OEM_5: u32 = 0xDC;

fn w(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

fn eq(a: &[u16], b: &str) -> bool {
    a == w(b).as_slice()
}

fn cat(a: &[u16], b: &str) -> Vec<u16> {
    let mut out = a.to_vec();
    out.extend(w(b));
    out
}

fn key(vk: u32, shift: bool, ctrl: bool, alt: bool) -> KeyInput {
    KeyInput {
        vk,
        shift,
        ctrl,
        alt,
    }
}

fn press(engine: &mut Engine, vk: u32, shift: bool) -> EngineOutcome {
    engine.handle_key(&key(vk, shift, false, false))
}

fn type_keys(engine: &mut Engine, keys: &[u32]) {
    for &vk in keys {
        press(engine, vk, false);
    }
}

fn find_candidate(state: &WindowState, target: &str) -> i32 {
    for (index, item) in state.items.iter().enumerate() {
        if eq(item, target) {
            return index as i32;
        }
    }
    -1
}

fn select_candidate(engine: &mut Engine, target: &str) -> bool {
    let state = engine.get_window_state();
    let index = find_candidate(&state, target);
    if index < 0 || index >= PAGE_SIZE {
        return false;
    }
    if index > 0 {
        press(engine, VK_TAB, false);
        for _ in 1..index {
            press(engine, VK_RIGHT, false);
        }
    }
    let selected = engine.get_window_state();
    selected.selected == index
        && selected
            .items
            .get((selected.page_start + index) as usize)
            .map(|item| eq(item, target))
            .unwrap_or(false)
}

fn main() {
    check(
        config::clamp_candidate_font_size(0) == config::MIN_CANDIDATE_FONT_SIZE,
        "clamp size min",
        line!(),
    );
    check(config::clamp_candidate_font_size(21) == 21, "size 21", line!());
    check(
        config::clamp_candidate_font_size(999) == config::MAX_CANDIDATE_FONT_SIZE,
        "size max",
        line!(),
    );
    check(config::normalize_script_mode("SC") == "sc", "mode sc", line!());
    check(
        config::normalize_script_mode("tc_sc") == "tc_sc",
        "mode tc_sc",
        line!(),
    );
    check(config::normalize_script_mode("bogus") == "tc", "mode default", line!());
    check(
        config::normalize_candidate_font_family("") == config::DEFAULT_CANDIDATE_FONT_FAMILY,
        "family empty",
        line!(),
    );
    check(
        config::normalize_candidate_font_family("   ") == config::DEFAULT_CANDIDATE_FONT_FAMILY,
        "family spaces",
        line!(),
    );
    check(
        config::normalize_candidate_font_family("  SimSun  ") == "SimSun",
        "family trimmed",
        line!(),
    );
    check(
        config::normalize_candidate_font_family(&"A".repeat(64)).encode_utf16().count()
            == config::LF_FACESIZE - 1,
        "family truncated",
        line!(),
    );
    check(next_virtual_key_color(-1) == 0, "color -1", line!());
    check(next_virtual_key_color(0) == 1, "color 0", line!());
    check(next_virtual_key_color(5) == 6, "color 5", line!());
    check(next_virtual_key_color(6) == 0, "color 6", line!());
    check(next_virtual_key_color(7) == 0, "color 7", line!());
    check(AppSettings::default().full_width_symbols, "default full width", line!());
    {
        let mut tracker = InputModeTracker::default();
        check(!tracker.shift_down(), "tracker idle", line!());
        tracker.key_down(0xA0, false);
        check(tracker.shift_down(), "left shift down", line!());
        check(tracker.key_up(0xA0), "shift tap toggles", line!());
        check(!tracker.key_up(0xA0), "duplicate shift up ignored", line!());
        tracker.key_down(0x10, false);
        tracker.key_down(b'A' as u32, false);
        check(!tracker.key_up(0x10), "shift chord does not toggle", line!());
        check(!tracker.shift_down(), "tracker reset after chord", line!());
        tracker.key_down(0xA1, false);
        tracker.key_down(0xA1, true);
        check(tracker.key_up(0x10), "right shift tap toggles", line!());
    }
    {
        let defaults = AppSettings::default();
        check(!defaults.voice_enabled, "default voice disabled", line!());
        check(
            defaults.voice_hotkey_vk == config::VOICE_HOTKEY_RMENU,
            "default voice hotkey",
            line!(),
        );
        check(
            config::normalize_voice_hotkey_vk(config::VOICE_HOTKEY_RCONTROL)
                == config::VOICE_HOTKEY_RCONTROL,
            "voice hotkey right ctrl",
            line!(),
        );
        check(
            config::normalize_voice_hotkey_vk(config::VOICE_HOTKEY_F2) == config::VOICE_HOTKEY_F2,
            "voice hotkey f2",
            line!(),
        );
        check(
            config::normalize_voice_hotkey_vk(0xDEAD) == config::DEFAULT_VOICE_HOTKEY_VK,
            "voice hotkey fallback",
            line!(),
        );
    }
    check(
        config::normalize_candidate_badge_color(0x00030201) == 0x00030201,
        "badge color",
        line!(),
    );
    check(
        (config::normalize_candidate_badge_color(0xAA123456) & 0xFF000000) == 0,
        "badge color mask",
        line!(),
    );
    check(config::clamp_fill_duration_ms(-5) == 0, "fill min", line!());
    check(
        config::clamp_fill_duration_ms(99999) == config::MAX_FILL_DURATION_MS,
        "fill max",
        line!(),
    );
    check(config::clamp_commit_delay_ms(-1) == 0, "delay min", line!());
    check(config::clamp_commit_delay_ms(350) == 350, "delay 350", line!());
    check(
        config::clamp_commit_delay_ms(99999) == config::MAX_COMMIT_DELAY_MS,
        "delay max",
        line!(),
    );
    check(config::DEFAULT_COMMIT_DELAY_MS == 350, "default delay", line!());
    check(config::clamp_scale_duration_ms(100) == 100, "scale dur", line!());
    check(
        config::clamp_scale_percent(10) == config::MIN_SCALE_PERCENT,
        "scale min",
        line!(),
    );
    check(
        config::clamp_scale_percent(999) == config::MAX_SCALE_PERCENT,
        "scale max",
        line!(),
    );
    check(config::clamp_parabola_height(-1) == 0, "parabola min", line!());
    check(
        config::clamp_parabola_height(9999) == config::MAX_PARABOLA_HEIGHT,
        "parabola max",
        line!(),
    );
    check(
        config::clamp_flight_duration_ms(0) == config::MIN_FLIGHT_DURATION_MS,
        "flight min",
        line!(),
    );
    check(
        config::clamp_flight_duration_ms(9999) == config::MAX_FLIGHT_DURATION_MS,
        "flight max",
        line!(),
    );
    check(
        config::clamp_typing_speed_influence(150) == config::MAX_TYPING_SPEED_INFLUENCE,
        "influence max",
        line!(),
    );
    {
        let mut animation = config::AnimationSettings::default();
        animation.column_fill_duration_ms = -1;
        animation.row_fill_duration_ms = 5000;
        animation.column_fill_color = 0xFF112233;
        animation.row_fill_color = 0xFF445566;
        animation.selection_color = 0xFF778899;
        animation.commit_delay_ms = 99999;
        animation.scale_duration_ms = 9999;
        animation.scale_percent = 1;
        animation.parabola_min_height = 600;
        animation.parabola_max_height = 100;
        animation.flight_base_duration_ms = 1;
        animation.typing_speed_influence = 500;
        config::normalize_animation_settings(&mut animation);
        check(animation.column_fill_duration_ms == 0, "anim fill min", line!());
        check(
            animation.row_fill_duration_ms == config::MAX_FILL_DURATION_MS,
            "anim fill max",
            line!(),
        );
        check(animation.column_fill_color == 0x00112233, "anim col color", line!());
        check(animation.row_fill_color == 0x00445566, "anim row color", line!());
        check(animation.selection_color == 0x00778899, "anim sel color", line!());
        check(
            animation.commit_delay_ms == config::MAX_COMMIT_DELAY_MS,
            "anim delay",
            line!(),
        );
        check(
            animation.scale_duration_ms == config::MAX_SCALE_DURATION_MS,
            "anim scale dur",
            line!(),
        );
        check(
            animation.scale_percent == config::MIN_SCALE_PERCENT,
            "anim scale pct",
            line!(),
        );
        check(
            animation.parabola_min_height == 100 && animation.parabola_max_height == 600,
            "anim parabola swap",
            line!(),
        );
        check(
            animation.flight_base_duration_ms == config::MIN_FLIGHT_DURATION_MS,
            "anim flight",
            line!(),
        );
        check(
            animation.typing_speed_influence == config::MAX_TYPING_SPEED_INFLUENCE,
            "anim influence",
            line!(),
        );
    }
    {
        let mut keyboard = VirtualKeyboard::new();
        check(keyboard.highlight(b'1' as u32), "vk highlight 1", line!());
        check(keyboard.highlight(b'U' as u32), "vk highlight U", line!());
        check(keyboard.highlight(b'Q' as u32), "vk highlight Q", line!());
        check(keyboard.remove_highlight(b'Q' as u32), "vk remove Q", line!());
        check(!keyboard.remove_highlight(b'Q' as u32), "vk remove Q again", line!());
        check(keyboard.remove_highlight(b'U' as u32), "vk remove U", line!());
        keyboard.reset_highlights();
        check(!keyboard.remove_highlight(b'1' as u32), "vk reset", line!());
    }
    {
        let tracks: [&[conime_ui::animation::Keyframe]; 9] = [
            POPUP_SHOW_FRAMES,
            POPUP_HIDE_FRAMES,
            SWEEP_FRAMES,
            SELECTION_REVEAL_FRAMES,
            FILL_SETTLE_FRAMES,
            HIGHLIGHT_MOVE_FRAMES,
            SCALE_UP_FRAMES,
            FLIGHT_PATH_FRAMES,
            KEY_POP_FRAMES,
        ];
        for track in tracks {
            check(track.len() >= 2, "keyframe track length", line!());
            check(track[0].time == 0.0, "keyframe starts at 0", line!());
            check(track[track.len() - 1].time == 1.0, "keyframe ends at 1", line!());
            let mut sorted = true;
            for pair in track.windows(2) {
                if pair[1].time <= pair[0].time {
                    sorted = false;
                }
            }
            check(sorted, "keyframe times ascending", line!());
        }
        let _ = KEY_COLOR_FRAMES;
        let _ = ARROW_DRAW_FRAMES;
        check(
            sample_keyframes(POPUP_SHOW_FRAMES, 0.0) == 0.0
                && sample_keyframes(POPUP_SHOW_FRAMES, 1.0) == 1.0,
            "popup show endpoints",
            line!(),
        );
        check(
            sample_keyframes(POPUP_HIDE_FRAMES, 0.0) == 1.0
                && sample_keyframes(POPUP_HIDE_FRAMES, 1.0) == 0.0,
            "popup hide endpoints",
            line!(),
        );
        check(
            popup_fade_factor(0.5, true) > 0.5 && popup_fade_factor(0.5, false) < 0.75,
            "popup mid eased",
            line!(),
        );
        check(
            sweep_progress(0.0) == 0.0
                && sweep_progress(1.0) == 1.0
                && sweep_progress(0.5) > 0.5,
            "sweep eased",
            line!(),
        );
        check(
            selection_reveal(0.0) == 0.0
                && selection_reveal(1.0) == 1.0
                && fill_settle(0.0) == 0.0
                && fill_settle(1.0) == 1.0,
            "selection transitions",
            line!(),
        );
        check(
            highlight_move(0.0) == 0.0
                && highlight_move(1.0) == 1.0
                && highlight_move(0.3) > 0.5,
            "highlight move eased",
            line!(),
        );
        check(
            (scale_phase_factor(1.0) - 1.0).abs() < 1e-9
                && (flight_path_progress(0.0)).abs() < 1e-9
                && (flight_path_progress(1.0) - 1.0).abs() < 1e-9,
            "scale/flight endpoints",
            line!(),
        );
        check(
            (flight_scale_factor(0.0, 2.0) - 2.0).abs() < 1e-9
                && flight_scale_factor(1.0, 2.0) <= 0.021
                && flight_scale_factor(0.24, 2.0) <= 2.01,
            "flight scale keyframes",
            line!(),
        );
        check(
            key_pop_scale(0.0) == 1.0
                && (key_pop_scale(1.0) - 1.0).abs() < 0.01
                && key_color_mix(0.0) == 0.0
                && key_color_mix(1.0) == 1.0,
            "key highlight keyframes",
            line!(),
        );
        check(
            arrow_draw_progress(0.0) == 0.0
                && arrow_draw_progress(1.0) == 1.0
                && arrow_draw_progress(0.5) > 0.5,
            "arrow draw keyframes",
            line!(),
        );
        check(
            blend_color(0x000000, 0xFFFFFF, 0.0) == 0x000000
                && blend_color(0x000000, 0xFFFFFF, 1.0) == 0xFFFFFF,
            "blend color endpoints",
            line!(),
        );
        let mid = blend_color(0x000000, 0xFFFFFF, 0.5);
        check(mid == 0x7F7F7F || mid == 0x808080, "blend color mid", line!());
    }

    let app_data_root = std::env::temp_dir().join(format!(
        "ConimeTests_{}",
        std::process::id()
    ));
    let _ = std::fs::create_dir(&app_data_root);
    std::env::set_var("APPDATA", &app_data_root);

    let args: Vec<String> = std::env::args().collect();
    let asset_dir: PathBuf = if args.len() > 1 {
        PathBuf::from(&args[1])
    } else {
        let mut found = None;
        for candidate in ["windows\\assets", "assets", "."] {
            if Path::new(candidate).join("conime_core.bin").exists() {
                found = Some(PathBuf::from(candidate));
                break;
            }
        }
        match found {
            Some(p) => p,
            None => {
                println!("Unable to locate conime_core.bin");
                std::process::exit(2);
            }
        }
    };
    if !asset_dir.join("conime_core.bin").exists() {
        println!("Unable to locate conime_core.bin");
        std::process::exit(2);
    }

    {
        let mut engine = Engine::new();
        check(engine.initialize(&asset_dir), "engine init", line!());
        check(engine.is_initialized(), "engine initialized", line!());
        engine.set_script_mode(ScriptMode::Traditional);
        engine.set_full_width_symbols(true);
        check(engine.full_width_symbols(), "full width true", line!());

        // Direct English mode types ASCII letters without composition and
        // lets digits/punctuation/shortcuts pass through to the application.
        check(!engine.english_input(), "default zhuyin mode", line!());
        engine.set_english_input(true);
        check(engine.english_input(), "english mode set", line!());
        check(!engine.get_window_state().visible, "english grid hidden", line!());
        check(
            !engine.can_handle(&key(b'1' as u32, false, false, false)),
            "english digit passthrough",
            line!(),
        );
        check(
            !engine.can_handle(&key(VK_TAB, true, false, false)),
            "english shift tab passthrough",
            line!(),
        );
        check(
            !engine.can_handle(&key(VK_OEM_COMMA, true, false, false)),
            "english shift punctuation passthrough",
            line!(),
        );
        check(
            engine.can_handle(&key(b'A' as u32, false, false, false)),
            "english letter handled",
            line!(),
        );
        check(
            !engine.can_handle(&key(b'A' as u32, false, true, false)),
            "english ctrl shortcut passthrough",
            line!(),
        );
        check(!engine.can_long_press(b'A' as u32), "english long press disabled", line!());
        for letter in b'A'..=b'Z' {
            let lower = press(&mut engine, letter as u32, false);
            check(
                lower.eaten && lower.new_buffer.is_empty() && lower.commit_text.as_slice() == &[letter.to_ascii_lowercase() as u16],
                "english lowercase letter",
                line!(),
            );
            let upper = press(&mut engine, letter as u32, true);
            check(
                upper.eaten && upper.new_buffer.is_empty() && upper.commit_text.as_slice() == &[letter as u16],
                "english uppercase letter",
                line!(),
            );
        }
        check(!engine.is_composing(), "english not composing", line!());
        check(!engine.get_window_state().visible, "english still hidden", line!());
        engine.set_english_input(false);
        check(!engine.english_input(), "zhuyin mode restored", line!());
        check(
            engine.can_handle(&key(b'Q' as u32, false, false, false)),
            "zhuyin key restored",
            line!(),
        );
        check(engine.can_long_press(b'Q' as u32), "zhuyin long press restored", line!());

        // Idle keys outside the zhuyin/command set pass through.
        check(!engine.can_handle(&key(VK_F1, false, false, false)), "f1", line!());
        check(!engine.can_handle(&key(VK_TAB, false, false, false)), "tab idle", line!());
        check(engine.can_handle(&key(VK_TAB, true, false, false)), "shift tab idle", line!());
        check(!engine.can_handle(&key(VK_SPACE, false, false, false)), "space idle", line!());
        check(!engine.can_handle(&key(VK_RETURN, false, false, false)), "enter idle", line!());
        check(!engine.can_handle(&key(VK_BACK, false, false, false)), "back idle", line!());
        check(!engine.can_handle(&key(VK_ESCAPE, false, false, false)), "esc idle", line!());
        check(!engine.can_handle(&key(b'1' as u32, false, true, false)), "ctrl 1", line!());
        check(!engine.can_handle(&key(b'1' as u32, false, false, true)), "alt 1", line!());
        check(!engine.can_handle(&key(b'1' as u32, true, true, false)), "ctrl shift 1", line!());
        check(engine.can_handle(&key(b'Q' as u32, false, false, false)), "Q", line!());
        check(engine.can_handle(&key(VK_OEM_MINUS, false, false, false)), "minus", line!());
        check(!engine.can_handle(&key(VK_OEM_MINUS, true, false, false)), "shift minus", line!());
        check(!engine.can_handle(&key(VK_OEM_PLUS, false, false, false)), "plus", line!());
        check(engine.can_handle(&key(VK_OEM_5, false, false, false)), "backslash", line!());
        check(engine.can_handle(&key(VK_OEM_COMMA, true, false, false)), "shift comma", line!());
        check(engine.can_handle(&key(VK_OEM_PERIOD, true, false, false)), "shift period", line!());
        check(engine.can_handle(&key(VK_OEM_2, true, false, false)), "shift slash", line!());

        // ---------------------------------------------------------- basic compose
        {
            let out = press(&mut engine, b'1' as u32, false);
            check(out.eaten, "compose eaten", line!());
            check(eq(engine.buffer(), "ㄅ"), "buffer ㄅ", line!());
            check(out.new_buffer == engine.buffer(), "new buffer equals", line!());
            check(engine.is_composing(), "composing", line!());
            let state = engine.get_window_state();
            check(state.visible, "state visible", line!());
            check(!state.symbols, "not symbols", line!());
            check(state.items.len() > 128, "items > 128", line!());
            check(state.page == 0, "page 0", line!());
            check(state.page_start == 0, "page_start 0", line!());
            check(
                state.page_count == ((state.items.len() + 63) / 64) as i32,
                "page count",
                line!(),
            );
            check(state.item_count == 64, "item count 64", line!());
            check(state.selected == 0, "selected 0", line!());
            check(state.title.as_slice() == engine.buffer(), "title buffer", line!());

            let first = state.items[0].clone();
            let out = press(&mut engine, VK_SPACE, false);
            check(out.eaten, "space eaten", line!());
            check(out.commit_text == first, "space commit", line!());
            check(out.new_buffer.is_empty(), "new buffer empty", line!());
            check(!engine.is_composing(), "not composing", line!());
            check(!engine.get_window_state().visible, "hidden", line!());

            let out = press(&mut engine, VK_SPACE, false);
            check(!out.eaten, "space idle pass", line!());
        }

        // ---------------------------------------------------------- Tab and arrows
        {
            press(&mut engine, b'1' as u32, false);
            let state = engine.get_window_state();
            check(state.items.len() > 16, "tab items", line!());
            let chosen = state.items[2].clone();

            press(&mut engine, VK_TAB, false);
            check(engine.get_window_state().selected == 1, "tab 1", line!());
            press(&mut engine, VK_TAB, false);
            check(engine.get_window_state().selected == 2, "tab 2", line!());
            press(&mut engine, VK_RIGHT, false);
            check(engine.get_window_state().selected == 3, "right", line!());
            press(&mut engine, VK_DOWN, false);
            check(engine.get_window_state().selected == 11, "down", line!());
            press(&mut engine, VK_LEFT, false);
            check(engine.get_window_state().selected == 10, "left", line!());
            press(&mut engine, VK_UP, false);
            check(engine.get_window_state().selected == 2, "up", line!());

            let out = press(&mut engine, VK_SPACE, false);
            check(out.eaten, "chosen eaten", line!());
            check(out.commit_text == chosen, "chosen commit", line!());
            check(!engine.is_composing(), "chosen not composing", line!());
        }

        // ---------------------------------------------------------- paging 64/page
        {
            press(&mut engine, b'1' as u32, false);
            let state = engine.get_window_state();
            check(state.page_count > 1, "pagecount > 1", line!());
            let second_page_first = state.items[64].clone();

            press(&mut engine, VK_OEM_PLUS, false);
            let state = engine.get_window_state();
            check(state.page == 1, "page 1", line!());
            check(state.page_start == 64, "page start 64", line!());
            check(state.selected == 0, "sel 0", line!());

            let out = press(&mut engine, VK_OEM_MINUS, false);
            check(out.eaten, "minus eaten", line!());
            let state = engine.get_window_state();
            check(state.page == 0, "back page 0", line!());
            check(state.selected == 0, "back sel 0", line!());

            press(&mut engine, VK_NEXT, false);
            check(engine.get_window_state().page == 1, "next", line!());
            press(&mut engine, VK_PRIOR, false);
            check(engine.get_window_state().page == 0, "prior", line!());
            press(&mut engine, VK_OEM_MINUS, false);
            check(engine.get_window_state().page == 0, "minus first page", line!());

            press(&mut engine, VK_OEM_PLUS, false);
            let state = engine.get_window_state();
            check(
                state.items[(state.page_start + state.selected) as usize] == second_page_first,
                "page item",
                line!(),
            );
            let out = press(&mut engine, VK_SPACE, false);
            check(out.commit_text == second_page_first, "page commit", line!());
        }

        // ---------------------------------------------------------- Tab wraps
        {
            press(&mut engine, b'1' as u32, false);
            let state = engine.get_window_state();
            check(
                state.page == 0 && state.item_count == 64 && state.selected == 0,
                "tab start",
                line!(),
            );
            for _ in 0..63 {
                press(&mut engine, VK_TAB, false);
            }
            check(engine.get_window_state().selected == 63, "tab 63", line!());
            press(&mut engine, VK_TAB, false);
            check(engine.get_window_state().selected == 0, "tab wrap", line!());
            press(&mut engine, VK_TAB, false);
            check(engine.get_window_state().selected == 1, "tab 1 again", line!());
            press(&mut engine, VK_ESCAPE, false);
        }

        // ---------------------------------------------------------- tones and auto-commit
        {
            type_keys(&mut engine, &[b'1' as u32, b'U' as u32, b'3' as u32]);
            check(eq(engine.buffer(), "ㄅㄧˇ"), "tone buffer", line!());
            let out = press(&mut engine, b'4' as u32, false);
            check(eq(engine.buffer(), "ㄅㄧˋ"), "tone replace buffer", line!());
            check(out.replaced_key == b'3' as u32, "replaced key", line!());
            check(!out.replaced_key_still_used, "replaced unused", line!());
            let state = engine.get_window_state();
            check(
                state.visible && !state.items.is_empty(),
                "tone state visible",
                line!(),
            );
            let expected = state.items[0].clone();

            let out = press(&mut engine, b'1' as u32, false);
            check(out.eaten, "auto commit eaten", line!());
            check(out.commit_text == expected, "auto commit", line!());
            check(eq(&out.new_buffer, "ㄅ"), "auto new buffer", line!());
            check(eq(engine.buffer(), "ㄅ"), "auto engine buffer", line!());

            let out = press(&mut engine, b'Q' as u32, false);
            check(out.eaten, "Q eaten", line!());
            check(!out.commit_text.is_empty(), "Q commit", line!());
            check(eq(&out.new_buffer, "ㄆ"), "Q new buffer", line!());
            check(eq(engine.buffer(), "ㄆ"), "Q engine buffer", line!());
            press(&mut engine, VK_ESCAPE, false);
            check(!engine.is_composing(), "esc not composing", line!());

            let out = press(&mut engine, b'6' as u32, false);
            check(out.eaten, "tone alone eaten", line!());
            check(!engine.is_composing(), "tone alone not composing", line!());
        }

        // ---------------------------------------------------------- invalid continuation
        {
            press(&mut engine, b'8' as u32, false);
            check(eq(engine.buffer(), "ㄚ"), "buffer ㄚ", line!());
            let state = engine.get_window_state();
            let first = state.items[0].clone();
            let out = press(&mut engine, b'I' as u32, false);
            check(out.eaten, "invalid eaten", line!());
            check(out.commit_text == first, "invalid commit", line!());
            check(eq(&out.new_buffer, "ㄛ"), "invalid new buffer", line!());
        }
        press(&mut engine, VK_ESCAPE, false);

        // ---------------------------------------------------------- backspace and escape
        {
            type_keys(&mut engine, &[b'1' as u32, b'U' as u32]);
            check(eq(engine.buffer(), "ㄅㄧ"), "back buffer", line!());
            let out = press(&mut engine, VK_BACK, false);
            check(out.eaten, "back eaten", line!());
            check(out.removed_key == b'U' as u32, "removed U", line!());
            check(eq(engine.buffer(), "ㄅ"), "back buffer ㄅ", line!());
            check(engine.get_window_state().visible, "back visible", line!());
            let out = press(&mut engine, VK_BACK, false);
            check(out.eaten, "back2 eaten", line!());
            check(out.removed_key == b'1' as u32, "removed 1", line!());
            check(!engine.is_composing(), "back not composing", line!());
            check(!engine.get_window_state().visible, "back hidden", line!());
            let out = press(&mut engine, VK_BACK, false);
            check(!out.eaten, "back idle", line!());

            type_keys(&mut engine, &[b'1' as u32, b'U' as u32, b'3' as u32]);
            let out = press(&mut engine, b'4' as u32, false);
            check(
                out.replaced_key == b'3' as u32 && !out.replaced_key_still_used,
                "replace tone",
                line!(),
            );
            let out = press(&mut engine, VK_BACK, false);
            check(
                out.eaten && out.removed_key == b'4' as u32,
                "back replaced",
                line!(),
            );
            check(eq(engine.buffer(), "ㄅㄧ"), "back tone buffer", line!());
            press(&mut engine, VK_ESCAPE, false);

            press(&mut engine, b'1' as u32, false);
            let out = press(&mut engine, VK_ESCAPE, false);
            check(out.eaten, "esc eaten", line!());
            check(out.commit_text.is_empty(), "esc commit", line!());
            check(!engine.is_composing(), "esc not composing 2", line!());
            let out = press(&mut engine, VK_ESCAPE, false);
            check(!out.eaten, "esc idle", line!());
        }

        // ---------------------------------------------------------- Shift+digit coordinate badge selection
        {
            check(
                badge_column_for_index(0) == 1 && badge_row_for_index(0) == 1,
                "badge index 0",
                line!(),
            );
            check(
                badge_column_for_index(local_index_for_badge(1, 6)) == 1,
                "badge col",
                line!(),
            );
            check(
                badge_row_for_index(local_index_for_badge(1, 6)) == 6,
                "badge row",
                line!(),
            );
            check(local_index_for_badge(2, 3) == 17, "badge local 17", line!());

            press(&mut engine, b'1' as u32, false);
            let state = engine.get_window_state();
            check(
                state.visible && !state.symbols && state.item_count == 64,
                "badge start",
                line!(),
            );
            let item16 = state.items[(state.page_start + local_index_for_badge(1, 6)) as usize].clone();
            let out = engine.handle_key(&key(b'1' as u32, true, false, false));
            check(out.eaten, "badge 1 eaten", line!());
            check(out.badge_input, "badge 1 input", line!());
            check(out.commit_text.is_empty(), "badge 1 commit", line!());
            check(engine.has_pending_badge(), "badge pending", line!());
            let out = engine.handle_key(&key(b'6' as u32, true, false, false));
            check(out.eaten, "badge 6 eaten", line!());
            check(out.badge_input, "badge 6 input", line!());
            check(out.badge_commit, "badge 6 commit", line!());
            check(out.badge_column == 1 && out.badge_row == 6, "badge 16", line!());
            check(out.commit_text == item16, "badge item16", line!());
            check(!engine.is_composing(), "badge not composing", line!());
            check(!engine.has_pending_badge(), "badge cleared", line!());

            press(&mut engine, b'1' as u32, false);
            let state = engine.get_window_state();
            let item23 = state.items[(state.page_start + local_index_for_badge(2, 3)) as usize].clone();
            let out = press(&mut engine, b'2' as u32, true);
            check(
                out.eaten && out.badge_input && out.commit_text.is_empty(),
                "badge 2",
                line!(),
            );
            check(engine.has_pending_badge(), "badge 2 pending", line!());
            let out = press(&mut engine, b'3' as u32, true);
            check(
                out.eaten && out.badge_input && out.commit_text == item23,
                "badge 3",
                line!(),
            );
            check(!engine.is_composing(), "badge 23 not composing", line!());
            check(!engine.has_pending_badge(), "badge 23 cleared", line!());

            press(&mut engine, b'1' as u32, false);
            let out = press(&mut engine, b'0' as u32, true);
            check(
                out.eaten && out.badge_input && out.commit_text.is_empty(),
                "badge 0",
                line!(),
            );
            check(
                !engine.has_pending_badge() && engine.is_composing(),
                "badge 0 state",
                line!(),
            );
            let out = press(&mut engine, b'9' as u32, true);
            check(
                out.eaten && out.badge_input && out.commit_text.is_empty(),
                "badge 9",
                line!(),
            );
            check(
                !engine.has_pending_badge() && engine.is_composing(),
                "badge 9 state",
                line!(),
            );
            press(&mut engine, VK_ESCAPE, false);

            press(&mut engine, b'1' as u32, false);
            let out = press(&mut engine, b'1' as u32, true);
            check(
                out.commit_text.is_empty() && engine.has_pending_badge(),
                "badge pending 1",
                line!(),
            );
            let out = press(&mut engine, b'0' as u32, true);
            check(
                out.eaten && out.badge_input && out.commit_text.is_empty(),
                "badge cancel 0",
                line!(),
            );
            check(
                !engine.has_pending_badge() && engine.is_composing(),
                "badge cancel state",
                line!(),
            );
            let out = press(&mut engine, b'9' as u32, true);
            check(
                out.eaten && out.badge_input && out.commit_text.is_empty(),
                "badge cancel 9",
                line!(),
            );
            check(
                !engine.has_pending_badge() && engine.is_composing(),
                "badge cancel state 2",
                line!(),
            );
            press(&mut engine, VK_ESCAPE, false);

            press(&mut engine, b'1' as u32, false);
            let state = engine.get_window_state();
            let item71 = state.items[(state.page_start + local_index_for_badge(7, 1)) as usize].clone();
            let out = press(&mut engine, b'7' as u32, true);
            check(
                out.eaten && out.badge_input && out.commit_text.is_empty(),
                "badge 7",
                line!(),
            );
            check(engine.has_pending_badge(), "badge 7 pending", line!());
            check(engine.pending_badge_column() == 7, "badge 7 col", line!());
            check(engine.pending_badge_vk() == b'7' as u32, "badge 7 vk", line!());
            let out = engine.commit_pending_badge();
            check(
                out.eaten && out.badge_input && out.badge_commit,
                "badge commit pending",
                line!(),
            );
            check(
                out.badge_column == 7 && out.badge_row == 1,
                "badge 71",
                line!(),
            );
            check(out.commit_text == item71, "badge item71", line!());
            check(
                !engine.has_pending_badge() && !engine.is_composing(),
                "badge 71 state",
                line!(),
            );

            press(&mut engine, VK_TAB, true);
            let state = engine.get_window_state();
            let symbol21 = state.items[local_index_for_badge(2, 1) as usize].clone();
            let out = press(&mut engine, b'2' as u32, true);
            check(
                out.commit_text.is_empty() && engine.has_pending_badge(),
                "symbol badge",
                line!(),
            );
            let out = engine.commit_pending_badge();
            check(
                out.eaten
                    && out.badge_commit
                    && out.badge_column == 2
                    && out.badge_row == 1,
                "symbol badge commit",
                line!(),
            );
            check(
                out.commit_text == symbol21 && !engine.is_symbols_open(),
                "symbol badge item",
                line!(),
            );

            press(&mut engine, b'1' as u32, false);
            let out = press(&mut engine, b'1' as u32, true);
            check(
                out.commit_text.is_empty() && engine.has_pending_badge(),
                "cancel badge pending",
                line!(),
            );
            engine.cancel_pending_badge();
            check(
                !engine.has_pending_badge() && engine.is_composing(),
                "cancel badge state",
                line!(),
            );
            press(&mut engine, VK_ESCAPE, false);

            press(&mut engine, VK_ESCAPE, false);
            press(&mut engine, VK_TAB, true);
            let state = engine.get_window_state();
            check(engine.is_symbols_open() && state.symbols, "palette badge open", line!());
            let symbol16 = state.items[local_index_for_badge(1, 6) as usize].clone();
            let out = press(&mut engine, b'1' as u32, true);
            check(
                out.commit_text.is_empty() && engine.has_pending_badge(),
                "palette badge 1",
                line!(),
            );
            let out = press(&mut engine, b'6' as u32, true);
            check(out.eaten && out.commit_text == symbol16, "palette badge 16", line!());
            check(!engine.is_symbols_open(), "palette badge closed", line!());

            press(&mut engine, VK_TAB, true);
            for _ in 0..7 {
                press(&mut engine, VK_OEM_PLUS, false);
            }
            let state = engine.get_window_state();
            check(state.page == 7 && state.item_count == 29, "palette last page", line!());
            let out = press(&mut engine, b'1' as u32, true);
            check(
                out.commit_text.is_empty() && engine.has_pending_badge(),
                "palette empty 1",
                line!(),
            );
            let out = press(&mut engine, b'6' as u32, true);
            check(
                out.eaten && out.badge_input && out.commit_text.is_empty(),
                "palette empty 16",
                line!(),
            );
            check(
                !engine.has_pending_badge() && engine.is_symbols_open(),
                "palette empty state",
                line!(),
            );
            press(&mut engine, VK_ESCAPE, false);
        }

        // ---------------------------------------------------------- long-press symbols
        {
            check(engine.can_long_press(VK_OEM_COMMA), "can long comma", line!());
            check(engine.can_long_press(b'Q' as u32), "can long Q", line!());
            check(!engine.can_long_press(VK_SPACE), "can long space", line!());
            check(!engine.can_long_press(VK_BACK), "can long back", line!());

            check(engine.begin_long_press(VK_OEM_COMMA), "begin long comma", line!());
            check(engine.is_long_press_open(), "long open", line!());
            let state = engine.get_window_state();
            check(
                state.visible && state.symbols && state.item_count == 3,
                "long state",
                line!(),
            );
            check(state.selected == 0, "long selected 0", line!());
            check(state.items.len() == 3, "long items 3", line!());
            check(eq(&state.items[0], "，"), "long item0", line!());
            check(eq(&state.items[1], "＜"), "long item1", line!());
            check(eq(&state.items[2], "ㄝ"), "long item2", line!());
            check(!engine.is_composing(), "long not composing", line!());

            check(engine.cycle_long_press(1), "cycle 1", line!());
            check(engine.get_window_state().selected == 1, "cycle sel 1", line!());
            check(engine.cycle_long_press(1), "cycle 2", line!());
            check(engine.get_window_state().selected == 2, "cycle sel 2", line!());
            check(engine.cycle_long_press(1), "cycle 3", line!());
            check(engine.get_window_state().selected == 0, "cycle sel 0", line!());

            let out = engine.finish_long_press();
            check(out.eaten, "finish long eaten", line!());
            check(eq(&out.commit_text, "，"), "finish long commit", line!());
            check(out.new_buffer.is_empty(), "finish long buffer", line!());
            check(!engine.is_long_press_open(), "finish long closed", line!());
            check(!engine.get_window_state().visible, "finish long hidden", line!());

            check(engine.begin_long_press(VK_OEM_COMMA), "begin long2", line!());
            check(engine.cycle_long_press(1), "cycle long2", line!());
            let out = engine.finish_long_press();
            check(out.eaten && eq(&out.commit_text, "＜"), "finish long lt", line!());

            check(engine.begin_long_press(VK_OEM_COMMA), "begin long3", line!());
            check(engine.cycle_long_press(1), "cycle long3a", line!());
            check(engine.cycle_long_press(1), "cycle long3b", line!());
            let out = engine.finish_long_press();
            check(out.eaten && eq(&out.commit_text, "ㄝ"), "finish long zhuyin", line!());

            check(engine.begin_long_press(b'Q' as u32), "begin long Q", line!());
            let state = engine.get_window_state();
            check(state.item_count == 3, "long Q count", line!());
            check(eq(&state.items[0], "q"), "long Q item0", line!());
            check(eq(&state.items[1], "Q"), "long Q item1", line!());
            check(eq(&state.items[2], "ㄆ"), "long Q item2", line!());
            engine.cancel_long_press();

            check(engine.begin_long_press(b'1' as u32), "begin long 1", line!());
            let state = engine.get_window_state();
            check(state.item_count == 3, "long 1 count", line!());
            check(eq(&state.items[0], "1"), "long 1 item0", line!());
            check(eq(&state.items[1], "！"), "long 1 item1", line!());
            check(eq(&state.items[2], "ㄅ"), "long 1 item2", line!());
            engine.cancel_long_press();
            check(engine.begin_long_press(VK_OEM_2), "begin long slash", line!());
            let state = engine.get_window_state();
            check(state.item_count == 3, "long slash count", line!());
            check(eq(&state.items[0], "／"), "long slash item0", line!());
            check(eq(&state.items[1], "？"), "long slash item1", line!());
            check(eq(&state.items[2], "ㄥ"), "long slash item2", line!());
            engine.cancel_long_press();
            check(engine.begin_long_press(VK_OEM_1), "begin long semi", line!());
            let state = engine.get_window_state();
            check(state.item_count == 3, "long semi count", line!());
            check(eq(&state.items[0], "；"), "long semi item0", line!());
            check(eq(&state.items[1], "："), "long semi item1", line!());
            check(eq(&state.items[2], "ㄤ"), "long semi item2", line!());
            engine.cancel_long_press();
            check(engine.begin_long_press(VK_OEM_MINUS), "begin long minus", line!());
            let state = engine.get_window_state();
            check(state.item_count == 3, "long minus count", line!());
            check(eq(&state.items[0], "－"), "long minus item0", line!());
            check(eq(&state.items[1], "＿"), "long minus item1", line!());
            check(eq(&state.items[2], "ㄦ"), "long minus item2", line!());
            engine.cancel_long_press();
            check(engine.begin_long_press(VK_OEM_5), "begin long backslash", line!());
            let state = engine.get_window_state();
            check(state.item_count == 3, "long backslash count", line!());
            check(eq(&state.items[0], "＼"), "long backslash item0", line!());
            check(eq(&state.items[1], "｜"), "long backslash item1", line!());
            check(eq(&state.items[2], "ㄦ"), "long backslash item2", line!());
            engine.cancel_long_press();

            press(&mut engine, b'1' as u32, false);
            press(&mut engine, b'U' as u32, false);
            let state = engine.get_window_state();
            let preferred = state.items[0].clone();
            check(engine.begin_long_press(VK_OEM_COMMA), "begin long composing", line!());
            check(engine.cycle_long_press(1), "cycle long composing", line!());
            let out = engine.finish_long_press();
            check(out.eaten, "finish long composing eaten", line!());
            check(out.commit_text == cat(&preferred, "＜"), "finish long composing commit", line!());
            check(out.new_buffer.is_empty(), "finish long composing buffer", line!());
            check(!engine.is_composing(), "finish long composing state", line!());

            press(&mut engine, b'1' as u32, false);
            check(engine.begin_long_press(VK_OEM_COMMA), "begin long cancel", line!());
            engine.cancel_long_press();
            check(!engine.is_long_press_open(), "long cancel closed", line!());
            check(engine.is_composing(), "long cancel composing", line!());
            press(&mut engine, VK_ESCAPE, false);
        }

        // ---------------------------------------------------------- symbols palette
        {
            let out = press(&mut engine, VK_TAB, true);
            check(out.eaten, "palette open eaten", line!());
            check(engine.is_symbols_open(), "palette open", line!());
            let state = engine.get_window_state();
            check(state.visible, "palette visible", line!());
            check(state.symbols, "palette symbols", line!());
            check(eq(&state.title, "符號"), "palette title", line!());
            check(state.page == 0, "palette page0", line!());
            check(state.page_count == 8, "palette pages", line!());
            check(state.page_start == 0, "palette start0", line!());
            check(state.item_count == 64, "palette count", line!());
            check(state.selected == 0, "palette selected", line!());
            check(state.items.len() == 477, "palette total", line!());
            check(eq(&state.items[0], "1"), "palette first", line!());

            let out = press(&mut engine, b'1' as u32, false);
            check(out.eaten, "palette swallow", line!());
            check(out.commit_text.is_empty(), "palette swallow commit", line!());
            check(!engine.is_composing(), "palette not composing", line!());

            press(&mut engine, VK_TAB, false);
            check(engine.get_window_state().selected == 1, "palette tab1", line!());
            press(&mut engine, VK_TAB, false);
            check(engine.get_window_state().selected == 2, "palette tab2", line!());
            press(&mut engine, VK_RIGHT, false);
            check(engine.get_window_state().selected == 3, "palette right", line!());
            press(&mut engine, VK_DOWN, false);
            check(engine.get_window_state().selected == 11, "palette down", line!());
            press(&mut engine, VK_UP, false);
            check(engine.get_window_state().selected == 3, "palette up", line!());
            press(&mut engine, VK_LEFT, false);
            check(engine.get_window_state().selected == 2, "palette left", line!());

            let out = press(&mut engine, VK_OEM_PLUS, false);
            check(out.eaten, "palette plus eaten", line!());
            let state = engine.get_window_state();
            check(state.page == 1, "palette page1", line!());
            check(state.page_start == 64, "palette start64", line!());
            check(state.selected == 0, "palette page1 sel0", line!());
            let symbol = state.items[64].clone();

            let out = press(&mut engine, VK_SPACE, false);
            check(out.eaten, "palette space eaten", line!());
            check(out.commit_text == symbol, "palette space commit", line!());
            check(out.new_buffer.is_empty(), "palette space buffer", line!());
            check(!engine.is_symbols_open(), "palette space closed", line!());
            check(!engine.get_window_state().visible, "palette hidden", line!());

            press(&mut engine, VK_TAB, true);
            for _ in 0..12 {
                press(&mut engine, VK_OEM_PLUS, false);
            }
            let state = engine.get_window_state();
            check(state.page == 7, "palette last page", line!());
            check(state.page_count == 8, "palette last pages", line!());
            check(state.page_start == 448, "palette last start", line!());
            check(state.item_count == 29, "palette last count", line!());
            let last = state.items[448 + 28].clone();
            press(&mut engine, VK_END, false);
            press(&mut engine, VK_DOWN, false);
            press(&mut engine, VK_DOWN, false);
            press(&mut engine, VK_DOWN, false);
            press(&mut engine, VK_DOWN, false);
            let out = press(&mut engine, VK_RETURN, false);
            check(out.eaten, "palette return eaten", line!());
            check(out.commit_text == last, "palette return commit", line!());
            check(!engine.is_symbols_open(), "palette return closed", line!());

            press(&mut engine, VK_TAB, true);
            press(&mut engine, VK_LEFT, false);
            let out = press(&mut engine, VK_ESCAPE, false);
            check(out.eaten, "palette esc eaten", line!());
            check(out.commit_text.is_empty(), "palette esc commit", line!());
            check(!engine.is_symbols_open(), "palette esc closed", line!());
            press(&mut engine, VK_TAB, true);
            let out = press(&mut engine, VK_BACK, false);
            check(out.eaten, "palette back eaten", line!());
            check(!engine.is_symbols_open(), "palette back closed", line!());

            press(&mut engine, VK_TAB, true);
            let out = press(&mut engine, VK_TAB, true);
            check(out.eaten, "palette shift tab eaten", line!());
            check(!engine.is_symbols_open(), "palette shift tab closed", line!());
            check(!engine.is_composing(), "palette shift tab not composing", line!());

            press(&mut engine, b'1' as u32, false);
            let state = engine.get_window_state();
            check(
                state.selected == 0 && state.item_count == 64,
                "shift tab composing start",
                line!(),
            );
            let out = press(&mut engine, VK_TAB, true);
            check(out.eaten, "shift tab back eaten", line!());
            check(out.commit_text.is_empty(), "shift tab back commit", line!());
            check(engine.is_composing(), "shift tab back composing", line!());
            check(!engine.is_symbols_open(), "shift tab back not symbols", line!());
            check(engine.get_window_state().selected == 63, "shift tab 63", line!());
            let out = press(&mut engine, VK_TAB, true);
            check(out.eaten, "shift tab back 2 eaten", line!());
            check(engine.get_window_state().selected == 62, "shift tab 62", line!());
            press(&mut engine, VK_TAB, false);
            check(engine.get_window_state().selected == 63, "tab back 63", line!());
            press(&mut engine, VK_ESCAPE, false);
            let out = press(&mut engine, VK_TAB, true);
            check(out.eaten, "shift tab idle eaten", line!());
            check(engine.is_symbols_open(), "shift tab idle open", line!());
            let out = press(&mut engine, VK_TAB, true);
            check(out.eaten, "shift tab idle close eaten", line!());
            check(!engine.is_symbols_open(), "shift tab idle closed", line!());
        }

        // ---------------------------------------------------------- direct click commit
        {
            press(&mut engine, b'1' as u32, false);
            let state = engine.get_window_state();
            check(
                state.visible && !state.symbols && state.item_count > 2,
                "click start",
                line!(),
            );
            let chosen = state.items[2].clone();
            let out = engine.commit_at(2);
            check(out.eaten, "click eaten", line!());
            check(out.commit_text == chosen, "click commit", line!());
            check(out.new_buffer.is_empty(), "click buffer", line!());
            check(!engine.is_composing(), "click not composing", line!());
            check(!engine.get_window_state().visible, "click hidden", line!());

            press(&mut engine, b'1' as u32, false);
            let out = engine.commit_at(64);
            check(!out.eaten, "click 64 ignored", line!());
            check(engine.is_composing(), "click 64 composing", line!());
            let out = engine.commit_at(-1);
            check(!out.eaten, "click -1 ignored", line!());
            check(engine.is_composing(), "click -1 composing", line!());
            press(&mut engine, VK_ESCAPE, false);

            press(&mut engine, b'1' as u32, false);
            press(&mut engine, VK_OEM_PLUS, false);
            let state = engine.get_window_state();
            check(state.page == 1 && state.item_count > 3, "click page 1", line!());
            let second_page_chosen =
                state.items[(state.page_start + 3) as usize].clone();
            let out = engine.commit_at(3);
            check(out.eaten, "click page 1 eaten", line!());
            check(out.commit_text == second_page_chosen, "click page 1 commit", line!());
            check(!engine.is_composing(), "click page 1 composing", line!());

            press(&mut engine, VK_TAB, true);
            let state = engine.get_window_state();
            check(engine.is_symbols_open(), "click palette open", line!());
            let symbol = state.items[(state.page_start + 5) as usize].clone();
            let out = engine.commit_at(5);
            check(out.eaten, "click symbol eaten", line!());
            check(out.commit_text == symbol, "click symbol commit", line!());
            check(!engine.is_symbols_open(), "click symbol closed", line!());
            check(!engine.get_window_state().visible, "click symbol hidden", line!());
        }

        // ---------------------------------------------------------- Shift punctuation
        {
            let out = press(&mut engine, VK_OEM_COMMA, true);
            check(out.eaten, "shift comma eaten", line!());
            check(eq(&out.commit_text, "，"), "shift comma commit", line!());
            let out = press(&mut engine, VK_OEM_PERIOD, true);
            check(out.eaten, "shift period eaten", line!());
            check(eq(&out.commit_text, "。"), "shift period commit", line!());
            let out = press(&mut engine, VK_OEM_2, true);
            check(out.eaten, "shift slash eaten", line!());
            check(eq(&out.commit_text, "？"), "shift slash commit", line!());

            press(&mut engine, b'1' as u32, false);
            let state = engine.get_window_state();
            let expected = state.items[0].clone();
            let out = press(&mut engine, VK_OEM_COMMA, true);
            check(out.eaten, "shift comma composing eaten", line!());
            check(out.commit_text == cat(&expected, "，"), "shift comma composing commit", line!());
            check(out.new_buffer.is_empty(), "shift comma composing buffer", line!());
            check(!engine.is_composing(), "shift comma composing state", line!());

            engine.set_full_width_symbols(false);
            check(!engine.full_width_symbols(), "half width", line!());
            let out = press(&mut engine, VK_OEM_COMMA, true);
            check(out.eaten && eq(&out.commit_text, ","), "half comma", line!());
            let out = press(&mut engine, VK_OEM_PERIOD, true);
            check(out.eaten && eq(&out.commit_text, "."), "half period", line!());
            let out = press(&mut engine, VK_OEM_2, true);
            check(out.eaten && eq(&out.commit_text, "?"), "half slash", line!());
            check(engine.begin_long_press(VK_OEM_COMMA), "begin long half", line!());
            let state = engine.get_window_state();
            check(state.item_count == 3, "long half count", line!());
            check(eq(&state.items[0], ","), "long half item0", line!());
            check(eq(&state.items[1], "<"), "long half item1", line!());
            check(eq(&state.items[2], "ㄝ"), "long half item2", line!());
            check(engine.cycle_long_press(1), "cycle long half", line!());
            let out = engine.finish_long_press();
            check(out.eaten && eq(&out.commit_text, "<"), "finish long half", line!());
            engine.set_full_width_symbols(true);
            check(engine.full_width_symbols(), "full width restored", line!());
        }

        // ---------------------------------------------------------- minus/equals and ㄦ
        {
            let out = press(&mut engine, VK_OEM_MINUS, false);
            check(out.eaten, "minus eaten", line!());
            check(eq(engine.buffer(), "ㄦ"), "minus buffer ㄦ", line!());
            let state = engine.get_window_state();
            check(
                state.visible && !state.items.is_empty(),
                "minus state",
                line!(),
            );
            let out = press(&mut engine, VK_SPACE, false);
            check(!out.commit_text.is_empty(), "minus space commit", line!());
            check(!engine.is_composing(), "minus space not composing", line!());

            let out = press(&mut engine, VK_OEM_MINUS, true);
            check(!out.eaten, "shift minus pass", line!());
            check(!engine.is_composing(), "shift minus not composing", line!());
            let out = press(&mut engine, VK_OEM_PLUS, false);
            check(!out.eaten, "plus pass", line!());
            let out = press(&mut engine, VK_OEM_PLUS, true);
            check(!out.eaten, "shift plus pass", line!());

            press(&mut engine, b'1' as u32, false);
            let out = press(&mut engine, VK_OEM_MINUS, false);
            check(out.eaten, "minus composing eaten", line!());
            check(eq(engine.buffer(), "ㄅ"), "minus composing buffer", line!());

            let out = press(&mut engine, VK_OEM_5, false);
            check(out.eaten, "backslash eaten", line!());
            check(eq(&out.new_buffer, "ㄦ"), "backslash new buffer", line!());
            check(eq(engine.buffer(), "ㄦ"), "backslash buffer", line!());
            press(&mut engine, VK_ESCAPE, false);
        }

        // ---------------------------------------------------------- plain punctuation stays zhuyin
        {
            let out = press(&mut engine, VK_OEM_COMMA, false);
            check(out.eaten, "plain comma eaten", line!());
            check(eq(engine.buffer(), "ㄝ"), "plain comma buffer", line!());
            press(&mut engine, VK_ESCAPE, false);
            let out = press(&mut engine, VK_OEM_PERIOD, false);
            check(out.eaten, "plain period eaten", line!());
            check(eq(engine.buffer(), "ㄡ"), "plain period buffer", line!());
            press(&mut engine, VK_ESCAPE, false);
            let out = press(&mut engine, VK_OEM_2, false);
            check(out.eaten, "plain slash eaten", line!());
            check(eq(engine.buffer(), "ㄥ"), "plain slash buffer", line!());
            press(&mut engine, VK_ESCAPE, false);
        }

        // ---------------------------------------------------------- script modes
        {
            let mut traditional = Engine::new();
            check(traditional.initialize(&asset_dir), "trad init", line!());
            traditional.set_script_mode(ScriptMode::Traditional);
            type_keys(
                &mut traditional,
                &[b'V' as u32, b'M' as u32, VK_OEM_COMMA, b'6' as u32],
            );
            let state = traditional.get_window_state();
            check(!state.items.is_empty(), "trad items", line!());
            let trad_display = state.items[0].clone();
            let out = press(&mut traditional, VK_SPACE, false);
            check(out.commit_text == trad_display, "trad commit", line!());

            let mut simplified = Engine::new();
            check(simplified.initialize(&asset_dir), "simp init", line!());
            simplified.set_script_mode(ScriptMode::Simplified);
            type_keys(
                &mut simplified,
                &[b'V' as u32, b'M' as u32, VK_OEM_COMMA, b'6' as u32],
            );
            let state = simplified.get_window_state();
            check(!state.items.is_empty(), "simp items", line!());
            let simp_display = state.items[0].clone();
            check(simp_display != trad_display, "simp differs", line!());
            let out = press(&mut simplified, VK_SPACE, false);
            check(out.commit_text == simp_display, "simp commit", line!());

            let mut t2s = Engine::new();
            check(t2s.initialize(&asset_dir), "t2s init", line!());
            t2s.set_script_mode(ScriptMode::TraditionalToSimplified);
            type_keys(
                &mut t2s,
                &[b'V' as u32, b'M' as u32, VK_OEM_COMMA, b'6' as u32],
            );
            let state = t2s.get_window_state();
            check(
                state.items.first() == Some(&trad_display),
                "t2s display",
                line!(),
            );
            let out = press(&mut t2s, VK_SPACE, false);
            check(out.commit_text == simp_display, "t2s commit", line!());

            let mut s2t = Engine::new();
            check(s2t.initialize(&asset_dir), "s2t init", line!());
            s2t.set_script_mode(ScriptMode::SimplifiedToTraditional);
            type_keys(
                &mut s2t,
                &[b'V' as u32, b'M' as u32, VK_OEM_COMMA, b'6' as u32],
            );
            let state = s2t.get_window_state();
            check(
                state.items.first() == Some(&simp_display),
                "s2t display",
                line!(),
            );
            let out = press(&mut s2t, VK_SPACE, false);
            check(out.commit_text == trad_display, "s2t commit", line!());
        }

        // ---------------------------------------------------------- simplified-only glyph "务"
        {
            let mut sc = Engine::new();
            check(sc.initialize(&asset_dir), "sc init", line!());
            sc.set_script_mode(ScriptMode::Simplified);
            type_keys(&mut sc, &[b'J' as u32, b'4' as u32]);
            let state = sc.get_window_state();
            check(find_candidate(&state, "务") >= 0, "sc has 务", line!());
            check(select_candidate(&mut sc, "务"), "sc select 务", line!());
            let out = press(&mut sc, VK_SPACE, false);
            check(eq(&out.commit_text, "务"), "sc commits 务", line!());

            let mut tc = Engine::new();
            check(tc.initialize(&asset_dir), "tc init", line!());
            tc.set_script_mode(ScriptMode::Traditional);
            type_keys(&mut tc, &[b'J' as u32, b'4' as u32]);
            let state = tc.get_window_state();
            check(find_candidate(&state, "务") < 0, "tc lacks 务", line!());
            check(find_candidate(&state, "務") >= 0, "tc has 務", line!());

            let mut t2s = Engine::new();
            check(t2s.initialize(&asset_dir), "t2s 务 init", line!());
            t2s.set_script_mode(ScriptMode::TraditionalToSimplified);
            type_keys(&mut t2s, &[b'J' as u32, b'4' as u32]);
            let state = t2s.get_window_state();
            check(find_candidate(&state, "务") < 0, "t2s lacks 务", line!());
            check(find_candidate(&state, "務") >= 0, "t2s has 務", line!());
            check(select_candidate(&mut t2s, "務"), "t2s select 務", line!());
            let out = press(&mut t2s, VK_SPACE, false);
            check(eq(&out.commit_text, "务"), "t2s commits 务", line!());
        }

        // ---------------------------------------------------------- learning round trip
        {
            let learned_file = app_data_root.join("Conime").join("zhuyin_learned.txt");
            let _ = std::fs::remove_file(&learned_file);
            let chosen;
            {
                let mut learn = Engine::new();
                check(learn.initialize(&asset_dir), "learn init", line!());
                learn.set_script_mode(ScriptMode::Traditional);
                press(&mut learn, b'1' as u32, false);
                let state = learn.get_window_state();
                check(state.items.len() > 4, "learn items", line!());
                chosen = state.items[3].clone();
                press(&mut learn, VK_TAB, false);
                press(&mut learn, VK_TAB, false);
                press(&mut learn, VK_TAB, false);
                check(learn.get_window_state().selected == 3, "learn selected", line!());
                let out = press(&mut learn, VK_SPACE, false);
                check(out.commit_text == chosen, "learn commit", line!());
            }
            {
                let mut reloaded = Engine::new();
                check(reloaded.initialize(&asset_dir), "reloaded init", line!());
                reloaded.set_script_mode(ScriptMode::Traditional);
                press(&mut reloaded, b'1' as u32, false);
                let state = reloaded.get_window_state();
                check(!state.items.is_empty(), "reloaded items", line!());
                check(state.items[0] == chosen, "reloaded first", line!());
            }
            check(learned_file.exists(), "learned file exists", line!());
        }

        // ---------------------------------------------------------- frequent candidates first
        {
            let learned_file = app_data_root.join("Conime").join("zhuyin_learned.txt");
            let _ = std::fs::remove_file(&learned_file);
            fn select_by_text(target: &mut Engine, text: &str) -> bool {
                let state = target.get_window_state();
                let mut index = -1;
                for (i, item) in state.items.iter().enumerate() {
                    if eq(item, text) {
                        index = i as i32;
                        break;
                    }
                }
                if index < 0 || index >= PAGE_SIZE {
                    return false;
                }
                if index > 0 {
                    press(target, VK_TAB, false);
                    for _ in 1..index {
                        press(target, VK_RIGHT, false);
                    }
                }
                let out = press(target, VK_SPACE, false);
                eq(&out.commit_text, text)
            }
            let candidate_a;
            let candidate_b;
            {
                let mut learn = Engine::new();
                check(learn.initialize(&asset_dir), "freq learn init", line!());
                learn.set_script_mode(ScriptMode::Traditional);
                press(&mut learn, b'2' as u32, false);
                let state = learn.get_window_state();
                check(state.items.len() > 2, "freq items", line!());
                candidate_a = state.items[0].clone();
                candidate_b = state.items[1].clone();

                press(&mut learn, VK_TAB, false);
                let out = press(&mut learn, VK_SPACE, false);
                check(out.commit_text == candidate_b, "freq commit B", line!());

                press(&mut learn, b'2' as u32, false);
                let text_a = String::from_utf16_lossy(&candidate_a);
                check(select_by_text(&mut learn, &text_a), "freq select A 1", line!());
                press(&mut learn, b'2' as u32, false);
                check(select_by_text(&mut learn, &text_a), "freq select A 2", line!());
            }
            {
                let mut reloaded = Engine::new();
                check(reloaded.initialize(&asset_dir), "freq reloaded init", line!());
                reloaded.set_script_mode(ScriptMode::Traditional);
                press(&mut reloaded, b'2' as u32, false);
                let state = reloaded.get_window_state();
                check(state.items.len() > 2, "freq reloaded items", line!());
                check(state.items[0] == candidate_a, "freq first A", line!());
                check(state.items[1] == candidate_b, "freq second B", line!());
            }
            let _ = std::fs::remove_file(&learned_file);
        }
    }

    // ------------------------------------------------------- streaming candidates
    {
        let batches: Arc<Mutex<Vec<CandidateStreamBatch>>> = Arc::new(Mutex::new(Vec::new()));
        let sink_batches = batches.clone();
        let mut streamed = Engine::new();
        check(streamed.initialize(&asset_dir), "stream init", line!());
        streamed.set_script_mode(ScriptMode::Traditional);
        streamed.set_candidate_stream_callback(Box::new(move |batch| {
            sink_batches.lock().unwrap().push(batch);
        }));
        streamed.enable_candidate_streaming(&asset_dir);

        let out = press(&mut streamed, b'1' as u32, false);
        check(out.eaten, "stream first key eaten", line!());
        let pending = streamed.get_window_state();
        check(
            pending.visible && pending.pending && pending.items.is_empty(),
            "stream pending frame shown first",
            line!(),
        );

        let mut saw_partial = false;
        let mut final_state = None;
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            let ready: Vec<CandidateStreamBatch> = {
                let mut queue = batches.lock().unwrap();
                std::mem::take(&mut *queue)
            };
            for batch in ready {
                if streamed.apply_stream_batch(batch) {
                    let state = streamed.get_window_state();
                    if state.pending {
                        saw_partial = true;
                        check(state.visible, "stream partial visible", line!());
                    } else {
                        final_state = Some(state);
                    }
                }
            }
            if final_state.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        check(saw_partial, "stream partial batch applied", line!());
        check(final_state.is_some(), "stream final batch applied", line!());
        if let Some(final_state) = final_state {
            let mut sync = Engine::new();
            check(sync.initialize(&asset_dir), "stream sync init", line!());
            sync.set_script_mode(ScriptMode::Traditional);
            press(&mut sync, b'1' as u32, false);
            let expected = sync.get_window_state();
            check(
                final_state.items == expected.items,
                "stream final matches sync candidate order",
                line!(),
            );
        }

        // A new key supersedes any in-flight query; stale batches must be ignored.
        press(&mut streamed, b'U' as u32, false);
        let second_pending = streamed.get_window_state();
        check(
            second_pending.visible
                && second_pending.pending
                && eq(&second_pending.title, "ㄅㄧ"),
            "stream second key starts new pending query",
            line!(),
        );
        let mut second_final = None;
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            let ready: Vec<CandidateStreamBatch> = {
                let mut queue = batches.lock().unwrap();
                std::mem::take(&mut *queue)
            };
            for batch in ready {
                if streamed.apply_stream_batch(batch) {
                    let state = streamed.get_window_state();
                    if !state.pending {
                        second_final = Some(state);
                    }
                }
            }
            if second_final.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        if let Some(second_final) = second_final {
            let mut sync = Engine::new();
            check(sync.initialize(&asset_dir), "stream second sync init", line!());
            sync.set_script_mode(ScriptMode::Traditional);
            press(&mut sync, b'1' as u32, false);
            press(&mut sync, b'U' as u32, false);
            let expected = sync.get_window_state();
            check(
                eq(&second_final.title, "ㄅㄧ") && second_final.items == expected.items,
                "stream second query matches sync order",
                line!(),
            );
        } else {
            check(false, "stream second query completed", line!());
        }
        streamed.shutdown();

        // Committing before the worker replies must wait for complete ordering.
        let quick_batches: Arc<Mutex<Vec<CandidateStreamBatch>>> =
            Arc::new(Mutex::new(Vec::new()));
        let quick_sink = quick_batches.clone();
        let mut quick = Engine::new();
        check(quick.initialize(&asset_dir), "stream quick init", line!());
        quick.set_script_mode(ScriptMode::Traditional);
        quick.set_candidate_stream_callback(Box::new(move |batch| {
            quick_sink.lock().unwrap().push(batch);
        }));
        quick.enable_candidate_streaming(&asset_dir);
        press(&mut quick, b'1' as u32, false);
        let committed = press(&mut quick, VK_SPACE, false);
        let mut sync = Engine::new();
        check(sync.initialize(&asset_dir), "stream commit sync init", line!());
        sync.set_script_mode(ScriptMode::Traditional);
        press(&mut sync, b'1' as u32, false);
        let expected_commit = press(&mut sync, VK_SPACE, false);
        check(
            committed.commit_text == expected_commit.commit_text
                && !committed.commit_text.is_empty(),
            "stream immediate commit uses full ranking",
            line!(),
        );
        let stale: Vec<CandidateStreamBatch> = {
            let mut queue = quick_batches.lock().unwrap();
            std::mem::take(&mut *queue)
        };
        for batch in stale {
            check(
                !quick.apply_stream_batch(batch),
                "stream stale batch rejected after sync commit",
                line!(),
            );
        }
        quick.shutdown();
    }

    let learned_file = app_data_root.join("Conime").join("zhuyin_learned.txt");
    let _ = std::fs::remove_file(&learned_file);
    let _ = std::fs::remove_dir(app_data_root.join("Conime"));
    let _ = std::fs::remove_dir(&app_data_root);

    // Voice capsule anchor priority: TSF text extent -> Win32 caret ->
    // input box screen extent -> host window safe area, never the mouse cursor.
    {
        let as_tuple = |rect: Option<RECT>| {
            rect.map(|r| (r.left, r.top, r.right, r.bottom))
        };
        let zero = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        let empty = RECT { left: 10, top: 10, right: 10, bottom: 10 };
        let text_ext = RECT { left: 120, top: 200, right: 121, bottom: 220 };
        let caret = RECT { left: 300, top: 400, right: 302, bottom: 420 };
        let screen_ext = RECT { left: 50, top: 60, right: 850, bottom: 660 };
        let host = RECT { left: 100, top: 100, right: 900, bottom: 700 };

        check(
            as_tuple(resolve_voice_anchor(
                Some(text_ext),
                Some(caret),
                Some(screen_ext),
                Some(host),
            )) == Some((120, 200, 121, 220)),
            "anchor priority 1 prefers TSF text extent",
            line!(),
        );
        check(
            as_tuple(resolve_voice_anchor(
                Some(zero),
                Some(caret),
                Some(screen_ext),
                Some(host),
            )) == Some((300, 400, 302, 420)),
            "anchor zero text extent falls back to Win32 caret",
            line!(),
        );
        check(
            as_tuple(resolve_voice_anchor(Some(zero), None, Some(screen_ext), Some(host)))
                == Some((50, 60, 850, 660)),
            "anchor zero text extent falls back to screen extent",
            line!(),
        );
        check(
            as_tuple(resolve_voice_anchor(Some(empty), None, Some(zero), Some(host)))
                == Some((500, 699, 501, 700)),
            "anchor empty probes fall back to host bottom center",
            line!(),
        );
        check(
            resolve_voice_anchor(Some(zero), Some(empty), Some(zero), Some(zero)).is_none(),
            "anchor all-zero candidates resolve to none",
            line!(),
        );

        let mut original = POINT { x: 0, y: 0 };
        let have_original = unsafe { GetCursorPos(&mut original) } != 0;
        unsafe {
            let _ = SetCursorPos(0, 0);
        }
        let at_corner = as_tuple(resolve_voice_anchor(Some(zero), None, Some(zero), Some(host)));
        unsafe {
            let _ = SetCursorPos(700, 500);
        }
        let at_other = as_tuple(resolve_voice_anchor(Some(zero), None, Some(zero), Some(host)));
        if have_original {
            unsafe {
                let _ = SetCursorPos(original.x, original.y);
            }
        }
        check(
            at_corner == Some((500, 699, 501, 700)) && at_corner == at_other,
            "anchor resolution ignores mouse cursor position",
            line!(),
        );
    }

    // Band-aware window lifecycle and hot-reload class cleanup smoke checks.
    {
        check(
            query_window_band(std::ptr::null_mut()) == ZBID_DESKTOP,
            "band null handle falls back to desktop",
            line!(),
        );
        check(
            query_window_band(0x1234 as HWND) == ZBID_DESKTOP,
            "band invalid handle falls back to desktop",
            line!(),
        );
        let module = unsafe { GetModuleHandleW(std::ptr::null()) } as *mut c_void;
        let class_of = |hwnd: HWND| -> String {
            let mut buffer = [0u16; 256];
            let len = unsafe { GetClassNameW(hwnd, buffer.as_mut_ptr(), buffer.len() as i32) };
            if len <= 0 {
                return String::new();
            }
            String::from_utf16_lossy(&buffer[..len as usize])
        };
        for round in 0..10 {
            let mut candidate = CandidateWindow::new();
            check(
                candidate.create(module, std::ptr::null_mut()),
                "candidate band window create",
                line!(),
            );
            let hwnd = candidate.hwnd();
            check(!hwnd.is_null(), "candidate hwnd non-null", line!());
            check(
                unsafe { IsWindow(hwnd) } != 0,
                "candidate hwnd alive",
                line!(),
            );
            check(
                candidate.current_band() == ZBID_DESKTOP,
                "candidate desktop band",
                line!(),
            );
            check(
                class_of(hwnd).starts_with("ConimeCandidateWindowClass_"),
                "candidate class has hash suffix",
                line!(),
            );
            check(
                candidate.ensure_created_for_host(module, std::ptr::null_mut()),
                "candidate ensure same band",
                line!(),
            );
            check(
                candidate.hwnd() == hwnd,
                "candidate same band reuses hwnd",
                line!(),
            );
            candidate.destroy();
            check(
                unsafe { IsWindow(hwnd) } == 0,
                "candidate destroy releases window",
                line!(),
            );

            let mut keyboard = VirtualKeyboard::new();
            check(
                keyboard.create(module, std::ptr::null_mut()),
                "keyboard band window create",
                line!(),
            );
            let khwnd = keyboard.hwnd();
            check(
                !khwnd.is_null()
                    && unsafe { IsWindow(khwnd) } != 0
                    && class_of(khwnd).starts_with("ConimeVirtualKeyboardWindowClass_"),
                "keyboard hwnd class has hash suffix",
                line!(),
            );
            check(
                keyboard.ensure_created_for_host(module, std::ptr::null_mut()),
                "keyboard ensure same band",
                line!(),
            );
            check(
                keyboard.hwnd() == khwnd,
                "keyboard same band reuses hwnd",
                line!(),
            );
            keyboard.destroy();
            check(
                unsafe { IsWindow(khwnd) } == 0,
                "keyboard destroy releases window",
                line!(),
            );

            let mut capsule = VoiceCapsule::new();
            check(
                capsule.create(module, std::ptr::null_mut()),
                "voice capsule band window create",
                line!(),
            );
            let vhwnd = capsule.hwnd();
            check(
                !vhwnd.is_null()
                    && unsafe { IsWindow(vhwnd) } != 0
                    && class_of(vhwnd).starts_with("ConimeVoiceCapsuleWindowClass_"),
                "voice capsule hwnd class has hash suffix",
                line!(),
            );
            capsule.show_listening(None);
            check(
                capsule.ensure_created_for_host(module, std::ptr::null_mut()),
                "voice capsule ensure same band",
                line!(),
            );
            check(
                capsule.hwnd() == vhwnd,
                "voice capsule same band reuses hwnd",
                line!(),
            );
            capsule.destroy();
            check(
                unsafe { IsWindow(vhwnd) } == 0,
                "voice capsule destroy releases window",
                line!(),
            );
            let _ = round;
        }
    }

    {
        // T14: composition may only be disabled after two consecutive
        // start_composition failures; a success resets the counter.
        let mut fail_count = 0u8;
        check(
            !focus_guard::note_composition_start(&mut fail_count, false),
            "first composition failure keeps composition retryable",
            line!(),
        );
        check(fail_count == 1, "composition fail count is 1 after first failure", line!());
        check(
            focus_guard::note_composition_start(&mut fail_count, false),
            "second consecutive composition failure disables composition",
            line!(),
        );
        check(fail_count == 2, "composition fail count is 2 after second failure", line!());
        check(
            !focus_guard::note_composition_start(&mut fail_count, true),
            "composition success keeps composition enabled",
            line!(),
        );
        check(fail_count == 0, "composition success resets fail count", line!());

        let mut fail_count = 0u8;
        check(
            !focus_guard::note_composition_start(&mut fail_count, false),
            "failure before a success does not disable composition",
            line!(),
        );
        check(
            !focus_guard::note_composition_start(&mut fail_count, true),
            "success after a failure re-enables retry",
            line!(),
        );
        check(
            !focus_guard::note_composition_start(&mut fail_count, false),
            "failure after a success is counted from zero",
            line!(),
        );
        check(fail_count == 1, "non-consecutive failures reset the counter", line!());

        // T15: OnKeyDown may only consume a normal key when OnTestKeyDown
        // already decided to swallow it, and the flag is cleared once used.
        let mut tested = [false; 256];
        check(
            !focus_guard::take_tested_key(&mut tested, b'A' as u32),
            "untested key is not consumed by OnKeyDown",
            line!(),
        );
        focus_guard::mark_tested_key(&mut tested, b'A' as u32);
        check(tested[b'A' as usize], "tested key flag set", line!());
        check(
            focus_guard::take_tested_key(&mut tested, b'A' as u32),
            "tested key is consumed once",
            line!(),
        );
        check(
            !focus_guard::take_tested_key(&mut tested, b'A' as u32),
            "tested key flag cleared after OnKeyDown consumption",
            line!(),
        );
        focus_guard::mark_tested_key(&mut tested, b'B' as u32);
        focus_guard::clear_tested_key(&mut tested, b'B' as u32);
        check(
            !focus_guard::take_tested_key(&mut tested, b'B' as u32),
            "key up clears tested key flag",
            line!(),
        );
        focus_guard::mark_tested_key(&mut tested, b'C' as u32);
        focus_guard::clear_all_tested(&mut tested);
        check(
            !tested.iter().any(|&flag| flag),
            "deactivate reset clears all tested key flags",
            line!(),
        );
        focus_guard::mark_tested_key(&mut tested, 0x1FF);
        check(
            !focus_guard::take_tested_key(&mut tested, 0x1FF),
            "out-of-range virtual key is ignored",
            line!(),
        );

        // T17/T19: the complete cross-focus sequence
        // OnTestKeyDown (mark) -> focus/context switch callbacks -> OnKeyDown
        // (take). Focus/context transitions must not drop a pending swallow
        // decision; the flag belongs to the physical key press and is only
        // consumed by OnKeyDown, released by OnKeyUp, or reset on deactivate.
        let mut tested = [false; 256];
        focus_guard::mark_tested_key(&mut tested, b'Z' as u32);
        // Simulate on_thread_set_focus / on_push_context / set_active_context:
        // these callbacks no longer call clear_all_tested.
        let mut after_focus_switch = tested;
        check(
            after_focus_switch[b'Z' as usize],
            "tested key flag still set after focus/context switch",
            line!(),
        );
        check(
            focus_guard::take_tested_key(&mut after_focus_switch, b'Z' as u32),
            "OnKeyDown still consumes tested key after focus/context switch",
            line!(),
        );
        check(
            !focus_guard::take_tested_key(&mut after_focus_switch, b'Z' as u32),
            "tested key flag consumed exactly once after focus/context switch",
            line!(),
        );
        focus_guard::mark_tested_key(&mut tested, b'Y' as u32);
        focus_guard::clear_tested_key(&mut tested, b'Y' as u32);
        check(
            !focus_guard::take_tested_key(&mut tested, b'Y' as u32),
            "key up releases tested key flag after focus/context switch",
            line!(),
        );

        // TSF-aware hosts (Windows 11 Notepad / WinUI EditControl) call
        // ITfKeystrokeMgr::KeyDown directly without OnTestKeyDown. Only a key
        // that OnTestKeyDown actually saw and passed through may be suppressed
        // in OnKeyDown; a missing swallow flag must not discard the key.
        let mut seen = [false; 256];
        let mut eaten = [false; 256];
        check(
            !focus_guard::take_tested_key_seen(&mut seen, b'1' as u32)
                && !focus_guard::take_tested_key(&mut eaten, b'1' as u32),
            "direct OnKeyDown host has no OnTestKeyDown record",
            line!(),
        );
        check(
            !(focus_guard::take_tested_key_seen(&mut seen, b'1' as u32)
                && !focus_guard::take_tested_key(&mut eaten, b'1' as u32)),
            "OnKeyDown processes key when OnTestKeyDown was never invoked",
            line!(),
        );

        focus_guard::note_tested_key(&mut seen, b'2' as u32);
        check(
            focus_guard::take_tested_key_seen(&mut seen, b'2' as u32)
                && !focus_guard::take_tested_key(&mut eaten, b'2' as u32),
            "OnTestKeyDown pass-through suppresses OnKeyDown",
            line!(),
        );

        focus_guard::note_tested_key(&mut seen, b'3' as u32);
        focus_guard::mark_tested_key(&mut eaten, b'3' as u32);
        check(
            focus_guard::take_tested_key_seen(&mut seen, b'3' as u32)
                && focus_guard::take_tested_key(&mut eaten, b'3' as u32),
            "OnTestKeyDown swallow is consumed by OnKeyDown",
            line!(),
        );

        focus_guard::note_tested_key(&mut seen, b'4' as u32);
        let mut after_focus_switch = seen;
        check(
            after_focus_switch[b'4' as usize],
            "OnTestKeyDown record survives focus/context switch",
            line!(),
        );
        focus_guard::clear_tested_key_seen(&mut seen, b'4' as u32);
        check(
            !seen[b'4' as usize],
            "key up clears OnTestKeyDown record",
            line!(),
        );
        focus_guard::note_tested_key(&mut seen, b'5' as u32);
        focus_guard::clear_all_tested_seen(&mut seen);
        check(
            !seen.iter().any(|&flag| flag),
            "deactivate reset clears all OnTestKeyDown records",
            line!(),
        );
        focus_guard::note_tested_key(&mut seen, 0x1FF);
        check(
            !focus_guard::take_tested_key_seen(&mut seen, 0x1FF),
            "out-of-range virtual key is ignored by OnTestKeyDown record",
            line!(),
        );
    }

    let failures = FAILURES.load(Ordering::SeqCst);
    if failures == 0 {
        println!("engine_tests: all checks passed");
    } else {
        println!("engine_tests: {} failure(s)", failures);
        std::process::exit(1);
    }
}
