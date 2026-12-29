package com.conime.ime.voice

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.os.Handler
import android.os.Looper
import com.conime.ime.R

/**
 * Strongly typed voice controller state machine, matching the verified
 * `formal/android_voice_ime.qnt` model.
 *
 * Every active state carries the session token (`sessionId`). Starting a new
 * session, cancelling or losing focus advances the token, so delayed callbacks
 * bound to an older token are rejected by [reduce].
 */
internal sealed interface VoiceState {
    val sessionId: Int

    data class Idle(override val sessionId: Int = 0) : VoiceState

    data class Listening(
        override val sessionId: Int,
        val segmentCursor: Int = 0,
        val partial: String = "",
        val partialSegmentId: Int = -1,
        val lastCommittedSegmentId: Int = -1,
        val anySegment: Boolean = false,
    ) : VoiceState

    data class Finalizing(
        override val sessionId: Int,
        val segmentCursor: Int = 0,
        val partial: String = "",
        val partialSegmentId: Int = -1,
        val lastCommittedSegmentId: Int = -1,
        val anySegment: Boolean = false,
    ) : VoiceState

    data class Canceled(override val sessionId: Int) : VoiceState
}

internal sealed interface VoiceEvent {
    val sessionId: Int

    /** Idle(n) -> Listening(n + 1). `sessionId` is the new session token. */
    data class Start(override val sessionId: Int) : VoiceEvent
    data class Stop(override val sessionId: Int) : VoiceEvent
    data class Cancel(override val sessionId: Int) : VoiceEvent
    data class AckCancel(override val sessionId: Int) : VoiceEvent
    data class Partial(
        override val sessionId: Int,
        val segmentId: Int,
        val text: String,
    ) : VoiceEvent
    data class SegmentCommit(
        override val sessionId: Int,
        val segmentId: Int,
        val text: String,
    ) : VoiceEvent
    data class SessionComplete(override val sessionId: Int) : VoiceEvent
    data class Error(
        override val sessionId: Int,
        val message: String,
        val noMatch: Boolean,
    ) : VoiceEvent
    data class SafetyTimeout(override val sessionId: Int) : VoiceEvent
}

internal sealed interface VoiceEffect {
    data object ListeningStarted : VoiceEffect
    data class PartialResult(val segmentId: Int, val text: String) : VoiceEffect
    data class SegmentCommit(val segmentId: Int, val text: String) : VoiceEffect
    data class Processing(val partial: String) : VoiceEffect
    data object FinalSessionComplete : VoiceEffect
    data class ErrorMessage(val message: String) : VoiceEffect
    data object NoMatchError : VoiceEffect
    data object Finished : VoiceEffect
    data object StopEngine : VoiceEffect
    data object CancelEngine : VoiceEffect
    data object ScheduleSafetyTimeout : VoiceEffect
    data object ClearSafetyTimeout : VoiceEffect
}

internal data class VoiceTransition(
    val state: VoiceState,
    val effects: List<VoiceEffect> = emptyList(),
)

private data class ActiveFields(
    val segmentCursor: Int,
    val partial: String,
    val partialSegmentId: Int,
    val lastCommittedSegmentId: Int,
    val anySegment: Boolean,
)

private fun VoiceState.activeFields(): ActiveFields? = when (this) {
    is VoiceState.Listening -> ActiveFields(
        segmentCursor, partial, partialSegmentId, lastCommittedSegmentId, anySegment
    )
    is VoiceState.Finalizing -> ActiveFields(
        segmentCursor, partial, partialSegmentId, lastCommittedSegmentId, anySegment
    )
    else -> null
}

private fun VoiceState.withFields(fields: ActiveFields): VoiceState = when (this) {
    is VoiceState.Listening -> copy(
        segmentCursor = fields.segmentCursor,
        partial = fields.partial,
        partialSegmentId = fields.partialSegmentId,
        lastCommittedSegmentId = fields.lastCommittedSegmentId,
        anySegment = fields.anySegment,
    )
    is VoiceState.Finalizing -> copy(
        segmentCursor = fields.segmentCursor,
        partial = fields.partial,
        partialSegmentId = fields.partialSegmentId,
        lastCommittedSegmentId = fields.lastCommittedSegmentId,
        anySegment = fields.anySegment,
    )
    else -> this
}

