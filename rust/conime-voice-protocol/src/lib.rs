//! Wire protocol and named-pipe transport shared by the TSF client and the
//! voice host running inside `conime-tray`.
//!
//! The TSF DLL only ever depends on this light crate; the heavy speech engine
//! lives in `conime-voice` and is linked into the tray process alone.
#![cfg(windows)]

#[cfg(verus_keep_ghost)]
pub mod verified;

pub mod frame;

use std::collections::HashMap;
use std::io;
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, LocalFree, ERROR_BROKEN_PIPE, ERROR_FILE_NOT_FOUND, ERROR_NO_DATA,
    ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, GENERIC_READ, GENERIC_WRITE, HANDLE,
    INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::{
    GetTokenInformation, TokenUser, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY,
    TOKEN_USER,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, WriteFile, OPEN_EXISTING, PIPE_ACCESS_DUPLEX,
};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, PeekNamedPipe, SetNamedPipeHandleState, WaitNamedPipeW,
    PIPE_NOWAIT, PIPE_READMODE_BYTE, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken, Sleep};

pub const PROTOCOL_VERSION: u32 = 1;
pub const DEFAULT_PIPE_NAME: &str = r"\\.\pipe\conime_voice_v1";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScriptMode {
    /// Display traditional, output traditional.
    Traditional,
    /// Display simplified, output simplified.
    Simplified,
    /// Display traditional, output simplified.
    TraditionalDisplaySimplifiedOutput,
    /// Display simplified, output traditional.
    SimplifiedDisplayTraditionalOutput,
}

