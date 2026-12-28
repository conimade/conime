#![cfg(windows)]

use std::collections::HashMap;
use std::ffi::c_void;
use std::fs;
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;

use conime_config as config;
use conime_core::Core;

use windows_sys::Win32::Foundation::{
    CloseHandle, GENERIC_READ, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, GetFileSizeEx, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::Memory::{
    CreateFileMappingW, MapViewOfFile, UnmapViewOfFile, FILE_MAP_READ, PAGE_READONLY,
};
const VK_BACK: u32 = 0x08;
const VK_TAB: u32 = 0x09;
const VK_RETURN: u32 = 0x0D;
const VK_ESCAPE: u32 = 0x1B;
const VK_SPACE: u32 = 0x20;
const VK_PRIOR: u32 = 0x21;
const VK_NEXT: u32 = 0x22;
const VK_LEFT: u32 = 0x25;
const VK_UP: u32 = 0x26;
const VK_RIGHT: u32 = 0x27;
const VK_DOWN: u32 = 0x28;
const VK_OEM_1: u32 = 0xBA;
const VK_OEM_PLUS: u32 = 0xBB;
const VK_OEM_COMMA: u32 = 0xBC;
const VK_OEM_MINUS: u32 = 0xBD;
const VK_OEM_PERIOD: u32 = 0xBE;
const VK_OEM_2: u32 = 0xBF;
const VK_OEM_5: u32 = 0xDC;

pub const GRID_COLS: i32 = 8;
pub const GRID_ROWS: i32 = 8;
pub const PAGE_SIZE: i32 = GRID_COLS * GRID_ROWS;

pub fn badge_column_for_index(local_index: i32) -> i32 {
    local_index % GRID_COLS + 1
}

pub fn badge_row_for_index(local_index: i32) -> i32 {
    local_index / GRID_COLS + 1
}

pub fn local_index_for_badge(column: i32, row: i32) -> i32 {
    (row - 1) * GRID_COLS + (column - 1)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ScriptMode {
    Simplified = 0,
    Traditional = 1,
    TraditionalToSimplified = 2,
    SimplifiedToTraditional = 3,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeyInput {
    pub vk: u32,
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
}

/// Detects a standalone Shift tap (Shift pressed and released without any
/// other key) so the IME can toggle between Zhuyin and direct English input
/// without interfering with Shift+digit badge selection, Shift+Tab, Shift
/// punctuation or Shift+letter capitalization.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InputModeTracker {
    shift_down: bool,
    chorded: bool,
}

impl InputModeTracker {
    pub fn key_down(&mut self, vk: u32, repeated: bool) {
        if is_shift_key(vk) {
            if repeated || self.shift_down {
                return;
            }
            self.shift_down = true;
            self.chorded = false;
        } else if self.shift_down {
            self.chorded = true;
        }
    }

    /// Returns true when releasing this key completes an unmodified Shift tap.
    pub fn key_up(&mut self, vk: u32) -> bool {
        if !is_shift_key(vk) || !self.shift_down {
            return false;
        }
        let toggle = !self.chorded;
        self.reset();
        toggle
    }

    pub fn reset(&mut self) {
        self.shift_down = false;
        self.chorded = false;
    }

    pub fn shift_down(&self) -> bool {
        self.shift_down
    }
}

pub fn is_shift_key(vk: u32) -> bool {
    matches!(vk, 0x10 | 0xA0 | 0xA1)
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EngineOutcome {
    pub eaten: bool,
    pub badge_input: bool,
    pub badge_commit: bool,
    pub badge_column: i32,
    pub badge_row: i32,
    pub removed_key: u32,
    pub removed_key_still_used: bool,
    pub replaced_key: u32,
    pub replaced_key_still_used: bool,
    pub commit_text: Vec<u16>,
    pub new_buffer: Vec<u16>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WindowState {
    pub visible: bool,
    pub symbols: bool,
    pub title: Vec<u16>,
    pub items: Vec<Vec<u16>>,
    pub page: i32,
    pub page_count: i32,
    pub selected: i32,
    pub page_start: i32,
    pub item_count: i32,
    /// True while the grid frame is shown before streamed candidates arrive.
    pub pending: bool,
}

/// Progressive candidate snapshot emitted by the background query worker.
#[derive(Clone, Debug)]
pub struct CandidateStreamBatch {
    pub query_id: u64,
    pub items: Vec<Vec<u16>>,
    pub final_result: bool,
}

type LearnedPoints = HashMap<Vec<u16>, Vec<u32>>;
type CandidateStreamSink = Arc<dyn Fn(CandidateStreamBatch) + Send + Sync>;

struct StreamRequest {
    query_id: u64,
    prefix: Vec<u16>,
    traditional: bool,
    learned: Option<Arc<LearnedPoints>>,
    sink: CandidateStreamSink,
}

struct MappedCore {
    core: Option<Core<'static>>,
    view: *mut c_void,
    mapping: HANDLE,
    file: HANDLE,
}

impl Drop for MappedCore {
    fn drop(&mut self) {
        self.core.take();
        if !self.view.is_null() {
            unsafe {
                UnmapViewOfFile(windows_sys::Win32::System::Memory::MEMORY_MAPPED_VIEW_ADDRESS {
                    Value: self.view,
                });
            }
            self.view = ptr::null_mut();
        }
        if !self.mapping.is_null() {
            unsafe {
                CloseHandle(self.mapping);
            }
            self.mapping = ptr::null_mut();
        }
        if self.file != INVALID_HANDLE_VALUE && !self.file.is_null() {
            unsafe {
                CloseHandle(self.file);
            }
            self.file = INVALID_HANDLE_VALUE;
        }
    }
}

fn map_core_file(path: &Path) -> Option<MappedCore> {
    let mut path_w = to_u16(&path.to_string_lossy());
    path_w.push(0);
    unsafe {
        let file = CreateFileW(
            path_w.as_ptr(),
            GENERIC_READ,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            ptr::null(),
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            ptr::null_mut(),
        );
        if file == INVALID_HANDLE_VALUE {
            return None;
        }
        let mut size: i64 = 0;
        if GetFileSizeEx(file, &mut size) == 0 || size <= 0 || size > 64 * 1024 * 1024 {
            CloseHandle(file);
            return None;
        }
        let mapping = CreateFileMappingW(file, ptr::null(), PAGE_READONLY, 0, 0, ptr::null());
        if mapping.is_null() {
            CloseHandle(file);
            return None;
        }
        let view = MapViewOfFile(mapping, FILE_MAP_READ, 0, 0, 0);
        if view.Value.is_null() {
            CloseHandle(mapping);
            CloseHandle(file);
            return None;
        }
        let slice: &'static [u8] =
            std::slice::from_raw_parts(view.Value as *const u8, size as usize);
        match Core::new(slice) {
            Some(core) => Some(MappedCore {
                core: Some(core),
                view: view.Value,
                mapping,
                file,
            }),
            None => {
                UnmapViewOfFile(view);
                CloseHandle(mapping);
                CloseHandle(file);
                None
            }
        }
    }
}

fn to_u16(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

fn from_u16(text: &[u16]) -> String {
    String::from_utf16_lossy(text)
}

fn append_code_point(out: &mut Vec<u16>, code_point: u32) {
    if code_point <= 0xFFFF {
        out.push(code_point as u16);
        return;
    }
    let value = code_point - 0x10000;
    out.push((0xD800 + (value >> 10)) as u16);
    out.push((0xDC00 + (value & 0x3FF)) as u16);
}

fn trim_trailing_tones(mut text: Vec<u16>) -> Vec<u16> {
    while let Some(&last) = text.last() {
        if last == 0x02CA || last == 0x02C7 || last == 0x02CB || last == 0x02D9 {
            text.pop();
        } else {
            break;
        }
    }
    text
}

const MAX_LEARNED_PER_KEY: usize = 12;
const MAX_LEARNED_COUNT: u32 = 1_000_000;

fn split_code_points(text: &[u16]) -> Vec<Vec<u16>> {
    let mut out = Vec::new();
    let mut index = 0;
    while index < text.len() {
        let first = text[index];
        let units = if (0xD800..=0xDBFF).contains(&first)
            && index + 1 < text.len()
            && (0xDC00..=0xDFFF).contains(&text[index + 1])
        {
            2
        } else {
            1
        };
        out.push(text[index..index + units].to_vec());
        index += units;
    }
    out
}

fn is_display_traditional(mode: ScriptMode) -> bool {
    matches!(mode, ScriptMode::Traditional | ScriptMode::TraditionalToSimplified)
}

fn script_mode_from_value(value: &str) -> ScriptMode {
    if value.eq_ignore_ascii_case("sc") {
        ScriptMode::Simplified
    } else if value.eq_ignore_ascii_case("tc_sc") {
        ScriptMode::TraditionalToSimplified
    } else if value.eq_ignore_ascii_case("sc_tc") {
        ScriptMode::SimplifiedToTraditional
    } else {
        ScriptMode::Traditional
    }
}

const CONVERSION_S2T: i32 = 1;
const CONVERSION_T2S: i32 = 2;

struct AsciiKeyDef {
    vk: u32,
    plain: u16,
    shifted: u16,
}

const ASCII_KEYS: &[AsciiKeyDef] = &[
    AsciiKeyDef { vk: b'1' as u32, plain: b'1' as u16, shifted: b'!' as u16 },
    AsciiKeyDef { vk: b'2' as u32, plain: b'2' as u16, shifted: b'@' as u16 },
    AsciiKeyDef { vk: b'3' as u32, plain: b'3' as u16, shifted: b'#' as u16 },
    AsciiKeyDef { vk: b'4' as u32, plain: b'4' as u16, shifted: b'$' as u16 },
    AsciiKeyDef { vk: b'5' as u32, plain: b'5' as u16, shifted: b'%' as u16 },
    AsciiKeyDef { vk: b'6' as u32, plain: b'6' as u16, shifted: b'^' as u16 },
    AsciiKeyDef { vk: b'7' as u32, plain: b'7' as u16, shifted: b'&' as u16 },
    AsciiKeyDef { vk: b'8' as u32, plain: b'8' as u16, shifted: b'*' as u16 },
    AsciiKeyDef { vk: b'9' as u32, plain: b'9' as u16, shifted: b'(' as u16 },
    AsciiKeyDef { vk: b'0' as u32, plain: b'0' as u16, shifted: b')' as u16 },
    AsciiKeyDef { vk: b'A' as u32, plain: b'a' as u16, shifted: b'A' as u16 },
    AsciiKeyDef { vk: b'B' as u32, plain: b'b' as u16, shifted: b'B' as u16 },
    AsciiKeyDef { vk: b'C' as u32, plain: b'c' as u16, shifted: b'C' as u16 },
    AsciiKeyDef { vk: b'D' as u32, plain: b'd' as u16, shifted: b'D' as u16 },
    AsciiKeyDef { vk: b'E' as u32, plain: b'e' as u16, shifted: b'E' as u16 },
    AsciiKeyDef { vk: b'F' as u32, plain: b'f' as u16, shifted: b'F' as u16 },
    AsciiKeyDef { vk: b'G' as u32, plain: b'g' as u16, shifted: b'G' as u16 },
    AsciiKeyDef { vk: b'H' as u32, plain: b'h' as u16, shifted: b'H' as u16 },
    AsciiKeyDef { vk: b'I' as u32, plain: b'i' as u16, shifted: b'I' as u16 },
    AsciiKeyDef { vk: b'J' as u32, plain: b'j' as u16, shifted: b'J' as u16 },
    AsciiKeyDef { vk: b'K' as u32, plain: b'k' as u16, shifted: b'K' as u16 },
    AsciiKeyDef { vk: b'L' as u32, plain: b'l' as u16, shifted: b'L' as u16 },
    AsciiKeyDef { vk: b'M' as u32, plain: b'm' as u16, shifted: b'M' as u16 },
    AsciiKeyDef { vk: b'N' as u32, plain: b'n' as u16, shifted: b'N' as u16 },
    AsciiKeyDef { vk: b'O' as u32, plain: b'o' as u16, shifted: b'O' as u16 },
    AsciiKeyDef { vk: b'P' as u32, plain: b'p' as u16, shifted: b'P' as u16 },
    AsciiKeyDef { vk: b'Q' as u32, plain: b'q' as u16, shifted: b'Q' as u16 },
    AsciiKeyDef { vk: b'R' as u32, plain: b'r' as u16, shifted: b'R' as u16 },
    AsciiKeyDef { vk: b'S' as u32, plain: b's' as u16, shifted: b'S' as u16 },
    AsciiKeyDef { vk: b'T' as u32, plain: b't' as u16, shifted: b'T' as u16 },
    AsciiKeyDef { vk: b'U' as u32, plain: b'u' as u16, shifted: b'U' as u16 },
    AsciiKeyDef { vk: b'V' as u32, plain: b'v' as u16, shifted: b'V' as u16 },
    AsciiKeyDef { vk: b'W' as u32, plain: b'w' as u16, shifted: b'W' as u16 },
    AsciiKeyDef { vk: b'X' as u32, plain: b'x' as u16, shifted: b'X' as u16 },
    AsciiKeyDef { vk: b'Y' as u32, plain: b'y' as u16, shifted: b'Y' as u16 },
    AsciiKeyDef { vk: b'Z' as u32, plain: b'z' as u16, shifted: b'Z' as u16 },
    AsciiKeyDef { vk: VK_OEM_COMMA, plain: b',' as u16, shifted: b'<' as u16 },
    AsciiKeyDef { vk: VK_OEM_PERIOD, plain: b'.' as u16, shifted: b'>' as u16 },
    AsciiKeyDef { vk: VK_OEM_2, plain: b'/' as u16, shifted: b'?' as u16 },
    AsciiKeyDef { vk: VK_OEM_1, plain: b';' as u16, shifted: b':' as u16 },
    AsciiKeyDef { vk: VK_OEM_MINUS, plain: b'-' as u16, shifted: b'_' as u16 },
    AsciiKeyDef { vk: VK_OEM_5, plain: b'\\' as u16, shifted: b'|' as u16 },
];

fn ascii_key_characters(vk: u32) -> Option<(u16, u16)> {
    ASCII_KEYS
        .iter()
        .find(|key| key.vk == vk)
        .map(|key| (key.plain, key.shifted))
}

fn full_width_symbol_char(ch: u16) -> u16 {
    match ch {
        0x20 => 0x3000,
        0x21 => 0xFF01,
        0x22 => 0xFF02,
        0x23 => 0xFF03,
        0x24 => 0xFF04,
        0x25 => 0xFF05,
        0x26 => 0xFF06,
        0x27 => 0xFF07,
        0x28 => 0xFF08,
        0x29 => 0xFF09,
        0x2A => 0xFF0A,
        0x2B => 0xFF0B,
        0x2C => 0xFF0C,
        0x2D => 0xFF0D,
        0x2E => 0x3002,
        0x2F => 0xFF0F,
        0x3A => 0xFF1A,
        0x3B => 0xFF1B,
        0x3C => 0xFF1C,
        0x3D => 0xFF1D,
        0x3E => 0xFF1E,
        0x3F => 0xFF1F,
        0x40 => 0xFF20,
        0x5B => 0xFF3B,
        0x5C => 0xFF3C,
        0x5D => 0xFF3D,
        0x5E => 0xFF3E,
        0x5F => 0xFF3F,
        0x60 => 0xFF40,
        0x7B => 0xFF5B,
        0x7C => 0xFF5C,
        0x7D => 0xFF5D,
        0x7E => 0xFF5E,
        _ => ch,
    }
}

#[derive(Clone, Debug)]
struct LearnedChar {
    text: Vec<u16>,
    count: u32,
    last_used: u64,
}

#[derive(Clone, Debug, Default)]
struct LearnedEntry {
    chars: Vec<LearnedChar>,
}

pub struct Engine {
    mapped: Option<MappedCore>,
    initialized: bool,
    script_mode: ScriptMode,
    full_width_symbols: bool,
    english_input: bool,
    asset_dir: PathBuf,
    learned_path: Option<PathBuf>,

    buffer: Vec<u16>,
    symbol_keys: Vec<u32>,
    candidates: Vec<Vec<u16>>,
    selected: usize,
    page: i32,
    nav_active: bool,
    badge_column: i32,
    badge_vk: u32,

    long_press_open: bool,
    long_press_vk: u32,
    long_press_items: Vec<Vec<u16>>,
    long_press_selected: i32,

    symbols_open: bool,
    symbols: Vec<Vec<u16>>,
    symbol_page: i32,
    symbol_selected: i32,
    symbol_nav_active: bool,

    learned: HashMap<Vec<u16>, LearnedEntry>,
    learned_snapshot: Arc<LearnedPoints>,
    learn_sequence: u64,
    learning_enabled: bool,
    symbols_loaded: bool,

    stream_tx: Option<Sender<StreamRequest>>,
    stream_join: Option<JoinHandle<()>>,
    stream_latest_id: Arc<AtomicU64>,
    stream_query_id: u64,
    stream_pending: bool,
    stream_sink: Option<CandidateStreamSink>,
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

impl Engine {
    pub fn new() -> Self {
        Self {
            mapped: None,
            initialized: false,
            script_mode: ScriptMode::Traditional,
            full_width_symbols: true,
            english_input: false,
            asset_dir: PathBuf::new(),
            learned_path: None,
            buffer: Vec::new(),
            symbol_keys: Vec::new(),
            candidates: Vec::new(),
            selected: 0,
            page: 0,
            nav_active: false,
            badge_column: 0,
            badge_vk: 0,
            long_press_open: false,
            long_press_vk: 0,
            long_press_items: Vec::new(),
            long_press_selected: 0,
            symbols_open: false,
            symbols: Vec::new(),
            symbol_page: 0,
            symbol_selected: 0,
            symbol_nav_active: false,
            learned: HashMap::new(),
            learned_snapshot: Arc::new(HashMap::new()),
            learn_sequence: 0,
            learning_enabled: true,
            symbols_loaded: false,
            stream_tx: None,
            stream_join: None,
            stream_latest_id: Arc::new(AtomicU64::new(0)),
            stream_query_id: 0,
            stream_pending: false,
            stream_sink: None,
        }
    }

    pub fn initialize(&mut self, asset_dir: &Path) -> bool {
        self.shutdown();
        self.asset_dir = asset_dir.to_path_buf();
        if !self.load_core() {
            self.shutdown();
            return false;
        }
        self.symbols_loaded = false;
        self.symbols.clear();
        if let Some(app_data) = std::env::var_os("APPDATA") {
            let mut dir = PathBuf::from(app_data);
            dir.push("Conime");
            let _ = fs::create_dir(&dir);
            dir.push("zhuyin_learned.txt");
            self.learned_path = Some(dir);
        }
        self.load_learned();
        if let Some(app_data) = std::env::var_os("APPDATA") {
            let mut path = PathBuf::from(app_data);
            path.push("Conime");
            path.push("config");
            let _ = fs::create_dir_all(&path);
            path.push("user_hotwords.bin");
            if let Some(core) = self.mapped.as_mut().and_then(|m| m.core.as_mut()) {
                core.load_voice_learner(&path);
            }
        }
        self.load_script_mode();
        self.load_symbol_width();
        self.initialized = true;
        true
    }

    pub fn shutdown(&mut self) {
        let _ = self.save_voice_learner();
        self.invalidate_stream_query();
        self.stream_tx = None;
        self.stream_sink = None;
        if let Some(join) = self.stream_join.take() {
            let _ = join.join();
        }
        self.mapped = None;
        self.initialized = false;
        self.buffer.clear();
        self.symbol_keys.clear();
        self.candidates.clear();
        self.symbols.clear();
        self.long_press_items.clear();
        self.long_press_open = false;
        self.long_press_vk = 0;
        self.long_press_selected = 0;
        self.learned.clear();
        self.learned_snapshot = Arc::new(HashMap::new());
        self.learn_sequence = 0;
        self.symbols_open = false;
        self.symbols_loaded = false;
        self.english_input = false;
    }

    pub fn english_input(&self) -> bool {
        self.english_input
    }

    /// Switches between Zhuyin composition and direct ASCII letter input.
    /// Any in-progress composition is finalized by the caller beforehand.
    pub fn set_english_input(&mut self, english: bool) {
        if self.english_input == english {
            return;
        }
        self.english_input = english;
        self.reset();
    }

    /// Finalizes the active Zhuyin composition (if any) for an input-mode
    /// switch without touching the selected English mode.
    pub fn commit_composition(&mut self) -> Vec<u16> {
        if self.buffer.is_empty() {
            self.clear_composition();
            return Vec::new();
        }
        self.finalize_current()
    }

    /// Starts a background candidate query worker. The worker maps its own
    /// read-only view of the dictionary so the UI thread never blocks on
    /// candidate ranking and can paint the popup frame first.
    pub fn enable_candidate_streaming(&mut self, asset_dir: &Path) {
        if self.stream_tx.is_some() {
            return;
        }
        let mut path = asset_dir.to_path_buf();
        path.push("conime_core.bin");
        let (sender, receiver) = channel::<StreamRequest>();
        let latest = self.stream_latest_id.clone();
        let spawned = std::thread::Builder::new()
            .name("conime-candidates".to_string())
            .spawn(move || {
                let Some(mapped) = map_core_file(&path) else {
                    return;
                };
                let Some(core) = mapped.core.as_ref() else {
                    return;
                };
                // Warm the rank tables and candidate data pages off the UI thread.
                let warm: Vec<u16> = "ㄅ".encode_utf16().collect();
                let _ = core.candidates(&warm, true);
                while let Ok(request) = receiver.recv() {
                    if request.query_id != latest.load(Ordering::Relaxed) {
                        continue;
                    }
                    let learned = request.learned.clone();
                    let traditional = request.traditional;
                    let prefix = request.prefix;
                    let sink = request.sink;
                    let query_id = request.query_id;
                    core.candidates_progressive_with_learned(
                        &prefix,
                        traditional,
                        learned.as_deref(),
                        |points, final_result| {
                            if query_id != latest.load(Ordering::Relaxed) {
                                return false;
                            }
                            let mut items = Vec::with_capacity(points.len());
                            for &code_point in points {
                                let mut text = Vec::new();
                                append_code_point(&mut text, code_point);
                                items.push(text);
                            }
                            sink(CandidateStreamBatch {
                                query_id,
                                items,
                                final_result,
                            });
                            true
                        },
                    );
                }
            });
        if let Ok(join) = spawned {
            self.stream_tx = Some(sender);
            self.stream_join = Some(join);
        }
    }

    pub fn set_candidate_stream_callback(
        &mut self,
        callback: Box<dyn Fn(CandidateStreamBatch) + Send + Sync>,
    ) {
        self.stream_sink = Some(Arc::from(callback));
    }

    fn invalidate_stream_query(&mut self) {
        self.stream_query_id = self.stream_query_id.wrapping_add(1);
        self.stream_latest_id
            .store(self.stream_query_id, Ordering::Relaxed);
        self.stream_pending = false;
    }

    fn begin_stream_query(&mut self, next: &[u16]) -> bool {
        let Some(sender) = self.stream_tx.as_ref() else {
            return false;
        };
        let Some(sink) = self.stream_sink.clone() else {
            return false;
        };
        if self.mapped.as_ref().and_then(|m| m.core.as_ref()).is_none() || next.is_empty() {
            return false;
        }
        self.stream_query_id = self.stream_query_id.wrapping_add(1);
        let query_id = self.stream_query_id;
        self.stream_latest_id.store(query_id, Ordering::Relaxed);
        let learned = if self.learning_enabled {
            Some(self.learned_snapshot.clone())
        } else {
            None
        };
        let request = StreamRequest {
            query_id,
            prefix: next.to_vec(),
            traditional: is_display_traditional(self.script_mode),
            learned,
            sink,
        };
        if sender.send(request).is_err() {
            return false;
        }
        self.buffer = next.to_vec();
        self.candidates.clear();
        self.selected = 0;
        self.page = 0;
        self.nav_active = false;
        self.stream_pending = true;
        true
    }

    pub fn apply_stream_batch(&mut self, batch: CandidateStreamBatch) -> bool {
        if !self.stream_pending || batch.query_id != self.stream_query_id {
            return false;
        }
        self.candidates = batch.items;
        if batch.final_result {
            self.stream_pending = false;
        }
        if self.selected >= self.candidates.len() {
            self.selected = 0;
            self.page = 0;
        }
        true
    }

    pub fn is_stream_pending(&self) -> bool {
        self.stream_pending
    }

    /// Makes sure sync engine logic (commit, navigation, tone edits) always
    /// observes the complete candidate list even if a streamed query is still
    /// in flight.
    fn ensure_candidates_ready(&mut self) {
        if !self.stream_pending {
            return;
        }
        self.invalidate_stream_query();
        self.candidates.clear();
        if self.buffer.is_empty() {
            return;
        }
        let points = match self.mapped.as_ref().and_then(|m| m.core.as_ref()) {
            Some(core) => core.candidates(&self.buffer, is_display_traditional(self.script_mode)),
            None => return,
        };
        let mut updated = Vec::with_capacity(points.len());
        for point in points {
            let mut text = Vec::new();
            append_code_point(&mut text, point);
            updated.push(text);
        }
        self.candidates = updated;
        if self.candidates.is_empty() {
            self.selected = 0;
            self.page = 0;
        } else if self.selected >= self.candidates.len() {
            self.selected = 0;
        }
    }

    fn load_core(&mut self) -> bool {
        let mut path = self.asset_dir.clone();
        path.push("conime_core.bin");
        match map_core_file(&path) {
            Some(mapped) => {
                self.mapped = Some(mapped);
                true
            }
            None => false,
        }
    }

    fn ensure_symbols_loaded(&mut self) {
        if !self.symbols_loaded {
            self.load_symbols();
        }
    }

    fn load_symbols(&mut self) {
        self.symbols.clear();
        self.symbols_loaded = true;
        let mut path = self.asset_dir.clone();
        path.push("symbols.txt");
        let Ok(bytes) = fs::read(path) else { return; };
        if bytes.is_empty() {
            return;
        }
        let Ok(text) = String::from_utf8(bytes) else { return; };
        let mut start = 0usize;
        let bytes = text.as_bytes();
        while start <= bytes.len() {
            let end = text[start..]
                .find('\n')
                .map(|offset| start + offset)
                .unwrap_or(bytes.len());
            let mut line = &text[start..end];
            if let Some(stripped) = line.strip_suffix('\r') {
                line = stripped;
            }
            if !line.is_empty() {
                self.symbols.push(to_u16(line));
            }
            if end == bytes.len() {
                break;
            }
            start = end + 1;
        }
    }

    fn sort_learned(entry: &mut LearnedEntry) {
        entry.chars.sort_by(|left, right| {
            right
                .count
                .cmp(&left.count)
                .then_with(|| right.last_used.cmp(&left.last_used))
        });
    }

    fn learned_chars(entry: &LearnedEntry) -> Vec<u16> {
        let mut out = Vec::new();
        for learned in &entry.chars {
            out.extend_from_slice(&learned.text);
        }
        out
    }

    fn decode_learned_points(text: &[u16]) -> Vec<u32> {
        let mut out = Vec::new();
        let mut index = 0usize;
        while index < text.len() {
            let mut code_point = u32::from(text[index]);
            if (0xD800..=0xDBFF).contains(&code_point) && index + 1 < text.len() {
                let low = u32::from(text[index + 1]);
                if (0xDC00..=0xDFFF).contains(&low) {
                    code_point = 0x10000 + ((code_point - 0xD800) << 10) + (low - 0xDC00);
                    index += 1;
                }
            }
            out.push(code_point);
            index += 1;
        }
        out
    }

    fn rebuild_learned_snapshot(&mut self) {
        let mut snapshot: LearnedPoints = HashMap::with_capacity(self.learned.len());
        for (key, entry) in &self.learned {
            if key.is_empty() || entry.chars.is_empty() {
                continue;
            }
            let ordered = Self::learned_chars(entry);
            let points = Self::decode_learned_points(&ordered);
            if !points.is_empty() {
                snapshot.insert(key.clone(), points);
            }
        }
        self.learned_snapshot = Arc::new(snapshot);
    }

    fn load_learned(&mut self) {
        self.learned.clear();
        self.learned_snapshot = Arc::new(HashMap::new());
        self.learn_sequence = 0;
        let Some(path) = self.learned_path.clone() else { return; };
        let Ok(bytes) = fs::read(path) else { return; };
        if bytes.is_empty() {
            return;
        }
        let Ok(text) = String::from_utf8(bytes) else { return; };
        for line in text.split('\n') {
            let line = line.strip_suffix('\r').unwrap_or(line);
            if line.is_empty() {
                continue;
            }
            let mut parts = line.splitn(3, '\t');
            let key_str = parts.next().unwrap_or("");
            let chars_part = parts.next().unwrap_or("");
            let counts_part = parts.next().unwrap_or("");
            if key_str.is_empty() || chars_part.is_empty() {
                continue;
            }
            let key = to_u16(key_str);
            let chars = split_code_points(&to_u16(chars_part));
            let mut counts: Vec<u32> = Vec::new();
            if !counts_part.is_empty() {
                for token in counts_part.split(',') {
                    let mut value: u64 = 0;
                    let valid = !token.is_empty() && token.chars().all(|c| c.is_ascii_digit());
                    for ch in token.chars() {
                        if let Some(digit) = ch.to_digit(10) {
                            value = value
                                .saturating_mul(10)
                                .saturating_add(digit as u64)
                                .min(MAX_LEARNED_COUNT as u64);
                        }
                    }
                    counts.push(if valid && value > 0 {
                        value.min(MAX_LEARNED_COUNT as u64) as u32
                    } else {
                        1
                    });
                }
            }
            let mut entry = LearnedEntry::default();
            for (index, text) in chars.into_iter().enumerate() {
                if text.is_empty() {
                    continue;
                }
                let count = counts.get(index).copied().unwrap_or(1);
                let last_used = (counts.len().max(0) as u64).saturating_sub(index as u64);
                // C++ uses chars.size() - index, not counts.size().
                let _ = last_used;
                let last = (0..1).map(|_| 0).sum::<u64>();
                let _ = last;
                // keep the original behavior below with the actual char count
                let text_len_count = 0u64;
                let _ = text_len_count;
                entry.chars.push(LearnedChar { text, count, last_used: index as u64 });
            }
            // Recompute lastUsed exactly as C++: chars.size() - index (with index of
            // the original split list).
            let total_chars = entry.chars.len();
            for (index, learned) in entry.chars.iter_mut().enumerate() {
                learned.last_used = (total_chars - index) as u64;
            }
            if !entry.chars.is_empty() {
                Self::sort_learned(&mut entry);
                if entry.chars.len() > MAX_LEARNED_PER_KEY {
                    entry.chars.truncate(MAX_LEARNED_PER_KEY);
                }
                self.learn_sequence = self.learn_sequence.max(entry.chars.len() as u64);
                let ordered = Self::learned_chars(&entry);
                self.learned.insert(key.clone(), entry);
                if let Some(core) = self.mapped.as_mut().and_then(|m| m.core.as_mut()) {
                    core.set_learned(&key, &ordered);
                }
            }
        }
        self.rebuild_learned_snapshot();
    }

    fn load_script_mode(&mut self) {
        let settings = config::load_settings();
        self.script_mode = script_mode_from_value(&settings.script_mode);
    }

    pub fn script_mode(&self) -> ScriptMode {
        self.script_mode
    }

    pub fn set_script_mode(&mut self, mode: ScriptMode) {
        if self.script_mode == mode {
            return;
        }
        self.script_mode = mode;
        if !self.buffer.is_empty() {
            let current = self.buffer.clone();
            if !self.try_set_buffer(&current) {
                self.clear_composition();
            }
        }
    }

    pub fn reload_script_mode(&mut self) {
        let settings = config::load_settings();
        let mode = script_mode_from_value(&settings.script_mode);
        if mode != self.script_mode {
            self.set_script_mode(mode);
        }
    }

    pub fn full_width_symbols(&self) -> bool {
        self.full_width_symbols
    }

    pub fn set_full_width_symbols(&mut self, enabled: bool) {
        self.full_width_symbols = enabled;
    }

    pub fn reload_symbol_width(&mut self) {
        self.full_width_symbols = config::load_full_width_symbols();
    }

    fn load_symbol_width(&mut self) {
        self.full_width_symbols = config::load_full_width_symbols();
    }

    fn save_learned(&mut self) {
        let Some(path) = self.learned_path.clone() else { return; };
        let mut content = String::new();
        for (key, entry) in self.learned.iter_mut() {
            if key.is_empty() || entry.chars.is_empty() {
                continue;
            }
            Self::sort_learned(entry);
            if entry.chars.len() > MAX_LEARNED_PER_KEY {
                entry.chars.truncate(MAX_LEARNED_PER_KEY);
            }
            content.push_str(&from_u16(key));
            content.push('\t');
            for learned in &entry.chars {
                content.push_str(&from_u16(&learned.text));
            }
            content.push('\t');
            for (index, learned) in entry.chars.iter().enumerate() {
                if index > 0 {
                    content.push(',');
                }
                content.push_str(&learned.count.to_string());
            }
            content.push('\n');
        }
        let temp = path.with_extension("txt.tmp");
        let _ = fs::write(&temp, content.as_bytes());
        let _ = fs::rename(&temp, &path);
    }

    fn long_press_symbols(&self, vk: u32) -> Vec<Vec<u16>> {
        let mut items = Vec::new();
        if let Some((plain, shifted)) = ascii_key_characters(vk) {
            if plain != 0 {
                items.push(vec![plain]);
            }
            if shifted != 0 && shifted != plain {
                items.push(vec![shifted]);
            }
        }
        if let Some(zhuyin) = self.map_bopomofo(vk) {
            items.push(vec![zhuyin]);
        }
        for item in items.iter_mut() {
            *item = self.apply_symbol_width(item);
        }
        items
    }

    pub fn can_long_press(&self, vk: u32) -> bool {
        !self.english_input && self.long_press_symbols(vk).len() >= 2
    }

    pub fn begin_long_press(&mut self, vk: u32) -> bool {
        let items = self.long_press_symbols(vk);
        if items.len() < 2 {
            return false;
        }
        self.cancel_pending_badge();
        self.long_press_open = true;
        self.long_press_vk = vk;
        self.long_press_items = items;
        self.long_press_selected = 0;
        true
    }

    pub fn cycle_long_press(&mut self, delta: i32) -> bool {
        if !self.long_press_open || self.long_press_items.is_empty() {
            return false;
        }
        let count = self.long_press_items.len() as i32;
        let mut next = (self.long_press_selected + delta) % count;
        if next < 0 {
            next += count;
        }
        self.long_press_selected = next;
        true
    }

    pub fn finish_long_press(&mut self) -> EngineOutcome {
        let mut out = EngineOutcome::default();
        if !self.long_press_open || self.long_press_items.is_empty() {
            return out;
        }
        let index = self
            .long_press_selected
            .clamp(0, self.long_press_items.len() as i32 - 1) as usize;
        let selected_symbol = self.long_press_items[index].clone();
        self.long_press_open = false;
        self.long_press_vk = 0;
        self.long_press_items.clear();
        self.long_press_selected = 0;

        out.eaten = true;
        if !self.buffer.is_empty() {
            let display = self.current_display_candidate();
            if !display.is_empty() {
                out.commit_text = self.to_output_text(&display);
                self.learn_display(&display);
            }
            self.clear_composition();
        }
        out.commit_text.extend_from_slice(&selected_symbol);
        out
    }

    pub fn cancel_long_press(&mut self) {
        self.long_press_open = false;
        self.long_press_vk = 0;
        self.long_press_items.clear();
        self.long_press_selected = 0;
    }

    fn map_bopomofo(&self, vk: u32) -> Option<u16> {
        let mapped = match vk {
            0x31 => 0x3105,
            0x51 => 0x3106,
            0x41 => 0x3107,
            0x5A => 0x3108,
            0x32 => 0x3109,
            0x57 => 0x310A,
            0x53 => 0x310B,
            0x58 => 0x310C,
            0x45 => 0x310D,
            0x44 => 0x310E,
            0x43 => 0x310F,
            0x52 => 0x3110,
            0x46 => 0x3111,
            0x56 => 0x3112,
            0x35 => 0x3113,
            0x54 => 0x3114,
            0x47 => 0x3115,
            0x42 => 0x3116,
            0x59 => 0x3117,
            0x48 => 0x3118,
            0x4E => 0x3119,
            0x55 => 0x3127,
            0x4A => 0x3128,
            0x4D => 0x3129,
            0x38 => 0x311A,
            0x49 => 0x311B,
            0x4B => 0x311C,
            VK_OEM_COMMA => 0x311D,
            0x39 => 0x311E,
            0x4F => 0x311F,
            0x4C => 0x3120,
            VK_OEM_PERIOD => 0x3121,
            0x30 => 0x3122,
            0x50 => 0x3123,
            VK_OEM_1 => 0x3124,
            VK_OEM_2 => 0x3125,
            VK_OEM_MINUS => 0x3126,
            VK_OEM_5 => 0x3126,
            0x36 => 0x02CA,
            0x33 => 0x02C7,
            0x34 => 0x02CB,
            0x37 => 0x02D9,
            _ => return None,
        };
        Some(mapped)
    }

    fn is_tone(symbol: &[u16]) -> bool {
        symbol == [0x02CA] || symbol == [0x02C7] || symbol == [0x02CB] || symbol == [0x02D9]
    }

    fn is_initial(&self, symbol: &[u16]) -> bool {
        matches!(
            symbol,
            [0x3105]
                | [0x3106]
                | [0x3107]
                | [0x3108]
                | [0x3109]
                | [0x310A]
                | [0x310B]
                | [0x310C]
                | [0x310D]
                | [0x310E]
                | [0x310F]
                | [0x3110]
                | [0x3111]
                | [0x3112]
                | [0x3113]
                | [0x3114]
                | [0x3115]
                | [0x3116]
                | [0x3117]
                | [0x3118]
                | [0x3119]
        )
    }

    fn apply_buffer(&mut self, next: Vec<u16>, require_prefix: bool, require_candidates: bool) -> bool {
        if self.mapped.as_ref().and_then(|m| m.core.as_ref()).is_none() || next.is_empty() {
            return false;
        }
        let traditional = is_display_traditional(self.script_mode);
        let streaming = self.stream_tx.is_some() && self.stream_sink.is_some();
        {
            let core = self.mapped.as_ref().and_then(|m| m.core.as_ref()).unwrap();
            if require_prefix && !core.is_prefix(&next) {
                return false;
            }
            if require_candidates && streaming && !core.has_candidates(&next, traditional) {
                return false;
            }
        }
        if streaming && self.begin_stream_query(&next) {
            return true;
        }
        let points = {
            let core = self.mapped.as_ref().and_then(|m| m.core.as_ref()).unwrap();
            core.candidates(&next, traditional)
        };
        if require_candidates && points.is_empty() {
            return false;
        }
        let mut updated = Vec::with_capacity(points.len());
        for point in points {
            let mut text = Vec::new();
            append_code_point(&mut text, point);
            updated.push(text);
        }
        self.invalidate_stream_query();
        self.buffer = next;
        self.candidates = updated;
        self.selected = 0;
        self.page = 0;
        self.nav_active = false;
        true
    }

    fn try_set_buffer(&mut self, next: &[u16]) -> bool {
        self.apply_buffer(next.to_vec(), true, false)
    }
    fn try_set_tone_buffer(&mut self, next: &[u16]) -> bool {
        self.apply_buffer(next.to_vec(), false, true)
    }
    fn try_set_raw_buffer(&mut self, next: &[u16]) -> bool {
        self.apply_buffer(next.to_vec(), false, false)
    }

    fn clear_composition(&mut self) {
        self.invalidate_stream_query();
        self.buffer.clear();
        self.symbol_keys.clear();
        self.candidates.clear();
        self.selected = 0;
        self.page = 0;
        self.nav_active = false;
        self.badge_column = 0;
        self.badge_vk = 0;
    }

    fn reset_navigation(&mut self) {
        self.selected = 0;
        self.page = 0;
        self.nav_active = false;
    }

    fn current_display_candidate(&self) -> Vec<u16> {
        if self.candidates.is_empty() {
            return Vec::new();
        }
        let index = if self.selected < self.candidates.len() {
            self.selected
        } else {
            0
        };
        self.candidates[index].clone()
    }

    fn apply_symbol_width(&self, symbol: &[u16]) -> Vec<u16> {
        if !self.full_width_symbols || symbol.len() != 1 {
            return symbol.to_vec();
        }
        vec![full_width_symbol_char(symbol[0])]
    }

    fn to_output_text(&self, display: &[u16]) -> Vec<u16> {
        let Some(core) = self.mapped.as_ref().and_then(|m| m.core.as_ref()) else {
            return display.to_vec();
        };
        if display.is_empty() {
            return Vec::new();
        }
        let direction = match self.script_mode {
            ScriptMode::TraditionalToSimplified => CONVERSION_T2S,
            ScriptMode::SimplifiedToTraditional => CONVERSION_S2T,
            _ => 0,
        };
        if direction == 0 {
            return display.to_vec();
        }
        core.to_output(display, direction).unwrap_or_default()
    }

    fn learn_display(&mut self, display: &[u16]) {
        if !self.learning_enabled || self.buffer.is_empty() || display.is_empty() {
            return;
        }
        let key = trim_trailing_tones(self.buffer.clone());
        if key.is_empty() {
            return;
        }
        {
            let entry = self.learned.entry(key.clone()).or_default();
            let mut found = false;
            for learned in &mut entry.chars {
                if learned.text == display {
                    learned.count = learned.count.saturating_add(1).min(MAX_LEARNED_COUNT);
                    learned.last_used = self.learn_sequence + 1;
                    found = true;
                    break;
                }
            }
            self.learn_sequence = self.learn_sequence.saturating_add(1);
            if !found {
                entry.chars.push(LearnedChar {
                    text: display.to_vec(),
                    count: 1,
                    last_used: self.learn_sequence,
                });
            }
            Self::sort_learned(entry);
            if entry.chars.len() > MAX_LEARNED_PER_KEY {
                entry.chars.truncate(MAX_LEARNED_PER_KEY);
            }
        }
        let ordered = self.learned.get(&key).map(Self::learned_chars).unwrap_or_default();
        if let Some(core) = self.mapped.as_mut().and_then(|m| m.core.as_mut()) {
            core.set_learned(&key, &ordered);
        }
        self.rebuild_learned_snapshot();
        self.save_learned();
    }

    fn finalize_current(&mut self) -> Vec<u16> {
        self.ensure_candidates_ready();
        let display = self.current_display_candidate();
        if display.is_empty() {
            self.clear_composition();
            return Vec::new();
        }
        let output = self.to_output_text(&display);
        self.learn_display(&display);
        self.clear_composition();
        output
    }

    fn handle_symbol(&mut self, symbol: &[u16], vk: u32, out: &mut EngineOutcome) {
        out.eaten = true;
        if symbol.is_empty() {
            return;
        }
        let tone = Self::is_tone(symbol);
        if self.buffer.is_empty() {
            if tone {
                return;
            }
            if self.try_set_raw_buffer(symbol) {
                self.symbol_keys.push(vk);
            }
            return;
        }
        let last_tone = self.buffer.last().map(|&c| Self::is_tone(&[c])).unwrap_or(false);
        if last_tone {
            if tone {
                let mut next = self.buffer.clone();
                next.pop();
                next.extend_from_slice(symbol);
                if self.try_set_buffer(&next) {
                    let previous = self.symbol_keys.last().copied().unwrap_or(0);
                    if self.symbol_keys.is_empty() {
                        self.symbol_keys.push(vk);
                    } else if let Some(last) = self.symbol_keys.last_mut() {
                        *last = vk;
                    }
                    out.replaced_key = previous;
                    out.replaced_key_still_used =
                        previous != 0 && self.symbol_keys.contains(&previous);
                }
                return;
            }
            out.commit_text = self.finalize_current();
            if self.try_set_buffer(symbol) {
                self.symbol_keys.push(vk);
            } else {
                self.clear_composition();
            }
            return;
        }
        if tone {
            let mut next = self.buffer.clone();
            next.extend_from_slice(symbol);
            if self.try_set_tone_buffer(&next) {
                self.symbol_keys.push(vk);
            }
            return;
        }
        if self.is_initial(symbol) {
            out.commit_text = self.finalize_current();
            if self.try_set_raw_buffer(symbol) {
                self.symbol_keys.push(vk);
            } else {
                self.clear_composition();
            }
            return;
        }
        let mut next = self.buffer.clone();
        next.extend_from_slice(symbol);
        if self.try_set_buffer(&next) {
            self.symbol_keys.push(vk);
            return;
        }
        out.commit_text = self.finalize_current();
        if self.try_set_buffer(symbol) {
            self.symbol_keys.push(vk);
        } else {
            self.clear_composition();
        }
    }

    fn move_candidate_selection(&mut self, dx: i32, dy: i32) {
        if self.candidates.is_empty() {
            return;
        }
        let total = self.candidates.len() as i32;
        let page_start = self.page * PAGE_SIZE;
        let page_end = (page_start + PAGE_SIZE).min(total);
        if page_end <= page_start {
            return;
        }
        let mut current = self.selected as i32;
        if current < page_start || current >= page_end {
            current = page_start;
        }
        let next = current + dx + dy * GRID_COLS;
        self.selected = next.clamp(page_start, page_end - 1) as usize;
        self.nav_active = true;
    }

    fn move_symbol_selection(&mut self, dx: i32, dy: i32) {
        if self.symbols.is_empty() {
            return;
        }
        let total = self.symbols.len() as i32;
        let page_start = self.symbol_page * PAGE_SIZE;
        let page_end = (page_start + PAGE_SIZE).min(total);
        if page_end <= page_start {
            return;
        }
        let mut current = page_start + self.symbol_selected;
        if current < page_start || current >= page_end {
            current = page_start;
        }
        let next = current + dx + dy * GRID_COLS;
        let clamped = next.clamp(page_start, page_end - 1);
        self.symbol_selected = clamped - page_start;
        self.symbol_nav_active = true;
    }

    fn page_candidates(&mut self, delta: i32) {
        if self.candidates.is_empty() {
            return;
        }
        let page_count = (self.candidates.len() as i32 + PAGE_SIZE - 1) / PAGE_SIZE;
        let next = (self.page + delta).clamp(0, (page_count - 1).max(0));
        if next == self.page {
            return;
        }
        self.page = next;
        self.selected = (self.page * PAGE_SIZE) as usize;
    }

    fn page_symbols(&mut self, delta: i32) {
        if self.symbols.is_empty() {
            return;
        }
        let page_count = (self.symbols.len() as i32 + PAGE_SIZE - 1) / PAGE_SIZE;
        let next = (self.symbol_page + delta).clamp(0, (page_count - 1).max(0));
        if next == self.symbol_page {
            return;
        }
        self.symbol_page = next;
        self.symbol_selected = 0;
    }

    fn open_symbols(&mut self) {
        self.ensure_symbols_loaded();
        self.symbols_open = true;
        self.symbol_page = 0;
        self.symbol_selected = 0;
        self.symbol_nav_active = false;
        self.badge_column = 0;
    }

    fn close_symbols(&mut self) {
        self.symbols_open = false;
        self.symbol_page = 0;
        self.symbol_selected = 0;
        self.symbol_nav_active = false;
        self.badge_column = 0;
    }

    pub fn reset(&mut self) {
        self.cancel_long_press();
        self.clear_composition();
        self.close_symbols();
    }

    fn is_ascii_letter_key(vk: u32) -> bool {
        (b'A' as u32..=b'Z' as u32).contains(&vk)
    }

    pub fn can_handle(&self, input: &KeyInput) -> bool {
        if input.ctrl || input.alt {
            return false;
        }
        if self.english_input {
            return Self::is_ascii_letter_key(input.vk);
        }
        if input.shift && Self::is_digit_key(input.vk) && self.has_visible_grid() {
            return true;
        }
        if input.shift && input.vk == VK_TAB {
            return true;
        }
        if self.symbols_open {
            return true;
        }
        if input.shift
            && (input.vk == VK_OEM_COMMA || input.vk == VK_OEM_PERIOD || input.vk == VK_OEM_2)
        {
            return true;
        }
        if matches!(input.vk, VK_BACK | VK_ESCAPE | VK_SPACE | VK_RETURN) {
            return !self.buffer.is_empty();
        }
        if matches!(
            input.vk,
            VK_TAB | VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN
        ) {
            return !self.buffer.is_empty();
        }
        if input.vk == VK_PRIOR || input.vk == VK_NEXT {
            return !self.buffer.is_empty();
        }
        if input.vk == VK_OEM_MINUS {
            return !input.shift || !self.buffer.is_empty();
        }
        if input.vk == VK_OEM_PLUS {
            return !self.buffer.is_empty();
        }
        self.map_bopomofo(input.vk).is_some()
    }

    pub fn handle_key(&mut self, input: &KeyInput) -> EngineOutcome {
        let mut out = self.handle_key_internal(input);
        if out.eaten {
            out.new_buffer = self.buffer.clone();
        }
        out
    }

    fn has_visible_grid(&self) -> bool {
        self.symbols_open
            || (!self.buffer.is_empty() && (!self.candidates.is_empty() || self.stream_pending))
    }

    fn is_digit_key(vk: u32) -> bool {
        (b'0' as u32..=b'9' as u32).contains(&vk)
    }

    fn handle_badge_digit(&mut self, vk: u32, out: &mut EngineOutcome) {
        out.eaten = true;
        out.badge_input = true;
        let digit = vk as i32 - b'0' as i32;
        if digit < 1 || digit > GRID_COLS {
            self.badge_column = 0;
            self.badge_vk = 0;
            return;
        }
        if self.badge_column == 0 {
            self.badge_column = digit;
            self.badge_vk = vk;
            return;
        }
        let column = self.badge_column;
        let row = digit;
        self.badge_column = 0;
        self.badge_vk = 0;
        let mut commit = self.commit_at(local_index_for_badge(column, row));
        commit.eaten = true;
        commit.badge_input = true;
        if !commit.commit_text.is_empty() {
            commit.badge_commit = true;
            commit.badge_column = column;
            commit.badge_row = row;
        }
        *out = commit;
    }

    pub fn has_pending_badge(&self) -> bool {
        self.badge_column > 0
    }

    pub fn pending_badge_column(&self) -> i32 {
        self.badge_column
    }

    pub fn pending_badge_vk(&self) -> u32 {
        self.badge_vk
    }

    pub fn cancel_pending_badge(&mut self) {
        self.badge_column = 0;
        self.badge_vk = 0;
    }

    pub fn commit_pending_badge(&mut self) -> EngineOutcome {
        let mut out = EngineOutcome::default();
        if self.badge_column <= 0 {
            return out;
        }
        let column = self.badge_column;
        let row = 1;
        self.badge_column = 0;
        self.badge_vk = 0;
        let mut commit = self.commit_at(local_index_for_badge(column, row));
        commit.eaten = true;
        commit.badge_input = true;
        if !commit.commit_text.is_empty() {
            commit.badge_commit = true;
            commit.badge_column = column;
            commit.badge_row = row;
        }
        out = commit;
        out
    }

    pub fn commit_at(&mut self, local_index: i32) -> EngineOutcome {
        let mut out = EngineOutcome::default();
        if local_index < 0 || local_index >= PAGE_SIZE {
            return out;
        }
        self.ensure_candidates_ready();
        if self.symbols_open {
            let total = self.symbols.len() as i32;
            let index = self.symbol_page * PAGE_SIZE + local_index;
            if index < 0 || index >= total {
                return out;
            }
            out.commit_text = self.symbols[index as usize].clone();
            self.close_symbols();
            out.eaten = true;
            out.new_buffer = self.buffer.clone();
            return out;
        }
        if self.buffer.is_empty() || self.candidates.is_empty() {
            return out;
        }
        let total = self.candidates.len() as i32;
        let index = self.page * PAGE_SIZE + local_index;
        if index < 0 || index >= total {
            return out;
        }
        self.selected = index as usize;
        let display = self.candidates[index as usize].clone();
        out.commit_text = self.to_output_text(&display);
        self.learn_display(&display);
        self.clear_composition();
        out.eaten = true;
        out.new_buffer = self.buffer.clone();
        out
    }

    fn handle_key_internal(&mut self, input: &KeyInput) -> EngineOutcome {
        let mut out = EngineOutcome::default();
        if input.ctrl || input.alt {
            return out;
        }
        if self.english_input {
            if Self::is_ascii_letter_key(input.vk) {
                let character = if input.shift {
                    input.vk as u16
                } else {
                    (input.vk as u16) + (b'a' - b'A') as u16
                };
                out.commit_text.push(character);
                out.eaten = true;
            }
            return out;
        }
        let needs_complete_candidates = input.vk == VK_TAB
            || matches!(
                input.vk,
                VK_LEFT
                    | VK_RIGHT
                    | VK_UP
                    | VK_DOWN
                    | VK_PRIOR
                    | VK_NEXT
                    | VK_OEM_MINUS
                    | VK_OEM_PLUS
                    | VK_SPACE
                    | VK_RETURN
            )
            || (input.shift && Self::is_digit_key(input.vk));
        if self.stream_pending && needs_complete_candidates && !self.buffer.is_empty() {
            self.ensure_candidates_ready();
        }

        if input.shift && Self::is_digit_key(input.vk) && self.has_visible_grid() {
            self.handle_badge_digit(input.vk, &mut out);
            return out;
        }
        self.badge_column = 0;
        self.badge_vk = 0;
        if self.long_press_open {
            out.eaten = true;
            return out;
        }

        if self.symbols_open {
            if input.shift && input.vk == VK_TAB {
                self.close_symbols();
                out.eaten = true;
                return out;
            }
            match input.vk {
                VK_ESCAPE | VK_BACK => self.close_symbols(),
                VK_TAB => {
                    let total = self.symbols.len() as i32;
                    let page_start = self.symbol_page * PAGE_SIZE;
                    let count = PAGE_SIZE.min(total - page_start).max(0);
                    if count > 0 {
                        if !self.symbol_nav_active {
                            self.symbol_nav_active = true;
                            if self.symbol_selected < 0 || self.symbol_selected >= count {
                                self.symbol_selected = 0;
                            }
                        }
                        self.symbol_selected = (self.symbol_selected + 1) % count;
                    }
                }
                VK_LEFT => self.move_symbol_selection(-1, 0),
                VK_RIGHT => self.move_symbol_selection(1, 0),
                VK_UP => self.move_symbol_selection(0, -1),
                VK_DOWN => self.move_symbol_selection(0, 1),
                VK_OEM_MINUS | VK_PRIOR => self.page_symbols(-1),
                VK_OEM_PLUS | VK_NEXT => self.page_symbols(1),
                VK_SPACE | VK_RETURN => {
                    let total = self.symbols.len() as i32;
                    let index = self.symbol_page * PAGE_SIZE + self.symbol_selected;
                    if index >= 0 && index < total {
                        out.commit_text = self.symbols[index as usize].clone();
                    }
                    self.close_symbols();
                }
                _ => {}
            }
            out.eaten = true;
            return out;
        }

        if input.shift && input.vk == VK_TAB {
            if !self.buffer.is_empty() && !self.candidates.is_empty() {
                let total = self.candidates.len() as i32;
                let page_start = self.page * PAGE_SIZE;
                let page_end = (page_start + PAGE_SIZE).min(total);
                let count = page_end - page_start;
                if count > 0 {
                    self.nav_active = true;
                    let mut local = self.selected as i32 - page_start;
                    if local < 0 || local >= count {
                        local = 0;
                    }
                    local = (local - 1 + count) % count;
                    self.selected = (page_start + local) as usize;
                }
                out.eaten = true;
                return out;
            }
            if !self.buffer.is_empty() {
                out.commit_text = self.finalize_current();
            }
            self.open_symbols();
            out.eaten = true;
            return out;
        }

        if input.shift
            && (input.vk == VK_OEM_COMMA || input.vk == VK_OEM_PERIOD || input.vk == VK_OEM_2)
        {
            if !self.buffer.is_empty() {
                out.commit_text = self.finalize_current();
            }
            let punctuation = if input.vk == VK_OEM_COMMA {
                b',' as u16
            } else if input.vk == VK_OEM_PERIOD {
                b'.' as u16
            } else {
                b'?' as u16
            };
            out.commit_text
                .extend_from_slice(&self.apply_symbol_width(&[punctuation]));
            out.eaten = true;
            return out;
        }

        if input.vk == VK_BACK {
            if self.buffer.is_empty() {
                return out;
            }
            out.removed_key = self.symbol_keys.last().copied().unwrap_or(0);
            self.symbol_keys.pop();
            out.removed_key_still_used =
                out.removed_key != 0 && self.symbol_keys.contains(&out.removed_key);
            self.buffer.pop();
            if self.buffer.is_empty() {
                self.clear_composition();
            } else {
                let next = self.buffer.clone();
                if !self.try_set_buffer(&next) {
                    self.invalidate_stream_query();
                    self.buffer = next;
                    self.candidates.clear();
                    self.reset_navigation();
                }
            }
            out.eaten = true;
            return out;
        }

        if input.vk == VK_ESCAPE {
            if self.buffer.is_empty() {
                return out;
            }
            self.clear_composition();
            out.eaten = true;
            return out;
        }

        if input.vk == VK_TAB {
            if self.buffer.is_empty() {
                return out;
            }
            if !self.candidates.is_empty() {
                let total = self.candidates.len() as i32;
                let page_start = self.page * PAGE_SIZE;
                let page_end = (page_start + PAGE_SIZE).min(total);
                let count = page_end - page_start;
                if count > 0 {
                    if !self.nav_active {
                        self.nav_active = true;
                        if self.selected < page_start as usize || self.selected >= page_end as usize {
                            self.selected = page_start as usize;
                        }
                    }
                    let mut local = self.selected as i32 - page_start;
                    if local < 0 || local >= count {
                        local = 0;
                    }
                    local = (local + 1) % count;
                    self.selected = (page_start + local) as usize;
                }
            }
            out.eaten = true;
            return out;
        }

        if matches!(input.vk, VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN) {
            if self.buffer.is_empty() {
                return out;
            }
            if !self.candidates.is_empty() {
                match input.vk {
                    VK_LEFT => self.move_candidate_selection(-1, 0),
                    VK_RIGHT => self.move_candidate_selection(1, 0),
                    VK_UP => self.move_candidate_selection(0, -1),
                    _ => self.move_candidate_selection(0, 1),
                }
            }
            out.eaten = true;
            return out;
        }

        if input.vk == VK_OEM_MINUS || input.vk == VK_OEM_PLUS {
            if !self.buffer.is_empty() {
                self.page_candidates(if input.vk == VK_OEM_MINUS { -1 } else { 1 });
                out.eaten = true;
                return out;
            }
            if input.vk == VK_OEM_PLUS || input.shift {
                return out;
            }
        }

        if input.vk == VK_PRIOR || input.vk == VK_NEXT {
            if !self.buffer.is_empty() {
                self.page_candidates(if input.vk == VK_PRIOR { -1 } else { 1 });
                out.eaten = true;
                return out;
            }
            return out;
        }

        if input.vk == VK_SPACE || input.vk == VK_RETURN {
            if self.buffer.is_empty() {
                return out;
            }
            out.commit_text = self.finalize_current();
            out.eaten = true;
            return out;
        }

        if let Some(symbol) = self.map_bopomofo(input.vk) {
            self.handle_symbol(&[symbol], input.vk, &mut out);
            return out;
        }
        out
    }

    pub fn get_window_state(&self) -> WindowState {
        let mut state = WindowState::default();
        if self.long_press_open && !self.long_press_items.is_empty() {
            state.visible = true;
            state.symbols = true;
            state.title = to_u16("長按");
            state.items = self.long_press_items.clone();
            state.page = 0;
            state.page_count = 1;
            state.page_start = 0;
            state.item_count = self.long_press_items.len() as i32;
            state.selected = self
                .long_press_selected
                .clamp(0, (state.item_count - 1).max(0));
            return state;
        }
        if self.symbols_open && !self.symbols.is_empty() {
            let total = self.symbols.len() as i32;
            let page_count = (total + PAGE_SIZE - 1) / PAGE_SIZE;
            let page = self.symbol_page.clamp(0, (page_count - 1).max(0));
            let page_start = page * PAGE_SIZE;
            state.visible = true;
            state.symbols = true;
            state.title = to_u16("符號");
            state.items = self.symbols.clone();
            state.page = page;
            state.page_count = page_count;
            state.page_start = page_start;
            state.item_count = PAGE_SIZE.min(total - page_start).max(0);
            state.selected = self
                .symbol_selected
                .clamp(0, (state.item_count - 1).max(0));
            return state;
        }
        if !self.buffer.is_empty() && (!self.candidates.is_empty() || self.stream_pending) {
            let total = self.candidates.len() as i32;
            let page_count = ((total + PAGE_SIZE - 1) / PAGE_SIZE).max(1);
            let page = self.page.clamp(0, (page_count - 1).max(0));
            let page_start = page * PAGE_SIZE;
            state.visible = true;
            state.symbols = false;
            state.pending = self.stream_pending;
            state.title = self.buffer.clone();
            state.items = self.candidates.clone();
            state.page = page;
            state.page_count = page_count;
            state.page_start = page_start;
            state.item_count = PAGE_SIZE.min(total - page_start).max(0);
            let local_selected = self.selected as i32 - page_start;
            state.selected = if state.item_count > 0 {
                local_selected.clamp(0, state.item_count - 1)
            } else {
                0
            };
            return state;
        }
        state
    }

    pub fn is_composing(&self) -> bool {
        !self.buffer.is_empty()
    }

    pub fn is_symbols_open(&self) -> bool {
        self.symbols_open
    }

    pub fn is_long_press_open(&self) -> bool {
        self.long_press_open
    }

    pub fn is_initialized(&self) -> bool {
        self.initialized
    }

    pub fn buffer(&self) -> &[u16] {
        &self.buffer
    }

    pub fn set_learning_enabled(&mut self, enabled: bool) {
        self.learning_enabled = enabled;
    }

    fn voice_core(&mut self) -> Option<&mut Core<'static>> {
        self.mapped.as_mut().and_then(|mapped| mapped.core.as_mut())
    }

    pub fn on_voice_committed(&mut self, text: &str) {
        if let Some(core) = self.voice_core() {
            core.on_voice_committed(text);
        }
    }

    pub fn on_backspace(&mut self) {
        if let Some(core) = self.voice_core() {
            core.on_backspace();
        }
    }

    pub fn on_manual_commit(&mut self, text: &str) {
        if let Some(core) = self.voice_core() {
            core.on_manual_commit(text);
        }
    }

    pub fn flush_voice_learner(&mut self) {
        if let Some(core) = self.voice_core() {
            core.flush_voice_learner();
        }
    }

    pub fn save_voice_learner(&mut self) -> bool {
        if self.mapped.is_none() {
            return false;
        }
        self.voice_core()
            .map(|core| core.save_voice_learner())
            .unwrap_or(false)
    }

    /// Reload the persisted correction word list from disk, replacing the
    /// in-memory learner (used when another process edited the shared file).
    pub fn reload_voice_learner_from<P: AsRef<Path>>(&mut self, path: P) -> bool {
        if self.mapped.is_none() {
            return false;
        }
        self.voice_core()
            .map(|core| core.load_voice_learner(path))
            .unwrap_or(false)
    }

    pub fn clear_voice_learner(&mut self) -> bool {
        if self.mapped.is_none() {
            return false;
        }
        self.voice_core()
            .map(|core| core.clear_voice_learner())
            .unwrap_or(false)
    }

    pub fn apply_voice_correction(&self, text: &str) -> String {
        match self.mapped.as_ref().and_then(|mapped| mapped.core.as_ref()) {
            Some(core) => core.apply_voice_correction(text),
            None => text.to_string(),
        }
    }
}
