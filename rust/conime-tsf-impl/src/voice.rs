//! Background named-pipe client that links the TSF service to the voice
//! engine hosted in `conime-tray`.
//!
//! All model and microphone work lives in the tray process. The injected TSF
//! DLL only forwards commands and receives queued voice events, waking the
//! candidate-window message loop through `CANDIDATE_STREAM_MESSAGE`.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use conime_ui::CANDIDATE_STREAM_MESSAGE;
use conime_voice_protocol::{
    Command, PipeStream, PollResult, VoiceError, VoiceEvent, DEFAULT_PIPE_NAME,
};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW;

enum TransportMsg {
    Send(Command),
    Shutdown,
}

struct EventQueue {
    hwnd: usize,
    events: Mutex<VecDeque<VoiceEvent>>,
}

impl EventQueue {
    fn push(&self, event: VoiceEvent) {
        if let Ok(mut queue) = self.events.lock() {
            queue.push_back(event);
            while queue.len() > 256 {
                queue.pop_front();
            }
        }
        unsafe {
            PostMessageW(self.hwnd as HWND, CANDIDATE_STREAM_MESSAGE, 0, 0);
        }
    }

    fn drain(&self) -> Vec<VoiceEvent> {
        match self.events.lock() {
            Ok(mut queue) => queue.drain(..).collect(),
            Err(poisoned) => poisoned.into_inner().drain(..).collect(),
        }
    }
}

pub struct VoiceClient {
    sender: Option<Sender<TransportMsg>>,
    queue: Arc<EventQueue>,
    focus: Arc<AtomicBool>,
    english: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl VoiceClient {
    pub fn start(hwnd: HWND) -> Option<Self> {
        if hwnd.is_null() {
            return None;
        }
        let (tx, rx) = mpsc::channel::<TransportMsg>();
        let queue = Arc::new(EventQueue {
            hwnd: hwnd as usize,
            events: Mutex::new(VecDeque::new()),
        });
        let focus = Arc::new(AtomicBool::new(false));
        let english = Arc::new(AtomicBool::new(false));
        let queue_thread = queue.clone();
        let focus_thread = focus.clone();
        let english_thread = english.clone();
        let join = thread::Builder::new()
            .name("conime-voice-ipc".to_string())
            .spawn(move || run_transport(rx, queue_thread, focus_thread, english_thread))
            .ok()?;
        Some(Self {
            sender: Some(tx),
            queue,
            focus,
            english,
            join: Some(join),
        })
    }

    pub fn send(&self, command: Command) {
        if let Some(sender) = &self.sender {
            let _ = sender.send(TransportMsg::Send(command));
        }
    }

    pub fn set_focus(&self, focused: bool) {
        self.focus.store(focused, Ordering::Relaxed);
    }

    pub fn set_english(&self, english: bool) {
        self.english.store(english, Ordering::Relaxed);
    }

    pub fn drain_events(&self) -> Vec<VoiceEvent> {
        self.queue.drain()
    }

    pub fn shutdown(&mut self) {
        self.focus.store(false, Ordering::Relaxed);
        if let Some(sender) = self.sender.take() {
            let _ = sender.send(TransportMsg::Shutdown);
        }
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

impl Drop for VoiceClient {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn run_transport(
    rx: mpsc::Receiver<TransportMsg>,
    queue: Arc<EventQueue>,
    focus: Arc<AtomicBool>,
    english: Arc<AtomicBool>,
) {
    let mut stream: Option<PipeStream> = None;
    let mut last_focus_sent: Option<bool> = None;
    let mut last_english_sent: Option<bool> = None;
    let mut pending: VecDeque<(Instant, Command)> = VecDeque::new();

    'outer: loop {
        if stream.is_none() {
            if let Some(connected) = PipeStream::connect(DEFAULT_PIPE_NAME, 40) {
                stream = Some(connected);
                last_focus_sent = None;
                last_english_sent = None;
            }
        }

        let wait = if stream.is_some() {
            Duration::from_millis(8)
        } else {
            Duration::from_millis(12)
        };
        let mut incoming: Vec<TransportMsg> = Vec::new();
        match rx.recv_timeout(wait) {
            Ok(message) => incoming.push(message),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        while let Ok(message) = rx.try_recv() {
            incoming.push(message);
        }

        for message in incoming {
            match message {
                TransportMsg::Shutdown => {
                    if let Some(active) = stream.as_mut() {
                        let _ = active.send_command(&Command::Cancel);
                        let _ = active.send_command(&Command::Focus(false));
                    }
                    break 'outer;
                }
                TransportMsg::Send(command) => {
                    if let Some(active) = stream.as_mut() {
                        let critical = matches!(command, Command::Start(_) | Command::Stop);
                        if !active.send_command(&command) {
                            stream = None;
                            last_focus_sent = None;
                            last_english_sent = None;
                            if critical {
                                queue.push(VoiceEvent::Error(VoiceError::Internal));
                            }
                        }
                    } else {
                        let now = Instant::now();
                        pending.push_back((now, command));
                        while pending.len() > 16 {
                            pending.pop_front();
                        }
                    }
                }
            }
        }

        if let Some(active) = stream.as_mut() {
            // Keep the tray pre-roll state in sync with the IME focus.
            let focused = focus.load(Ordering::Relaxed);
            let focus_changed = last_focus_sent != Some(focused);
            if focus_changed && focused {
                // Another TSF client may have changed the shared mode since
                // this client last had focus; resend our mode on activation.
                last_english_sent = None;
            }
            if focus_changed {
                if active.send_command(&Command::Focus(focused)) {
                    last_focus_sent = Some(focused);
                } else {
                    stream = None;
                    last_focus_sent = None;
                    last_english_sent = None;
                }
            }
        }

        if let Some(active) = stream.as_mut() {
            // Keep the tray voice-hotkey hook aligned with the active mode.
            let english_input = english.load(Ordering::Relaxed);
            if last_english_sent != Some(english_input) {
                if active.send_command(&Command::English(english_input)) {
                    last_english_sent = Some(english_input);
                } else {
                    stream = None;
                    last_focus_sent = None;
                    last_english_sent = None;
                }
            }
        }

        if let Some(active) = stream.as_mut() {
            let now = Instant::now();
            while let Some((queued_at, command)) = pending.pop_front() {
                if now.duration_since(queued_at) > Duration::from_millis(450) {
                    if matches!(command, Command::Start(_) | Command::Stop) {
                        queue.push(VoiceEvent::Error(VoiceError::Internal));
                    }
                    continue;
                }
                let critical = matches!(command, Command::Start(_) | Command::Stop);
                if !active.send_command(&command) {
                    stream = None;
                    last_focus_sent = None;
                    last_english_sent = None;
                    if critical {
                        queue.push(VoiceEvent::Error(VoiceError::Internal));
                    }
                    break;
                }
            }
        } else {
            let now = Instant::now();
            while matches!(pending.front(), Some((queued_at, _)) if now.duration_since(*queued_at) > Duration::from_millis(450))
            {
                if let Some((_, command)) = pending.pop_front() {
                    if matches!(command, Command::Start(_) | Command::Stop) {
                        queue.push(VoiceEvent::Error(VoiceError::Internal));
                    }
                }
            }
        }

        if let Some(active) = stream.as_mut() {
            match active.poll_events() {
                PollResult::Events(events) => {
                    for event in events {
                        queue.push(event);
                    }
                }
                PollResult::Empty => {}
                PollResult::Closed => {
                    stream = None;
                    last_focus_sent = None;
                    last_english_sent = None;
                }
            }
        }
    }
}