impl ScriptMode {
    pub fn as_str(self) -> &'static str {
        match self {
            ScriptMode::Traditional => "tc",
            ScriptMode::Simplified => "sc",
            ScriptMode::TraditionalDisplaySimplifiedOutput => "tc_sc",
            ScriptMode::SimplifiedDisplayTraditionalOutput => "sc_tc",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "tc" => Some(ScriptMode::Traditional),
            "sc" => Some(ScriptMode::Simplified),
            "tc_sc" => Some(ScriptMode::TraditionalDisplaySimplifiedOutput),
            "sc_tc" => Some(ScriptMode::SimplifiedDisplayTraditionalOutput),
            _ => None,
        }
    }

    /// Mirrors Android's `scriptMode.outputTraditional` and the engine's
    /// commit conversion: speech output is converted simplified -> traditional
    /// in these two modes.
    pub fn output_traditional(self) -> bool {
        matches!(
            self,
            ScriptMode::Traditional | ScriptMode::SimplifiedDisplayTraditionalOutput
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StartOptions {
    pub chinese: bool,
    pub script_mode: ScriptMode,
}

impl Default for StartOptions {
    fn default() -> Self {
        Self {
            chinese: true,
            script_mode: ScriptMode::Traditional,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Start(StartOptions),
    Stop,
    Cancel,
    /// Update pre-roll capture ownership when the IME gains or loses focus.
    Focus(bool),
    Ping,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VoiceState {
    /// Models are still loading; microphone audio is being buffered and the
    /// session will move to `Listening` (or `Recognizing`) once ready.
    Initializing,
    Listening,
    Recognizing,
    Idle,
}

impl VoiceState {
    pub fn as_str(self) -> &'static str {
        match self {
            VoiceState::Initializing => "initializing",
            VoiceState::Listening => "listening",
            VoiceState::Recognizing => "recognizing",
            VoiceState::Idle => "idle",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "initializing" => Some(VoiceState::Initializing),
            "listening" => Some(VoiceState::Listening),
            "recognizing" => Some(VoiceState::Recognizing),
            "idle" => Some(VoiceState::Idle),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VoiceError {
    Busy,
    ModelUnavailable,
    Microphone,
    NoMatch,
    Disabled,
    Internal,
}

impl VoiceError {
    pub fn as_str(self) -> &'static str {
        match self {
            VoiceError::Busy => "busy",
            VoiceError::ModelUnavailable => "model",
            VoiceError::Microphone => "microphone",
            VoiceError::NoMatch => "nomatch",
            VoiceError::Disabled => "disabled",
            VoiceError::Internal => "internal",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "busy" => Some(VoiceError::Busy),
            "model" => Some(VoiceError::ModelUnavailable),
            "microphone" => Some(VoiceError::Microphone),
            "nomatch" => Some(VoiceError::NoMatch),
            "disabled" => Some(VoiceError::Disabled),
            "internal" => Some(VoiceError::Internal),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VoiceEvent {
    State(VoiceState),
    /// Normalized microphone level in 0..=1000.
    Level(u32),
    /// Streaming preview for one segment. `segment_id` prevents delayed
    /// packets from an already-committed segment overwriting the new preview.
    Partial { segment_id: u64, text: String },
    /// Mid-session committed segment; keeps listening state and the capsule
    /// open while the next segment continues.
    SegmentCommit { seq: u64, text: String },
    Final(String),
    Error(VoiceError),
}

/// Logical UI-status projection of the flat wire events above.
///
/// The named pipe intentionally carries only data/status frames; this enum
/// documents the UI states consumed by the in-process TSF capsule without
/// adding any window coordinates, screen positions or display commands to the
/// wire format.
#[derive(Clone, Debug, PartialEq)]
pub enum VoiceUiFrame {
    Initializing,
    Listening { rms_level: f32 },
    StreamingPreview { text: String },
    SegmentCommitted { seq: u64, text: String },
    Recognizing,
    Finalized { text: String },
    Cancelled { reason: Option<String> },
}

impl VoiceUiFrame {
    /// Maps one wire event onto the UI-facing status vocabulary.
    pub fn from_event(event: &VoiceEvent) -> Self {
        match event {
            VoiceEvent::State(VoiceState::Initializing) => VoiceUiFrame::Initializing,
            VoiceEvent::State(VoiceState::Listening) => VoiceUiFrame::Listening { rms_level: 0.0 },
            VoiceEvent::State(VoiceState::Recognizing) => VoiceUiFrame::Recognizing,
            VoiceEvent::State(VoiceState::Idle) => VoiceUiFrame::Cancelled { reason: None },
            VoiceEvent::Level(level) => VoiceUiFrame::Listening {
                rms_level: (*level).min(1000) as f32 / 1000.0,
            },
            VoiceEvent::Partial { text, .. } => {
                VoiceUiFrame::StreamingPreview { text: text.clone() }
            }
            VoiceEvent::SegmentCommit { seq, text } => VoiceUiFrame::SegmentCommitted {
                seq: *seq,
                text: text.clone(),
            },
            VoiceEvent::Final(text) => VoiceUiFrame::Finalized { text: text.clone() },
            VoiceEvent::Error(error) => VoiceUiFrame::Cancelled {
                reason: Some(error.as_str().to_string()),
            },
        }
    }
}

fn encode_text(text: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(text.len() * 2);
    for byte in text.as_bytes() {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0F) as usize] as char);
    }
    out
}

fn decode_text(hex: &str) -> Option<String> {
    if hex.len() % 2 != 0 {
        return None;
    }
    let bytes = hex.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    let mut index = 0;
    while index < bytes.len() {
        let high = (bytes[index] as char).to_digit(16)?;
        let low = (bytes[index + 1] as char).to_digit(16)?;
        out.push(((high << 4) | low) as u8);
        index += 2;
    }
    String::from_utf8(out).ok()
}

pub fn encode_command(command: &Command) -> String {
    match command {
        Command::Start(options) => format!(
            "START {} {}",
            if options.chinese { 1 } else { 0 },
            options.script_mode.as_str()
        ),
        Command::Stop => "STOP".to_string(),
        Command::Cancel => "CANCEL".to_string(),
        Command::Focus(focused) => format!("FOCUS {}", if *focused { 1 } else { 0 }),
        Command::Ping => "PING".to_string(),
    }
}

pub fn decode_command(line: &str) -> Option<Command> {
    let mut parts = line.split_whitespace();
    match parts.next()? {
        "START" => {
            let chinese = match parts.next()? {
                "1" => true,
                "0" => false,
                _ => return None,
            };
            let script_mode = ScriptMode::parse(parts.next()?)?;
            if parts.next().is_some() {
                return None;
            }
            Some(Command::Start(StartOptions {
                chinese,
                script_mode,
            }))
        }
        "STOP" => Some(Command::Stop),
        "CANCEL" => Some(Command::Cancel),
        "FOCUS" => match parts.next()? {
            "1" => Some(Command::Focus(true)),
            "0" => Some(Command::Focus(false)),
            _ => None,
        },
        "PING" => Some(Command::Ping),
        _ => None,
    }
}

pub fn encode_event(event: &VoiceEvent) -> String {
    match event {
        VoiceEvent::State(state) => format!("STATE {}", state.as_str()),
        VoiceEvent::Level(level) => format!("LEVEL {}", level.min(&1000)),
        VoiceEvent::Partial { segment_id, text } => {
            format!("PARTIAL {} {}", segment_id, encode_text(text))
        }
        VoiceEvent::SegmentCommit { seq, text } => {
            format!("SEGMENT {} {}", seq, encode_text(text))
        }
        VoiceEvent::Final(text) => format!("FINAL {}", encode_text(text)),
        VoiceEvent::Error(error) => format!("ERROR {}", error.as_str()),
    }
}

pub fn decode_event(line: &str) -> Option<VoiceEvent> {
    let mut parts = line.splitn(2, ' ');
    match parts.next()? {
        "STATE" => VoiceState::parse(parts.next()?.trim()).map(VoiceEvent::State),
        "LEVEL" => parts
            .next()?
            .trim()
            .parse::<u32>()
            .ok()
            .map(|level| VoiceEvent::Level(level.min(1000))),
        "PARTIAL" => {
            let payload = parts.next().unwrap_or("").trim();
            let (segment_id, encoded) = match payload.split_once(' ') {
                Some((id, rest)) => match id.trim().parse::<u64>() {
                    Ok(id) => (id, rest.trim()),
                    Err(_) => (0, payload),
                },
                None => (0, payload),
            };
            decode_text(encoded).map(|text| VoiceEvent::Partial { segment_id, text })
        }
        "SEGMENT" => {
            let payload = parts.next().unwrap_or("").trim();
            let (seq, encoded) = payload.split_once(' ')?;
            let seq = seq.trim().parse::<u64>().ok()?;
            decode_text(encoded.trim()).map(|text| VoiceEvent::SegmentCommit { seq, text })
        }
        "FINAL" => decode_text(parts.next().unwrap_or("").trim()).map(VoiceEvent::Final),
        "ERROR" => VoiceError::parse(parts.next()?.trim()).map(VoiceEvent::Error),
        "PONG" => Some(VoiceEvent::State(VoiceState::Idle)),
        _ => None,
    }
}

/// Incremental byte-to-line decoder used on both sides of the pipe.
#[derive(Default)]
pub struct LineDecoder {
    pending: Vec<u8>,
}

impl LineDecoder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, bytes: &[u8]) -> Vec<String> {
        self.pending.extend_from_slice(bytes);
        let mut lines = Vec::new();
        loop {
            let Some(position) = self.pending.iter().position(|&b| b == b'\n') else {
                break;
            };
            let mut line: Vec<u8> = self.pending.drain(..=position).collect();
            line.pop();
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            if let Ok(text) = String::from_utf8(line) {
                lines.push(text);
            }
        }
        lines
    }
}

fn wide_nul(text: &str) -> Vec<u16> {
    let mut units: Vec<u16> = text.encode_utf16().collect();
    units.push(0);
    units
}

fn sleep_ms(ms: u64) {
    unsafe { Sleep(ms.min(u32::MAX as u64) as u32) }
}

#[derive(Debug, PartialEq, Eq)]
pub enum PollResult {
    Events(Vec<VoiceEvent>),
    Empty,
    Closed,
}

/// Client side of the named pipe.
pub struct PipeStream {
    handle: HANDLE,
    decoder: LineDecoder,
}

unsafe impl Send for PipeStream {}

impl PipeStream {
    /// Connects to the voice host, retrying while the pipe is busy or not yet
    /// created until `timeout_ms` elapses.
    pub fn connect(pipe_name: &str, timeout_ms: u64) -> Option<Self> {
        let name = wide_nul(pipe_name);
        let deadline = Instant::now() + Duration::from_millis(timeout_ms);
        loop {
            let handle = unsafe {
                CreateFileW(
                    name.as_ptr(),
                    GENERIC_READ | GENERIC_WRITE,
                    0,
                    ptr::null(),
                    OPEN_EXISTING,
                    0,
                    ptr::null_mut(),
                )
            };
            if handle != INVALID_HANDLE_VALUE && !handle.is_null() {
                return Some(Self {
                    handle,
                    decoder: LineDecoder::new(),
                });
            }
            let error = unsafe { GetLastError() };
            let now = Instant::now();
            if now >= deadline {
                return None;
            }
            let remaining = deadline.duration_since(now).as_millis().max(1) as u32;
            if error == ERROR_PIPE_BUSY {
                unsafe { WaitNamedPipeW(name.as_ptr(), remaining) };
            } else {
                sleep_ms(10.min((remaining as u64).max(10)));
            }
        }
    }

    pub fn write_line(&self, line: &str) -> bool {
        let mut bytes = Vec::with_capacity(line.len() + 1);
        bytes.extend_from_slice(line.as_bytes());
        bytes.push(b'\n');
        let mut offset = 0usize;
        while offset < bytes.len() {
            let mut written: u32 = 0;
            let ok = unsafe {
                WriteFile(
                    self.handle,
                    bytes[offset..].as_ptr(),
                    (bytes.len() - offset) as u32,
                    &mut written,
                    ptr::null_mut(),
                )
            };
            if ok == 0 || written == 0 {
                return false;
            }
            offset += written as usize;
        }
        true
    }

    pub fn send_command(&self, command: &Command) -> bool {
        self.write_line(&encode_command(command))
    }

    /// Polls without blocking. Event connections call this on a short timer.
    pub fn poll_events(&mut self) -> PollResult {
        let mut available: u32 = 0;
        let ok = unsafe {
            PeekNamedPipe(
                self.handle,
                ptr::null_mut(),
                0,
                ptr::null_mut(),
                &mut available,
                ptr::null_mut(),
            )
        };
        if ok == 0 {
            return PollResult::Closed;
        }
        if available == 0 {
            return PollResult::Empty;
        }
        let mut buffer = [0u8; 2048];
        let mut events = Vec::new();
        let mut remaining = available;
        while remaining > 0 {
            let want = remaining.min(buffer.len() as u32);
            let mut read: u32 = 0;
            let ok = unsafe {
                ReadFile(
                    self.handle,
                    buffer.as_mut_ptr(),
                    want,
                    &mut read,
                    ptr::null_mut(),
                )
            };
            if ok == 0 {
                let error = unsafe { GetLastError() };
                if read == 0 && error != ERROR_NO_DATA {
                    return PollResult::Closed;
                }
                break;
            }
            if read == 0 {
                return PollResult::Closed;
            }
            for line in self.decoder.push(&buffer[..read as usize]) {
                if let Some(event) = decode_event(&line) {
                    events.push(event);
                }
            }
            remaining = remaining.saturating_sub(read);
            if (read as usize) < (want as usize) {
                break;
            }
        }
        if events.is_empty() {
            PollResult::Empty
        } else {
            PollResult::Events(events)
        }
    }
}

impl Drop for PipeStream {
    fn drop(&mut self) {
        if !self.handle.is_null() && self.handle != INVALID_HANDLE_VALUE {
            unsafe { CloseHandle(self.handle) };
        }
    }
}

/// Convenience helper for one-shot command connections.
pub fn send_command(pipe_name: &str, command: &Command, timeout_ms: u64) -> bool {
    let Some(stream) = PipeStream::connect(pipe_name, timeout_ms) else {
        return false;
    };
    let sent = stream.send_command(command);
    // Dropping the stream closes the client end; the server still drains the
    // buffered command line before observing the disconnect.
    sent
}

/// One accepted pipe client. `stale` lets a broadcast that observes a
/// saturated/broken client ask its reader thread to close the handle without
/// racing the handle lifetime between threads.
struct ClientEntry {
    handle: usize,
    stale: Arc<AtomicBool>,
}

/// Multi-client named-pipe server. Each accepted connection can both send
/// commands and receive broadcast voice events.
pub struct PipeServer {
    pipe_name: String,
    stop: Arc<AtomicBool>,
    clients: Arc<Mutex<HashMap<u64, ClientEntry>>>,
    threads: Arc<Mutex<Vec<thread::JoinHandle<()>>>>,
    accept_thread: Option<thread::JoinHandle<()>>,
    next_client_id: Arc<Mutex<u64>>,
}

/// Whether an event must not be silently dropped for a slow client.
/// `Level` and `Partial` are ephemeral previews; committing/terminating frames
/// need a short bounded grace period before a stuck client is evicted.
fn is_critical_event(event: &VoiceEvent) -> bool {
    matches!(
        event,
        VoiceEvent::State(_)
            | VoiceEvent::SegmentCommit { .. }
            | VoiceEvent::Final(_)
            | VoiceEvent::Error(_)
    )
}

/// Best-effort non-blocking write of one encoded frame to a client handle.
/// Returns `Ok(())` on success, `Err(ERROR_NO_DATA)` when the client's pipe
/// buffer is full, or `Err(other)` when the pipe is broken.
unsafe fn write_frame(handle: HANDLE, bytes: &[u8]) -> Result<(), u32> {
    let mut written: u32 = 0;
    let ok = WriteFile(
        handle,
        bytes.as_ptr(),
        bytes.len() as u32,
        &mut written,
        ptr::null_mut(),
    );
    if ok != 0 {
        return if written == bytes.len() as u32 {
            Ok(())
        } else {
            Err(ERROR_NO_DATA)
        };
    }
    Err(GetLastError())
}

/// Per-client lifecycle event from the pipe server. The tray uses client ids
/// to track which focused TSF instance owns input while ignoring stale focus
/// flags from background clients or crashed host processes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PipeEvent {
    Connected(u64),
    Command(u64, Command),
    Disconnected(u64),
}

impl PipeServer {
    pub fn start<F>(pipe_name: &str, handler: F) -> io::Result<Self>
    where
        F: Fn(Command) + Send + Sync + 'static,
    {
        Self::start_with_events(pipe_name, move |event| {
            if let PipeEvent::Command(_, command) = event {
                handler(command);
            }
        })
    }

    pub fn start_with_events<F>(pipe_name: &str, handler: F) -> io::Result<Self>
    where
        F: Fn(PipeEvent) + Send + Sync + 'static,
    {
        let stop = Arc::new(AtomicBool::new(false));
        let clients = Arc::new(Mutex::new(HashMap::new()));
        let threads = Arc::new(Mutex::new(Vec::new()));
        let next_client_id = Arc::new(Mutex::new(1u64));
        let handler = Arc::new(handler);
        let pipe_name_owned = pipe_name.to_string();
        let accept_pipe_name = pipe_name_owned.clone();
        let accept_stop = stop.clone();
        let accept_clients = clients.clone();
        let accept_threads = threads.clone();
        let accept_ids = next_client_id.clone();
        let accept_thread = thread::Builder::new()
            .name("conime-voice-pipe-accept".to_string())
            .spawn(move || {
                let name = wide_nul(&accept_pipe_name);
                // Build the SD once per accept thread; ConvertString... returns
                // an allocated descriptor that must outlive all CreateNamedPipeW
                // calls and is released by PipeSecurity::drop.
                let security = PipeSecurity::new();
                let security_ptr = security
                    .as_ref()
                    .map(PipeSecurity::as_ptr)
                    .unwrap_or(ptr::null());
                while !accept_stop.load(Ordering::SeqCst) {
                    let handle = unsafe {
                        CreateNamedPipeW(
                            name.as_ptr(),
                            PIPE_ACCESS_DUPLEX,
                            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
                            PIPE_UNLIMITED_INSTANCES,
                            8192,
                            8192,
                            0,
                            security_ptr,
                        )
                    };
                    if handle == INVALID_HANDLE_VALUE || handle.is_null() {
                        sleep_ms(50);
                        continue;
                    }
                    let connected = unsafe { ConnectNamedPipe(handle, ptr::null_mut()) };
                    let error = unsafe { GetLastError() };
                    if accept_stop.load(Ordering::SeqCst) {
                        unsafe { CloseHandle(handle) };
                        break;
                    }
                    if connected == 0 && error != ERROR_PIPE_CONNECTED {
                        unsafe { CloseHandle(handle) };
                        continue;
                    }
                    let id = {
                        let mut ids = accept_ids.lock().unwrap_or_else(|e| e.into_inner());
                        let id = *ids;
                        *ids = id.wrapping_add(1);
                        id
                    };
                    // Broadcasts must never wait on a stalled host: switch this
                    // server handle to non-blocking writes so a full client pipe
                    // buffer fails fast instead of freezing the voice daemon.
                    let mut mode = PIPE_NOWAIT;
                    unsafe {
                        SetNamedPipeHandleState(
                            handle,
                            &mut mode,
                            ptr::null_mut(),
                            ptr::null_mut(),
                        );
                    }
                    let raw_handle = handle as usize;
                    let stale = Arc::new(AtomicBool::new(false));
                    if let Ok(mut map) = accept_clients.lock() {
                        map.insert(
                            id,
                            ClientEntry {
                                handle: raw_handle,
                                stale: stale.clone(),
                            },
                        );
                    }
                    let handler = handler.clone();
                    let stop = accept_stop.clone();
                    let clients = accept_clients.clone();
                    if let Ok(join) = thread::Builder::new()
                        .name("conime-voice-pipe-client".to_string())
                        .spawn(move || {
                            let handle = raw_handle as HANDLE;
                            handler(PipeEvent::Connected(id));
                            let mut decoder = LineDecoder::new();
                            let mut buffer = [0u8; 2048];
                            while !stop.load(Ordering::SeqCst)
                                && !stale.load(Ordering::SeqCst)
                            {
                                let mut available: u32 = 0;
                                let ok = unsafe {
                                    PeekNamedPipe(
                                        handle,
                                        ptr::null_mut(),
                                        0,
                                        ptr::null_mut(),
                                        &mut available,
                                        ptr::null_mut(),
                                    )
                                };
                                if ok == 0 {
                                    break;
                                }
                                if available == 0 {
                                    sleep_ms(5);
                                    continue;
                                }
                                let want = available.min(buffer.len() as u32);
                                let mut read: u32 = 0;
                                let ok = unsafe {
                                    ReadFile(
                                        handle,
                                        buffer.as_mut_ptr(),
                                        want,
                                        &mut read,
                                        ptr::null_mut(),
                                    )
                                };
                                if ok == 0 || read == 0 {
                                    break;
                                }
                                for line in decoder.push(&buffer[..read as usize]) {
                                    if let Some(command) = decode_command(&line) {
                                        handler(PipeEvent::Command(id, command));
                                    }
                                }
                            }
                            handler(PipeEvent::Disconnected(id));
                            if let Ok(mut map) = clients.lock() {
                                map.remove(&id);
                            }
                            unsafe { CloseHandle(handle) };
                        })
                    {
                        if let Ok(mut list) = accept_threads.lock() {
                            list.push(join);
                        }
                    }
                }
            })?;

        Ok(Self {
            pipe_name: pipe_name_owned,
            stop,
            clients,
            threads,
            accept_thread: Some(accept_thread),
            next_client_id,
        })
    }

    /// Deliver one event to all connected clients without ever blocking the
    /// caller on a stalled host. A client whose pipe buffer fills up loses
    /// ephemeral `Level`/`Partial` frames; critical frames get a short bounded
    /// grace period, after which the unread client is evicted so its reader
    /// thread can close the handle and the IME can reconnect.
    pub fn broadcast(&self, event: &VoiceEvent) {
        let mut line = encode_event(event);
        line.push('\n');
        let bytes = line.as_bytes();
        let critical = is_critical_event(event);
        let snapshot: Vec<(u64, usize, Arc<AtomicBool>)> = {
            let Ok(clients) = self.clients.lock() else {
                return;
            };
            clients
                .iter()
                .map(|(&id, entry)| (id, entry.handle, entry.stale.clone()))
                .collect()
        };

        let mut evict = Vec::new();
        for (id, raw, stale) in snapshot {
            let handle = raw as HANDLE;
            let mut result = unsafe { write_frame(handle, bytes) };
            // Only critical frames wait briefly for a busy client; the bound
            // keeps the voice daemon responsive even with hung host processes.
            if result == Err(ERROR_NO_DATA) && critical {
                let deadline = Instant::now() + Duration::from_millis(20);
                while result == Err(ERROR_NO_DATA) && Instant::now() < deadline {
                    sleep_ms(2);
                    result = unsafe { write_frame(handle, bytes) };
                }
            }
            match result {
                Ok(()) => {}
                Err(ERROR_NO_DATA) => {
                    if critical {
                        stale.store(true, Ordering::SeqCst);
                        evict.push(id);
                    }
                }
                Err(_) => {
                    stale.store(true, Ordering::SeqCst);
                    evict.push(id);
                }
            }
        }
        if !evict.is_empty() {
            if let Ok(mut clients) = self.clients.lock() {
                for id in evict {
                    if let Some(entry) = clients.remove(&id) {
                        entry.stale.store(true, Ordering::SeqCst);
                    }
                }
            }
        }
    }

    pub fn client_count(&self) -> usize {
        self.clients
            .lock()
            .map(|clients| clients.len())
            .unwrap_or(0)
    }
}

impl Drop for PipeServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Wake the blocking ConnectNamedPipe call with a throwaway client.
        let _ = PipeStream::connect(&self.pipe_name, 100);
        if let Some(join) = self.accept_thread.take() {
            let _ = join.join();
        }
        if let Ok(mut list) = self.threads.lock() {
            for join in list.drain(..) {
                let _ = join.join();
            }
        }
        let _ = &self.next_client_id;
    }
}

// Keep the unused import references explicit for older windows-sys builds.
#[allow(dead_code)]
fn _error_names() -> u32 {
    ERROR_BROKEN_PIPE | ERROR_FILE_NOT_FOUND
}

/// Security descriptor for the voice pipe.
///
/// Packaged/sandboxed hosts (such as Windows 11 Notepad running inside an
/// AppContainer) only receive access when their token SIDs — including
/// ALL APPLICATION PACKAGES (S-1-15-2-1) — are granted. Keep SYSTEM,
/// Administrators and Everyone as before while explicitly allowing the
/// AppContainer SID so those sandboxes do not hit ACCESS_DENIED.
struct PipeSecurity {
    descriptor: PSECURITY_DESCRIPTOR,
    attributes: SECURITY_ATTRIBUTES,
}

impl PipeSecurity {
    fn new() -> Option<Self> {
        // Keep the pipe private to the current user while also granting the
        // ALL APPLICATION PACKAGES group (S-1-15-2-1) used by AppContainer /
        // packaged hosts such as Windows 11 Notepad.
        let mut sddl = String::from("D:P(A;;GA;;;SY)(A;;GA;;;BA)");
        match current_user_sid_string() {
            Some(user_sid) => {
                sddl.push_str("(A;;GA;;;");
                sddl.push_str(&user_sid);
                sddl.push(')');
            }
            None => sddl.push_str("(A;;GA;;;WD)"),
        }
        sddl.push_str("(A;;GA;;;S-1-15-2-1)");
        let sddl = wide_nul(&sddl);
        let mut descriptor: PSECURITY_DESCRIPTOR = ptr::null_mut();
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                ptr::null_mut(),
            )
        };
        if ok == 0 || descriptor.is_null() {
            return None;
        }
        let attributes = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor,
            bInheritHandle: 0,
        };
        Some(Self {
            descriptor,
            attributes,
        })
    }

    fn as_ptr(&self) -> *const SECURITY_ATTRIBUTES {
        &self.attributes
    }
}