/**
 * Pure state transition function. Events whose `sessionId` does not match the
 * current state (or the next token for [VoiceEvent.Start]) are ignored without
 * effects, which prevents a late callback from an old session from committing
 * text into a new input field.
 */
internal fun reduce(state: VoiceState, event: VoiceEvent): VoiceTransition = when (event) {
    is VoiceEvent.Start -> {
        if (state is VoiceState.Idle && event.sessionId == state.sessionId + 1) {
            VoiceTransition(
                VoiceState.Listening(event.sessionId),
                listOf(VoiceEffect.ListeningStarted),
            )
        } else {
            VoiceTransition(state)
        }
    }

    is VoiceEvent.Stop -> {
        val fields = state.activeFields()
        if (state is VoiceState.Listening && fields != null && event.sessionId == state.sessionId) {
            VoiceTransition(
                VoiceState.Finalizing(
                    sessionId = state.sessionId,
                    segmentCursor = fields.segmentCursor,
                    partial = fields.partial,
                    partialSegmentId = fields.partialSegmentId,
                    lastCommittedSegmentId = fields.lastCommittedSegmentId,
                    anySegment = fields.anySegment,
                ),
                listOf(
                    VoiceEffect.Processing(fields.partial),
                    VoiceEffect.StopEngine,
                    VoiceEffect.ScheduleSafetyTimeout,
                ),
            )
        } else {
            VoiceTransition(state)
        }
    }

    is VoiceEvent.Cancel -> {
        if (event.sessionId == state.sessionId) {
            VoiceTransition(
                VoiceState.Canceled(state.sessionId + 1),
                listOf(VoiceEffect.CancelEngine, VoiceEffect.ClearSafetyTimeout),
            )
        } else {
            VoiceTransition(state)
        }
    }

    is VoiceEvent.AckCancel -> {
        if (state is VoiceState.Canceled && event.sessionId == state.sessionId) {
            VoiceTransition(VoiceState.Idle(state.sessionId))
        } else {
            VoiceTransition(state)
        }
    }

    is VoiceEvent.Partial -> {
        val fields = state.activeFields()
        if (fields == null || event.sessionId != state.sessionId) {
            VoiceTransition(state)
        } else if (event.segmentId < fields.segmentCursor) {
            // Drop stale preview frames from an already finalized segment.
            VoiceTransition(state)
        } else {
            val cursor = maxOf(fields.segmentCursor, event.segmentId)
            val next = state.withFields(
                fields.copy(
                    segmentCursor = cursor,
                    partialSegmentId = event.segmentId,
                    partial = event.text,
                )
            )
            val effects = if (state is VoiceState.Listening) {
                listOf(VoiceEffect.PartialResult(event.segmentId, event.text))
            } else {
                emptyList()
            }
            VoiceTransition(next, effects)
        }
    }

    is VoiceEvent.SegmentCommit -> {
        val fields = state.activeFields()
        if (fields == null || event.sessionId != state.sessionId) {
            VoiceTransition(state)
        } else if (event.segmentId <= fields.lastCommittedSegmentId) {
            VoiceTransition(state)
        } else {
            val hasNewerPreview =
                fields.partialSegmentId > event.segmentId && fields.partial.isNotBlank()
            var nextFields = fields.copy(
                lastCommittedSegmentId = event.segmentId,
                segmentCursor = maxOf(fields.segmentCursor, event.segmentId + 1),
            )
            if (!hasNewerPreview) {
                nextFields = nextFields.copy(partial = "", partialSegmentId = -1)
            }
            val trimmed = event.text.trim()
            val effects = if (trimmed.isEmpty()) {
                emptyList()
            } else {
                nextFields = nextFields.copy(anySegment = true)
                listOf(VoiceEffect.SegmentCommit(event.segmentId, trimmed))
            }
            VoiceTransition(state.withFields(nextFields), effects)
        }
    }

    is VoiceEvent.SessionComplete -> {
        val fields = state.activeFields()
        if (fields == null || event.sessionId != state.sessionId) {
            VoiceTransition(state)
        } else if (fields.anySegment) {
            VoiceTransition(
                VoiceState.Idle(state.sessionId),
                listOf(VoiceEffect.FinalSessionComplete, VoiceEffect.Finished),
            )
        } else {
            VoiceTransition(
                VoiceState.Idle(state.sessionId),
                listOf(VoiceEffect.NoMatchError, VoiceEffect.Finished),
            )
        }
    }

    is VoiceEvent.Error -> {
        val fields = state.activeFields()
        if (fields == null || event.sessionId != state.sessionId) {
            VoiceTransition(state)
        } else if (fields.anySegment && event.noMatch) {
            VoiceTransition(
                VoiceState.Idle(state.sessionId),
                listOf(VoiceEffect.FinalSessionComplete, VoiceEffect.Finished),
            )
        } else {
            VoiceTransition(
                VoiceState.Idle(state.sessionId),
                listOf(VoiceEffect.ErrorMessage(event.message), VoiceEffect.Finished),
            )
        }
    }

    is VoiceEvent.SafetyTimeout -> {
        val fields = state.activeFields()
        if (state is VoiceState.Finalizing &&
            fields != null &&
            event.sessionId == state.sessionId
        ) {
            val effects = mutableListOf<VoiceEffect>()
            val tail = fields.partial
            if (tail.isNotBlank()) {
                effects += VoiceEffect.SegmentCommit(
                    fields.partialSegmentId.coerceAtLeast(0),
                    tail.trim(),
                )
            }
            if (fields.anySegment || tail.isNotBlank()) {
                effects += VoiceEffect.FinalSessionComplete
            } else {
                effects += VoiceEffect.NoMatchError
            }
            effects += VoiceEffect.Finished
            VoiceTransition(VoiceState.Idle(state.sessionId), effects)
        } else {
            VoiceTransition(state)
        }
    }
}

