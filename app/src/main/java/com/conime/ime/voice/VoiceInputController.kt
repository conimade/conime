package com.conime.ime.voice

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.os.Handler
import android.os.Looper
import com.conime.ime.R

/**
 * Hold-to-talk dictation controller backed by the embedded sherpa-onnx model.
 *
 * start() is called when the space bar is long-pressed, stop() when it is
 * released. Partial results are surfaced for the live status bar; the final
 * transcript is delivered through [Listener.onFinal]. No network or external
 * recognition service is involved.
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
    private var running = false
    private var stopping = false
    private var partial: String = ""
    private var partialSegmentId: Int = -1
    private var segmentCursor: Int = 0
    private var lastCommittedSegmentId: Int = -1
    private var anySegment = false

    private val safetyTimeout = Runnable {
        if (running && stopping) {
            when {
                partial.isNotBlank() -> {
                    listener.onSegmentCommit(partialSegmentId.coerceAtLeast(0), partial.trim())
                    finishSilently()
                }
                anySegment -> finishSilently()
                else -> finishWithError(context.getString(R.string.voice_no_match))
            }
        }
    }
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
        if (running) return false
        if (context.checkSelfPermission(Manifest.permission.RECORD_AUDIO) !=
            PackageManager.PERMISSION_GRANTED
        ) {
            listener.onPermissionRequired()
            return false
        }

        running = true
        stopping = false
        partial = ""
        partialSegmentId = -1
        segmentCursor = 0
        lastCommittedSegmentId = -1
        anySegment = false
        listener.onListeningStarted()

        if (!local.start(languageTag, traditionalScript, this)) {
            running = false
            return false
        }
        // Hold-to-talk stays recording until the user releases the key or the
        // session is cancelled (focus loss / keyboard hidden). Never stop on a
        // fixed timer: long continuous speech is segmented in the background.
        return true
    }

    fun stop() {
        if (!running || stopping) return
        stopping = true
        listener.onProcessing(partial)
        local.stop()
        handler.postDelayed(safetyTimeout, 8_000L)
    }

    fun cancel() {
        handler.removeCallbacks(safetyTimeout)
        running = false
        stopping = false
        partial = ""
        partialSegmentId = -1
        segmentCursor = 0
        lastCommittedSegmentId = -1
        anySegment = false
        local.cancel()
    }

    fun destroy() {
        cancel()
        local.stopPreRoll()
        local.release()
    }

    override fun onLevel(level: Float) {
        if (running) listener.onLevel(level)
    }

    override fun onPartialResult(segmentId: Int, text: String) {
        if (!running) return
        // Drop stale preview frames from an already finalized segment.
        if (segmentId < segmentCursor) return
        if (segmentId > segmentCursor) segmentCursor = segmentId
        partialSegmentId = segmentId
        partial = text
        if (!stopping) listener.onPartialResult(segmentId, text)
    }

    override fun onSegmentCommit(segmentId: Int, text: String) {
        if (!running) return
        if (segmentId <= lastCommittedSegmentId) return
        lastCommittedSegmentId = segmentId
        segmentCursor = maxOf(segmentCursor, segmentId + 1)
        // A newer segment's streaming preview may already have arrived before
        // this older segment finished SenseVoice refinement. Keep it so the
        // live preview does not blink out (and can be re-applied after commit).
        val hasNewerPreview = partialSegmentId > segmentId && partial.isNotBlank()
        if (!hasNewerPreview) {
            partial = ""
            partialSegmentId = -1
        }
        if (text.isBlank()) return
        anySegment = true
        // Even after release the tail segment must be delivered so it is not
        // lost while the panel is in the processing state.
        listener.onSegmentCommit(segmentId, text.trim())
    }

    override fun onFinalSessionComplete() {
        if (!running) return
        if (anySegment) {
            finishSilently()
        } else {
            finishWithError(context.getString(R.string.voice_no_match))
        }
    }

    override fun onError(message: String) {
        if (anySegment && message == context.getString(R.string.voice_no_match)) {
            finishSilently()
        } else {
            finishWithError(message)
        }
    }

    private fun finishSilently() {
        if (!running) return
        running = false
        stopping = false
        partial = ""
        partialSegmentId = -1
        segmentCursor = 0
        lastCommittedSegmentId = -1
        anySegment = false
        clearTimeouts()
        listener.onFinalSessionComplete()
        listener.onFinished()
    }

    private fun finishWithError(message: String) {
        if (!running) return
        running = false
        stopping = false
        partial = ""
        partialSegmentId = -1
        segmentCursor = 0
        lastCommittedSegmentId = -1
        anySegment = false
        clearTimeouts()
        listener.onError(message)
        listener.onFinished()
    }

    private fun clearTimeouts() {
        handler.removeCallbacks(safetyTimeout)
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
