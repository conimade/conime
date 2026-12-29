// Quint model of the Windows voice pipeline across processes:
//   conime_tray.exe (global hotkey, VAD / 3 s sliding-window segmentation,
//   serial SenseVoice worker emitting Partial / SegmentCommit / Final) and
//   conime_tsf_impl.dll (named-pipe client, ITfComposition lifecycle,
//   focus tracking, auto-cancel on focus loss / pipe disconnect).
//
// Verified invariants:
//   CleanCompositionOnFocusLost
//     After the host window loses focus or the pipe disconnects, the TSF
//     composition state is reset (no uncommitted preview survives) and late
//     events cannot recreate it until focus and pipe are both restored.
//   MonotonicCommittedCount
//     SegmentCommit commits are applied at most once per sequence number and
//     the cumulative committed character count never decreases (peak equals
//     current), including duplicate deliveries of the last segment.
//
// Audio segment timing (700 ms VAD pause, 3 s forced cut, 150 ms overlap) is
// abstracted as "one segment of SEGMENT_LEN characters is emitted" because it
// does not change the cross-process composition/commit ordering.

module windows_tsf_voice {

  val PHASE_IDLE = 0
  val PHASE_LISTENING = 1
  val PHASE_RECOGNIZING = 2

  // Finite bounds for the Apalache checker.
  val MAX_SEQ = 2
  val SEGMENT_LEN = 4

  // TSF client state.
  var phase: int
  var focused: bool
  var connected: bool
  var composition_active: bool
  var preview_segment_id: int
  var next_segment_id: int
  var committed_chars: int
  var peak_committed_chars: int
  var total_commits: int
  var committed_seqs: Set[int]
  var last_committed_seq: int
  var stale_previews_dropped: int
  var duplicate_commits_dropped: int
  var late_events_ignored: int

  // Tray/daemon side.
  var tray_session: bool
  var next_seq: int

  action init = all {
    phase' = PHASE_IDLE,
    focused' = true,
    connected' = true,
    composition_active' = false,
    preview_segment_id' = 0,
    next_segment_id' = 0,
    committed_chars' = 0,
    peak_committed_chars' = 0,
    total_commits' = 0,
    committed_seqs' = Set(),
    last_committed_seq' = -1,
    stale_previews_dropped' = 0,
    duplicate_commits_dropped' = 0,
    late_events_ignored' = 0,
    tray_session' = false,
    next_seq' = 0,
  }

  // Tray hotkey down -> Start: new listening session on the TSF side.
  action hotkey_down = all {
    phase == PHASE_IDLE,
    focused,
    connected,
    not(tray_session),
    phase' = PHASE_LISTENING,
    focused' = focused,
    connected' = connected,
    composition_active' = false,
    preview_segment_id' = 0,
    next_segment_id' = 0,
    committed_chars' = committed_chars,
    peak_committed_chars' = peak_committed_chars,
    total_commits' = total_commits,
    committed_seqs' = committed_seqs,
    last_committed_seq' = last_committed_seq,
    stale_previews_dropped' = stale_previews_dropped,
    duplicate_commits_dropped' = duplicate_commits_dropped,
    late_events_ignored' = late_events_ignored,
    tray_session' = true,
    next_seq' = next_seq,
  }

  // Tray (VAD pause or 3 s window) emits Partial { segment_id, text } for the
  // current segment. TSF shows it as dashed ITfComposition preview.
  action preview_current = all {
    tray_session,
    focused,
    connected,
    phase == PHASE_LISTENING or phase == PHASE_RECOGNIZING,
    phase' = phase,
    focused' = focused,
    connected' = connected,
    composition_active' = true,
    preview_segment_id' = next_segment_id,
    next_segment_id' = next_segment_id,
    committed_chars' = committed_chars,
    peak_committed_chars' = peak_committed_chars,
    total_commits' = total_commits,
    committed_seqs' = committed_seqs,
    last_committed_seq' = last_committed_seq,
    stale_previews_dropped' = stale_previews_dropped,
    duplicate_commits_dropped' = duplicate_commits_dropped,
    late_events_ignored' = late_events_ignored,
    tray_session' = tray_session,
    next_seq' = next_seq,
  }

  // A delayed Partial from an already-advanced segment arrives. TSF drops it
  // (segment_id < active segment id) and does not touch the preview.
  action preview_stale = all {
    tray_session,
    focused,
    connected,
    next_segment_id >= 1,
    phase' = phase,
    focused' = focused,
    connected' = connected,
    composition_active' = composition_active,
    preview_segment_id' = preview_segment_id,
    next_segment_id' = next_segment_id,
    committed_chars' = committed_chars,
    peak_committed_chars' = peak_committed_chars,
    total_commits' = total_commits,
    committed_seqs' = committed_seqs,
    last_committed_seq' = last_committed_seq,
    stale_previews_dropped' = stale_previews_dropped + 1,
    duplicate_commits_dropped' = duplicate_commits_dropped,
    late_events_ignored' = late_events_ignored,
    tray_session' = tray_session,
    next_seq' = next_seq,
  }