/**
 * Hold-to-talk dictation controller backed by the embedded sherpa-onnx model.
 *
 * start() is called when the space bar is long-pressed, stop() when it is
 * released. Partial results are surfaced for the live status bar; finalized
 * segments are delivered through [Listener.onSegmentCommit], and the end of
 * the session through [Listener.onFinalSessionComplete]. All state changes go
 * through the pure [reduce] function. No network or external recognition
 * service is involved.
 */
class VoiceInputController(
    private val context: Context,
    private val listener: Listener
) : LocalSpeechRecognizer.Callback {

    interface Listener {
        fun onListeningStarted()
        fun onLevel(level: Float)
        fun onPartialResult(segmentId: Int, text: String)
        fun onSegmentCommit(segmentId: Int, text: String)
        fun onProcessing(partial: String)
        fun onFinalSessionComplete()
        fun onError(message: String)
        fun onPermissionRequired()
        fun onFinished()
    }

    private val handler = Handler(Looper.getMainLooper())
    private val local = LocalSpeechRecognizer(context)
    private var state: VoiceState = VoiceState.Idle(0)

    /** Current typed state; exposed for tests and diagnostics. */
    internal val voiceState: VoiceState
        get() = state

    private val safetyTimeout = Runnable {
        dispatch(VoiceEvent.SafetyTimeout(state.sessionId))
    }

    private fun dispatch(event: VoiceEvent) {
        val transition = reduce(state, event)
        state = transition.state
        applyEffects(transition.effects)
    }

    private fun applyEffects(effects: List<VoiceEffect>) {
        for (effect in effects) {
            when (effect) {
                VoiceEffect.ListeningStarted -> listener.onListeningStarted()
                is VoiceEffect.PartialResult ->
                    listener.onPartialResult(effect.segmentId, effect.text)
                is VoiceEffect.SegmentCommit ->
                    listener.onSegmentCommit(effect.segmentId, effect.text)
                is VoiceEffect.Processing -> listener.onProcessing(effect.partial)
                VoiceEffect.FinalSessionComplete -> listener.onFinalSessionComplete()
                is VoiceEffect.ErrorMessage -> listener.onError(effect.message)
                VoiceEffect.NoMatchError ->
                    listener.onError(context.getString(R.string.voice_no_match))
                VoiceEffect.Finished -> listener.onFinished()
                VoiceEffect.StopEngine -> local.stop()
                VoiceEffect.CancelEngine -> local.cancel()
                VoiceEffect.ScheduleSafetyTimeout -> {
                    handler.removeCallbacks(safetyTimeout)
                    handler.postDelayed(safetyTimeout, 8_000L)
                }
                VoiceEffect.ClearSafetyTimeout -> handler.removeCallbacks(safetyTimeout)
            }
        }
    }

    private fun isActive(): Boolean =
        state is VoiceState.Listening || state is VoiceState.Finalizing

    /**
     * Load the speech models in the background and keep them resident while
     * voice input stays enabled, so the first long-press is always instant.
     * No microphone capture is started here.
     */
    fun preload() {
        local.prepare()
    }

    /**
     * Preload the models and start the 300 ms pre-roll ring buffer when the
     * keyboard appears and voice input is enabled.
     */
    fun warmUp() {
        preload()
        local.startPreRoll()
    }

    /** Stop microphone capture and wipe the pre-roll buffer when the keyboard hides. */
    fun stopPreRoll() = local.stopPreRoll()

    fun start(languageTag: String, traditionalScript: Boolean = false): Boolean {
        if (isActive()) return false
        if (context.checkSelfPermission(Manifest.permission.RECORD_AUDIO) !=
            PackageManager.PERMISSION_GRANTED
        ) {
            listener.onPermissionRequired()
            return false
        }
        if (state is VoiceState.Canceled) {
            dispatch(VoiceEvent.AckCancel(state.sessionId))
        }
        val nextSession = state.sessionId + 1
        dispatch(VoiceEvent.Start(nextSession))
        if (!local.start(languageTag, traditionalScript, this)) {
            dispatch(VoiceEvent.Cancel(state.sessionId))
            dispatch(VoiceEvent.AckCancel(state.sessionId))
            return false
        }
        // Hold-to-talk stays recording until the user releases the key or the
        // session is cancelled (focus loss / keyboard hidden). Never stop on a
        // fixed timer: long continuous speech is segmented in the background.
        return true
    }

    fun stop() {
        if (state !is VoiceState.Listening) return
        dispatch(VoiceEvent.Stop(state.sessionId))
    }

    fun cancel() {
        dispatch(VoiceEvent.Cancel(state.sessionId))
        if (state is VoiceState.Canceled) {
            dispatch(VoiceEvent.AckCancel(state.sessionId))
        }
    }

    fun destroy() {
        cancel()
        local.stopPreRoll()
        local.release()
    }

    override fun onLevel(level: Float) {
        if (isActive()) listener.onLevel(level)
    }

    override fun onPartialResult(segmentId: Int, text: String) {
        dispatch(VoiceEvent.Partial(state.sessionId, segmentId, text))
    }

    override fun onSegmentCommit(segmentId: Int, text: String) {
        dispatch(VoiceEvent.SegmentCommit(state.sessionId, segmentId, text))
    }

    override fun onFinalSessionComplete() {
        dispatch(VoiceEvent.SessionComplete(state.sessionId))
    }

    override fun onError(message: String) {
        val noMatch = message == context.getString(R.string.voice_no_match)
        dispatch(VoiceEvent.Error(state.sessionId, message, noMatch))
    }

    companion object {
        fun languageTagFor(chinese: Boolean, traditional: Boolean): String = when {
            !chinese -> "en-US"
            traditional -> "zh-TW"
            else -> "zh-CN"
        }

        @Suppress("unused")
        fun isPermissionGranted(context: Context): Boolean =
            context.checkSelfPermission(Manifest.permission.RECORD_AUDIO) ==
                PackageManager.PERMISSION_GRANTED
    }
}
