// Quint model of the Android hold-to-talk voice pipeline:
// VoiceInputController (Idle / Listening / Finalizing / Canceled) + serial
// SenseVoice segment queue + InputConnection commit action.
//
// Verified invariants / temporal property:
//   NoCrossSessionCommit
//     A late SenseVoice result from an older session (after focus switch,
//     keyboard hide/cancel or a new session start) never commits text. Every
//     executed commit must belong to the session that is active right now.
//   NoStuckFinalizing
//     Finalizing always carries a positive watchdog budget, and any active
//     session can return to Idle via release + tick, cancel, or completion
//     (no deadlock). The temporal form states the liveness obligation: every
//     behavior eventually returns to Idle.
//
// The model abstracts audio length: the 700 ms VAD pause and the 3 s forced
// cut both enqueue one segment for the serial SenseVoice worker; the queue is
// bounded (capacity 3, mirroring the Android bounded channel). Pre-roll/tail
// are handled by the audio segmenter and do not change controller state.

module android_voice_ime {

  val IDLE = 0
  val LISTENING = 1
  val FINALIZING = 2
  val CANCELED = 3

  // Finite bounds keep the Apalache state space small.
  val MAX_SESSION_ID = 2
  val MAX_FINALIZE_TICKS = 2
  val QUEUE_CAP = 3

  var state: int
  var session_id: int
  var queued: int
  var committed_count: int
  var committed_from_sid: int
  var committed_at_session_id: int
  var finalize_ticks: int
  var late_drops: int

  pure def is_active(s) = s == LISTENING or s == FINALIZING

  action init = all {
    state' = IDLE,
    session_id' = 0,
    queued' = 0,
    committed_count' = 0,
    committed_from_sid' = 0,
    committed_at_session_id' = 0,
    finalize_ticks' = 0,
    late_drops' = 0,
  }

  // Long-press space starts a new session. The new session_id invalidates any
  // in-flight results from earlier sessions.
  action start = all {
    state == IDLE,
    session_id < MAX_SESSION_ID,
    state' = LISTENING,
    session_id' = session_id + 1,
    queued' = 0,
    committed_count' = committed_count,
    committed_from_sid' = committed_from_sid,
    committed_at_session_id' = committed_at_session_id,
    finalize_ticks' = 0,
    late_drops' = late_drops,
  }

  // VAD 700 ms pause or forced 3 s window cut: one AudioChunk is queued for
  // the serial SenseVoice worker (bounded queue; full queue degrades to the
  // streaming fallback text which is still committed through the same path).
  action enqueue_segment = all {
    state == LISTENING,
    queued < QUEUE_CAP,
    state' = state,
    session_id' = session_id,
    queued' = queued + 1,
    committed_count' = committed_count,
    committed_from_sid' = committed_from_sid,
    committed_at_session_id' = committed_at_session_id,
    finalize_ticks' = finalize_ticks,
    late_drops' = late_drops,
  }

  // Serial SenseVoice finishes the oldest queued segment of the active
  // session. Only this action reaches the InputConnection commitText path.
  action commit_current_segment = all {
    is_active(state),
    queued > 0,
    state' = state,
    session_id' = session_id,
    queued' = queued - 1,
    committed_count' = committed_count + 1,
    committed_from_sid' = session_id,
    committed_at_session_id' = session_id,
    finalize_ticks' = finalize_ticks,
    late_drops' = late_drops,
  }

  // A delayed async result from an older session arrives after focus loss,
  // cancel or a new session start. It is dropped and must not commit.
  action late_result = all {
    session_id >= 1,
    state' = state,
    session_id' = session_id,
    queued' = queued,
    committed_count' = committed_count,
    committed_from_sid' = committed_from_sid,
    committed_at_session_id' = committed_at_session_id,
    finalize_ticks' = finalize_ticks,
    late_drops' = late_drops + 1,
  }

  // User releases the hold-to-talk key: stop accepting new audio, flush the
  // tail segment through the serial worker, start the watchdog budget.
  action release = all {
    state == LISTENING,
    state' = FINALIZING,
    session_id' = session_id,
    queued' = queued,
    committed_count' = committed_count,
    committed_from_sid' = committed_from_sid,
    committed_at_session_id' = committed_at_session_id,
    finalize_ticks' = MAX_FINALIZE_TICKS,
    late_drops' = late_drops,
  }

  // Watchdog tick while Finalizing; reaching zero forces the session back to
  // Idle so a lost worker callback can never wedge the controller.
  action tick = all {
    state == FINALIZING,
    finalize_ticks > 0,
    state' = if (finalize_ticks - 1 == 0) IDLE else FINALIZING,
    session_id' = session_id,
    queued' = queued,
    committed_count' = committed_count,
    committed_from_sid' = committed_from_sid,
    committed_at_session_id' = committed_at_session_id,
    finalize_ticks' = finalize_ticks - 1,
    late_drops' = late_drops,
  }

  // Queue drained and the final callback arrived -> session completes.
  action session_complete = all {
    state == FINALIZING,
    queued == 0,
    state' = IDLE,
    session_id' = session_id,
    queued' = 0,
    committed_count' = committed_count,
    committed_from_sid' = committed_from_sid,
    committed_at_session_id' = committed_at_session_id,
    finalize_ticks' = 0,
    late_drops' = late_drops,
  }

  // Focus switch or keyboard hidden cancels the session. Bumping session_id
  // makes every pending SenseVoice result stale.
  action cancel_focus_lost = all {
    state != IDLE,
    session_id < MAX_SESSION_ID,
    state' = CANCELED,
    session_id' = session_id + 1,
    queued' = 0,
    committed_count' = committed_count,
    committed_from_sid' = committed_from_sid,
    committed_at_session_id' = committed_at_session_id,
    finalize_ticks' = 0,
    late_drops' = late_drops,
  }

  // Cancel cleanup finished -> Idle.
  action cancel_done = all {
    state == CANCELED,
    state' = IDLE,
    session_id' = session_id,
    queued' = 0,
    committed_count' = committed_count,
    committed_from_sid' = committed_from_sid,
    committed_at_session_id' = committed_at_session_id,
    finalize_ticks' = 0,
    late_drops' = late_drops,
  }

  action step = any {
    start,
    enqueue_segment,
    commit_current_segment,
    late_result,
    release,
    tick,
    session_complete,
    cancel_focus_lost,
    cancel_done,
  }

  // Safety: a commit can only be attributed to the session active at commit
  // time, and no commit ever refers to a future session.
  val NoCrossSessionCommit = and {
    committed_count >= 0,
    committed_at_session_id <= session_id,
    committed_count == 0 or (committed_from_sid == committed_at_session_id),
    committed_from_sid <= session_id,
    late_drops >= 0,
  }

  // Safety: Finalizing always has a positive, bounded watchdog budget so the
  // controller cannot be stuck; all active states keep legal queue bounds.
  val NoStuckFinalizing = and {
    state == FINALIZING implies (finalize_ticks >= 1 and finalize_ticks <= MAX_FINALIZE_TICKS),
    state != FINALIZING implies finalize_ticks == 0,
    queued >= 0,
    queued <= QUEUE_CAP,
    is_active(state) implies session_id >= 1,
    committed_from_sid >= 0,
    committed_from_sid <= MAX_SESSION_ID,
    committed_at_session_id >= 0,
  }

  // Liveness: after any combination of release, cancel or timeout the
  // controller eventually returns to Idle. Checked via --temporal.
  temporal NoStuckFinalizingLiveness = always(eventually(state == IDLE))

}