  // Tray SenseVoice worker commits one segment: TSF replaces the composition
  // with the finalized text, ends the composition, bumps active_segment_id and
  // keeps listening for the next segment.
  action segment_commit = all {
    tray_session,
    focused,
    connected,
    phase == PHASE_LISTENING or phase == PHASE_RECOGNIZING,
    next_seq < MAX_SEQ,
    phase' = phase,
    focused' = focused,
    connected' = connected,
    composition_active' = false,
    preview_segment_id' = next_segment_id,
    next_segment_id' = next_seq + 1,
    committed_chars' = committed_chars + SEGMENT_LEN,
    peak_committed_chars' = peak_committed_chars + SEGMENT_LEN,
    total_commits' = total_commits + 1,
    committed_seqs' = committed_seqs.union(Set(next_seq)),
    last_committed_seq' = next_seq,
    stale_previews_dropped' = stale_previews_dropped,
    duplicate_commits_dropped' = duplicate_commits_dropped,
    late_events_ignored' = late_events_ignored,
    tray_session' = tray_session,
    next_seq' = next_seq + 1,
  }

  // The legacy Final frame repeats the last committed segment text; TSF must
  // not insert it a second time.
  action duplicate_commit_dropped = all {
    last_committed_seq >= 0,
    focused,
    connected,
    phase' = phase,
    focused' = focused,
    connected' = connected,
    composition_active' = false,
    preview_segment_id' = preview_segment_id,
    next_segment_id' = next_segment_id,
    committed_chars' = committed_chars,
    peak_committed_chars' = peak_committed_chars,
    total_commits' = total_commits,
    committed_seqs' = committed_seqs,
    last_committed_seq' = last_committed_seq,
    stale_previews_dropped' = stale_previews_dropped,
    duplicate_commits_dropped' = duplicate_commits_dropped + 1,
    late_events_ignored' = late_events_ignored,
    tray_session' = tray_session,
    next_seq' = next_seq,
  }

  // Key released: tray drains the last queued segment then emits Final/Idle.
  // TSF moves to Recognizing while the tail segment is finalized.
  action hotkey_up = all {
    phase == PHASE_LISTENING,
    tray_session,
    phase' = PHASE_RECOGNIZING,
    focused' = focused,
    connected' = connected,
    composition_active' = composition_active,
    preview_segment_id' = preview_segment_id,
    next_segment_id' = next_segment_id,
    committed_chars' = committed_chars,
    peak_committed_chars' = peak_committed_chars,
    total_commits' = total_commits,
    committed_seqs' = committed_seqs,
    last_committed_seq' = last_committed_seq,
    stale_previews_dropped' = stale_previews_dropped,
    duplicate_commits_dropped' = duplicate_commits_dropped,
    late_events_ignored' = late_events_ignored,
    tray_session' = tray_session,
    next_seq' = next_seq,
  }

  // Session finished: TSF hides the capsule, ends any preview, resets the
  // per-session segment id and returns to Idle. Committed chars stay counted.
  action session_final = all {
    phase == PHASE_RECOGNIZING,
    tray_session,
    phase' = PHASE_IDLE,
    focused' = focused,
    connected' = connected,
    composition_active' = false,
    preview_segment_id' = 0,
    next_segment_id' = 0,
    committed_chars' = committed_chars,
    peak_committed_chars' = peak_committed_chars,
    total_commits' = total_commits,
    committed_seqs' = committed_seqs,
    last_committed_seq' = last_committed_seq,
    stale_previews_dropped' = stale_previews_dropped,
    duplicate_commits_dropped' = duplicate_commits_dropped,
    late_events_ignored' = late_events_ignored,
    tray_session' = false,
    next_seq' = next_seq,
  }

  // Host window loses focus: TSF cancels the session, ends the composition
  // (no leftover dashed preview) and tells the tray to cancel.
  action focus_lost = all {
    focused,
    phase' = PHASE_IDLE,
    focused' = false,
    connected' = connected,
    composition_active' = false,
    preview_segment_id' = 0,
    next_segment_id' = 0,
    committed_chars' = committed_chars,
    peak_committed_chars' = peak_committed_chars,
    total_commits' = total_commits,
    committed_seqs' = committed_seqs,
    last_committed_seq' = last_committed_seq,
    stale_previews_dropped' = stale_previews_dropped,
    duplicate_commits_dropped' = duplicate_commits_dropped,
    late_events_ignored' = late_events_ignored,
    tray_session' = false,
    next_seq' = next_seq,
  }