impl Drop for PipeSecurity {
    fn drop(&mut self) {
        if !self.descriptor.is_null() {
            unsafe {
                LocalFree(self.descriptor as *mut std::ffi::c_void);
            }
        }
    }
}

fn current_user_sid_string() -> Option<String> {
    let mut token: HANDLE = ptr::null_mut();
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return None;
    }
    let mut needed: u32 = 0;
    unsafe {
        GetTokenInformation(token, TokenUser, ptr::null_mut(), 0, &mut needed);
    }
    if needed == 0 {
        unsafe { CloseHandle(token) };
        return None;
    }
    let word_count = (needed as usize + std::mem::size_of::<usize>() - 1)
        / std::mem::size_of::<usize>();
    let mut buffer = vec![0usize; word_count];
    let ok = unsafe {
        GetTokenInformation(
            token,
            TokenUser,
            buffer.as_mut_ptr() as *mut std::ffi::c_void,
            (buffer.len() * std::mem::size_of::<usize>()) as u32,
            &mut needed,
        )
    };
    unsafe { CloseHandle(token) };
    if ok == 0 {
        return None;
    }
    let user = unsafe { &*(buffer.as_ptr() as *const TOKEN_USER) };
    let mut sid_string: *mut u16 = ptr::null_mut();
    if unsafe { ConvertSidToStringSidW(user.User.Sid, &mut sid_string) } == 0
        || sid_string.is_null()
    {
        return None;
    }
    let mut len = 0usize;
    unsafe {
        while *sid_string.add(len) != 0 {
            len += 1;
        }
    }
    let text = unsafe { String::from_utf16_lossy(std::slice::from_raw_parts(sid_string, len)) };
    unsafe { LocalFree(sid_string as *mut std::ffi::c_void) };
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_round_trip() {
        for command in [
            Command::Start(StartOptions::default()),
            Command::Start(StartOptions {
                chinese: false,
                script_mode: ScriptMode::SimplifiedDisplayTraditionalOutput,
            }),
            Command::Stop,
            Command::Cancel,
            Command::Focus(true),
            Command::Focus(false),
            Command::Ping,
        ] {
            let line = encode_command(&command);
            assert_eq!(decode_command(&line), Some(command));
        }
        assert_eq!(decode_command("START 1 bogus"), None);
        assert_eq!(decode_command("nope"), None);
    }

    #[test]
    fn event_round_trip_preserves_unicode_and_spaces() {
        for event in [
            VoiceEvent::State(VoiceState::Initializing),
            VoiceEvent::State(VoiceState::Listening),
            VoiceEvent::State(VoiceState::Recognizing),
            VoiceEvent::State(VoiceState::Idle),
            VoiceEvent::Level(1000),
            VoiceEvent::Partial {
                segment_id: 2,
                text: "你好 hello，世界！".to_string(),
            },
            VoiceEvent::SegmentCommit {
                seq: 3,
                text: "第一段。".to_string(),
            },
            VoiceEvent::Final("这是 final text.".to_string()),
            VoiceEvent::Error(VoiceError::NoMatch),
        ] {
            let line = encode_event(&event);
            assert_eq!(decode_event(&line), Some(event));
        }
        assert_eq!(decode_event("LEVEL 9999"), Some(VoiceEvent::Level(1000)));
        assert_eq!(decode_event("ERROR unknown"), None);
        // Legacy PARTIAL frames without segment_id remain readable.
        assert_eq!(
            decode_event("PARTIAL 6162"),
            Some(VoiceEvent::Partial {
                segment_id: 0,
                text: "ab".to_string()
            })
        );
        assert_eq!(decode_event("SEGMENT bad 6162"), None);
    }

    #[test]
    fn ui_frames_project_wire_events_without_ui_commands() {
        assert_eq!(
            VoiceUiFrame::from_event(&VoiceEvent::State(VoiceState::Initializing)),
            VoiceUiFrame::Initializing
        );
        assert_eq!(
            VoiceUiFrame::from_event(&VoiceEvent::State(VoiceState::Listening)),
            VoiceUiFrame::Listening { rms_level: 0.0 }
        );
        assert_eq!(
            VoiceUiFrame::from_event(&VoiceEvent::Level(500)),
            VoiceUiFrame::Listening { rms_level: 0.5 }
        );
        assert_eq!(
            VoiceUiFrame::from_event(&VoiceEvent::State(VoiceState::Recognizing)),
            VoiceUiFrame::Recognizing
        );
        assert_eq!(
            VoiceUiFrame::from_event(&VoiceEvent::Partial {
                segment_id: 1,
                text: "preview".to_string()
            }),
            VoiceUiFrame::StreamingPreview {
                text: "preview".to_string()
            }
        );
        assert_eq!(
            VoiceUiFrame::from_event(&VoiceEvent::SegmentCommit {
                seq: 2,
                text: "committed".to_string()
            }),
            VoiceUiFrame::SegmentCommitted {
                seq: 2,
                text: "committed".to_string()
            }
        );
        assert_eq!(
            VoiceUiFrame::from_event(&VoiceEvent::Final("final".to_string())),
            VoiceUiFrame::Finalized {
                text: "final".to_string()
            }
        );
        assert_eq!(
            VoiceUiFrame::from_event(&VoiceEvent::Error(VoiceError::NoMatch)),
            VoiceUiFrame::Cancelled {
                reason: Some("nomatch".to_string())
            }
        );
        assert_eq!(
            VoiceUiFrame::from_event(&VoiceEvent::State(VoiceState::Idle)),
            VoiceUiFrame::Cancelled { reason: None }
        );
    }

    #[test]
    fn line_decoder_handles_fragmentation() {
        let mut decoder = LineDecoder::new();
        assert!(decoder.push(b"STATE lis").is_empty());
        assert_eq!(decoder.push(b"tening\r\nPART"), vec!["STATE listening"]);
        assert_eq!(decoder.push(b"IAL 61\n"), vec!["PARTIAL 61"]);
    }

    #[test]
    fn pipe_round_trip_commands_and_broadcast() {
        let name = format!(r"\\.\pipe\conime_voice_protocol_test_{}", std::process::id());
        let received = Arc::new(Mutex::new(Vec::new()));
        let received_clone = received.clone();
        let server = PipeServer::start(&name, move |command| {
            received_clone.lock().unwrap().push(command);
        })
        .expect("start pipe server");

        let mut listener = PipeStream::connect(&name, 1500).expect("connect listener");
        assert!(send_command(
            &name,
            &Command::Start(StartOptions::default()),
            1500
        ));

        // The command connection may close immediately after writing.
        let deadline = Instant::now() + Duration::from_secs(3);
        while received.lock().unwrap().is_empty() && Instant::now() < deadline {
            sleep_ms(10);
        }
        assert_eq!(
            received.lock().unwrap().as_slice(),
            &[Command::Start(StartOptions::default())]
        );

        // Wait until the listener connection is registered, then broadcast.
        let deadline = Instant::now() + Duration::from_secs(3);
        while server.client_count() == 0 && Instant::now() < deadline {
            sleep_ms(5);
        }
        server.broadcast(&VoiceEvent::Partial {
            segment_id: 0,
            text: "你好".to_string(),
        });
        server.broadcast(&VoiceEvent::Final("你好 world".to_string()));

        let mut events = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(3);
        while events.len() < 2 && Instant::now() < deadline {
            if let PollResult::Events(batch) = listener.poll_events() {
                events.extend(batch);
            } else {
                sleep_ms(5);
            }
        }
        assert_eq!(
            events,
            vec![
                VoiceEvent::Partial {
                    segment_id: 0,
                    text: "你好".to_string()
                },
                VoiceEvent::Final("你好 world".to_string())
            ]
        );

        assert!(send_command(&name, &Command::Stop, 1500));
        let deadline = Instant::now() + Duration::from_secs(3);
        while received.lock().unwrap().len() < 2 && Instant::now() < deadline {
            sleep_ms(10);
        }
        assert_eq!(received.lock().unwrap()[1], Command::Stop);
        drop(listener);
    }

    #[test]
    fn stalled_client_does_not_block_broadcast_and_is_evicted() {
        let name = format!(r"\\.\pipe\conime_voice_stall_test_{}", std::process::id());
        let server = PipeServer::start(&name, |_| {}).expect("start pipe server");
        let mut healthy = PipeStream::connect(&name, 1500).expect("connect healthy listener");
        // Deliberately never read from `stalled`: its 8 KB pipe buffer will
        // saturate while the server keeps broadcasting.
        let _stalled = PipeStream::connect(&name, 1500).expect("connect stalled listener");
        let deadline = Instant::now() + Duration::from_secs(3);
        while server.client_count() < 2 && Instant::now() < deadline {
            sleep_ms(5);
        }
        assert_eq!(server.client_count(), 2, "both listeners should register");

        let stop = Arc::new(AtomicBool::new(false));
        let stop_thread = stop.clone();
        let received = Arc::new(Mutex::new(Vec::new()));
        let received_thread = received.clone();
        let reader = thread::spawn(move || {
            while !stop_thread.load(Ordering::SeqCst) {
                if let PollResult::Events(batch) = healthy.poll_events() {
                    received_thread.lock().unwrap().extend(batch);
                } else {
                    sleep_ms(2);
                }
            }
        });

        let filler = "字".repeat(200);
        for _ in 0..64 {
            server.broadcast(&VoiceEvent::Partial {
                segment_id: 0,
                text: filler.clone(),
            });
        }

        let started = Instant::now();
        for seq in 0..12 {
            server.broadcast(&VoiceEvent::SegmentCommit {
                seq,
                text: filler.clone(),
            });
        }
        assert!(
            started.elapsed() < Duration::from_millis(500),
            "broadcast must not block on a saturated client: {:?}",
            started.elapsed()
        );

        let deadline = Instant::now() + Duration::from_secs(3);
        while server.client_count() != 1 && Instant::now() < deadline {
            sleep_ms(5);
        }
        assert_eq!(server.client_count(), 1, "stalled client must be evicted");

        server.broadcast(&VoiceEvent::Final("最终文本".to_string()));
        let deadline = Instant::now() + Duration::from_secs(3);
        while !received
            .lock()
            .unwrap()
            .iter()
            .any(|event| matches!(event, VoiceEvent::Final(_)))
            && Instant::now() < deadline
        {
            sleep_ms(5);
        }
        assert!(
            received
                .lock()
                .unwrap()
                .iter()
                .any(|event| matches!(event, VoiceEvent::Final(text) if text == "最终文本")),
            "healthy listener must keep receiving critical frames"
        );
        stop.store(true, Ordering::SeqCst);
        reader.join().expect("healthy reader thread");
    }
}