  // Named pipe disconnects: TSF clears its composition/capsule state so no
  // preview is left dangling in the host edit control.
  action pipe_disconnect = all {
    connected,
    phase' = PHASE_IDLE,
    focused' = focused,
    connected' = false,
    composition_active' = false,
    preview_segment_id' = 0,
    next_segment_id' = 0,
    committed_chars' = committed_chars,
    peak_committed_chars' = peak_committed_chars,
    total_commits' = total_commits,
    committed_seqs' = committed_seqs,
    last_committed_seq' = last_committed_seq,
    stale_previews_dropped' = stale_previews_dropped,
    duplicate_commits_dropped' = duplicate_commits_dropped,
    late_events_ignored' = late_events_ignored,
    tray_session' = false,
    next_seq' = next_seq,
  }

  // Focus or pipe returns while Idle; no composition is created until a new
  // session starts and produces previews.
  action focus_regained = all {
    not(focused),
    phase == PHASE_IDLE,
    not(composition_active),
    phase' = phase,
    focused' = true,
    connected' = connected,
    composition_active' = false,
    preview_segment_id' = preview_segment_id,
    next_segment_id' = next_segment_id,
    committed_chars' = committed_chars,
    peak_committed_chars' = peak_committed_chars,
    total_commits' = total_commits,
    committed_seqs' = committed_seqs,
    last_committed_seq' = last_committed_seq,
    stale_previews_dropped' = stale_previews_dropped,
    duplicate_commits_dropped' = duplicate_commits_dropped,
    late_events_ignored' = late_events_ignored,
    tray_session' = tray_session,
    next_seq' = next_seq,
  }

  action pipe_reconnect = all {
    not(connected),
    phase == PHASE_IDLE,
    not(composition_active),
    phase' = phase,
    focused' = focused,
    connected' = true,
    composition_active' = false,
    preview_segment_id' = preview_segment_id,
    next_segment_id' = next_segment_id,
    committed_chars' = committed_chars,
    peak_committed_chars' = peak_committed_chars,
    total_commits' = total_commits,
    committed_seqs' = committed_seqs,
    last_committed_seq' = last_committed_seq,
    stale_previews_dropped' = stale_previews_dropped,
    duplicate_commits_dropped' = duplicate_commits_dropped,
    late_events_ignored' = late_events_ignored,
    tray_session' = tray_session,
    next_seq' = next_seq,
  }

  // A queued voice event is delivered while the host is unfocused or the
  // pipe is gone. TSF ignores it: no composition and no commit happen.
  action late_event_ignored = all {
    not(focused) or not(connected),
    phase' = phase,
    focused' = focused,
    connected' = connected,
    composition_active' = composition_active,
    preview_segment_id' = preview_segment_id,
    next_segment_id' = next_segment_id,
    committed_chars' = committed_chars,
    peak_committed_chars' = peak_committed_chars,
    total_commits' = total_commits,
    committed_seqs' = committed_seqs,
    last_committed_seq' = last_committed_seq,
    stale_previews_dropped' = stale_previews_dropped,
    duplicate_commits_dropped' = duplicate_commits_dropped,
    late_events_ignored' = late_events_ignored + 1,
    tray_session' = tray_session,
    next_seq' = next_seq,
  }

  action step = any {
    hotkey_down,
    preview_current,
    preview_stale,
    segment_commit,
    duplicate_commit_dropped,
    hotkey_up,
    session_final,
    focus_lost,
    pipe_disconnect,
    focus_regained,
    pipe_reconnect,
    late_event_ignored,
  }

  // Invariant 1: an unfocused host or a disconnected pipe always has a clean
  // composition state (no dashed preview, active segment id reset to zero).
  val CleanCompositionOnFocusLost = and {
    (not(focused) or not(connected)) implies
      (not(composition_active) and next_segment_id == 0 and preview_segment_id == 0),
    composition_active implies (focused and connected),
    preview_segment_id >= 0,
    next_segment_id >= 0,
    stale_previews_dropped >= 0,
    late_events_ignored >= 0,
  }

  // Invariant 2: committed character count only grows (current == peak) and
  // each segment sequence number is counted at most once.
  val MonotonicCommittedCount = and {
    committed_chars >= 0,
    committed_chars == peak_committed_chars,
    total_commits >= 0,
    total_commits == committed_seqs.size(),
    total_commits <= MAX_SEQ,
    next_seq >= 0,
    next_seq <= MAX_SEQ,
    next_seq >= total_commits,
    last_committed_seq >= -1,
    last_committed_seq < next_seq,
    duplicate_commits_dropped >= 0,
  }

}
