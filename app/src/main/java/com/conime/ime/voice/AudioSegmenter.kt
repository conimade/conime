package com.conime.ime.voice

import kotlin.math.sqrt

/**
 * Long-utterance segmentation shared with the Windows Rust pipeline.
 *
 * Samples are mono 16 kHz f32 PCM. A segment is flushed on a natural VAD pause
 * (700 ms) or, for continuous speech, at the lowest-energy 20 ms valley inside
 * the 9.0–10.5 s window. Reaching the 10.5 s hard limit also flushes and keeps
 * the last 150 ms as overlap for the next segment so no syllable is clipped.
 * Natural pause cuts are silent boundaries and carry no overlap.
 *
 * Pure Kotlin (no Android dependencies) so it can be covered by local JVM
 * unit tests.
 */
class AudioSegmenter(
    private val sampleRate: Int = VOICE_SAMPLE_RATE
) {

    enum class FlushReason {
        /** Natural pause detected by VAD. */
        VAD_PAUSE,

        /** Continuous speech reached the 10 s window / 10.5 s hard limit. */
        MAX_DURATION,

        /** The user released the hold-to-talk key and the tail was flushed. */
        SESSION_STOP;

        val isForcedCut: Boolean
            get() = this == MAX_DURATION
    }

    class AudioChunk(
        val pcm: FloatArray,
        val reason: FlushReason,
        val isForcedCut: Boolean,
        val durationMs: Int
    )

    private var pendingPcm = FloatArray(0)
    private var pendingLength = 0
    private var silenceDurationMs = 0
    private var hasSpeech = false
    private var lastVoiceEnd = 0
    private var sessionDurationMs = 0L
    private var maxSessionMs = DEFAULT_MAX_SESSION_MS
    private var nextSessionFuseMs = DEFAULT_MAX_SESSION_MS
    private var sessionLimitReached = false
    private var fuseFlushPending = false
    // Samples at the start of pendingPcm replayed from the previous segment's
    // overlap; they do not count toward the next 3 s window.
    private var overlapPrefixSamples = 0

    private val rate: Int = sampleRate.coerceAtLeast(1)

    fun setMaxSessionMs(maxSessionMs: Long) {
        this.maxSessionMs = maxSessionMs
        this.nextSessionFuseMs = maxSessionMs
    }

    val pendingLengthSamples: Int
        get() = pendingLength

    val pendingDurationMs: Int
        get() = durationMs(pendingLength)

    val silenceMs: Int
        get() = silenceDurationMs

    val speechDetected: Boolean
        get() = hasSpeech

    val sessionElapsedMs: Long
        get() = sessionDurationMs

    val isSessionLimitReached: Boolean
        get() = sessionLimitReached

    fun pendingPcm(): FloatArray = pendingPcm.copyOf(pendingLength)

    private fun durationMs(samples: Int): Int =
        ((samples.toLong() * 1000L) / rate).toInt()

    private fun msToSamples(ms: Int): Int = ms * rate / 1000

    private fun overlapSamples(): Int =
        minOf(rate * OVERLAP_MS / 1000, OVERLAP_SAMPLES).coerceAtLeast(0)

    /**
     * Feed one PCM block with its VAD speech probability. Returns a flushed
     * chunk when a pause or duration limit is reached.
     */
    fun pushFrame(pcm: FloatArray, speechProbability: Float): AudioChunk? {
        if (pcm.isEmpty()) return null
        val sliceLen = msToSamples(FRAME_MS).coerceAtLeast(1)
        var offset = 0
        var emitted: AudioChunk? = null
        while (offset < pcm.size) {
            val end = minOf(offset + sliceLen, pcm.size)
            val sliceLength = end - offset
            sessionDurationMs += sliceLength.toLong() * 1000L / rate
            // The 180 s fuse is a rolling bound, not a recording stop: flush
            // the current window once and keep accepting audio afterwards.
            while (sessionDurationMs >= nextSessionFuseMs) {
                sessionLimitReached = true
                fuseFlushPending = true
                nextSessionFuseMs += maxSessionMs.coerceAtLeast(1L)
            }

            append(pcm, offset, sliceLength)
            offset = end
            val voiced = speechProbability >= VAD_SPEECH_THRESHOLD
            if (voiced) {
                hasSpeech = true
                silenceDurationMs = 0
                lastVoiceEnd = pendingLength
            } else {
                silenceDurationMs += FRAME_MS
            }

            val chunk = maybeFlush()
            if (chunk != null) {
                emitted = chunk
                break
            }
        }
        return emitted
    }

    /**
     * End index of the voiced region plus a short hangover. Weak final
     * syllables/consonants often fall below the VAD threshold and would
     * otherwise be truncated at [lastVoiceEnd], swallowing the last few
     * characters of a sentence.
     */
    private fun voiceEndWithHangover(): Int {
        val base = if (lastVoiceEnd > 0) lastVoiceEnd else pendingLength
        val hangover = msToSamples(TAIL_HANGOVER_MS)
        return minOf(pendingLength, base + hangover)
    }

    private fun maybeFlush(): AudioChunk? {
        // Natural pause: require some speech and 700 ms of trailing silence.
        // Pause boundaries are silent, so no overlap is replayed.
        if (hasSpeech && silenceDurationMs >= VAD_PAUSE_MS) {
            val overlap = overlapPrefixSamples.coerceAtMost(pendingLength)
            if (overlap > 0 && lastVoiceEnd <= overlap) {
                resetPending()
                return null
            }
            val end = voiceEndWithHangover()
            val pcm = copyRange(0, end)
            val hasNewAudio = end > overlap
            resetPending()
            if (pcm.isNotEmpty() && hasNewAudio) {
                return makeChunk(pcm, FlushReason.VAD_PAUSE)
            }
            return null
        }

        if (fuseFlushPending) {
            fuseFlushPending = false
            if (pendingLength > 0) {
                return flushForcedCut(pendingLength, FlushReason.MAX_DURATION)
            }
        }

        val prefix = overlapPrefixSamples.coerceAtMost(pendingLength)
        val contentLength = pendingLength - prefix
        val pendingMs = durationMs(contentLength)
        if (pendingMs >= SOFT_CUT_START_MS) {
            val scanEndMs = minOf(pendingMs, HARD_CUT_MS)
            val valley = findEnergyValley(
                pendingPcm, rate, SOFT_CUT_START_MS, scanEndMs,
                offset = prefix, length = contentLength
            )
            val frameLen = msToSamples(FRAME_MS).coerceAtLeast(1)
            val valleyInRange = valley < pendingLength
            val frameEnd = minOf(valley + frameLen, pendingLength)
            val valleyRms = if (valleyInRange && frameEnd > valley) {
                frameRms(pendingPcm, valley, frameEnd)
            } else {
                Float.MAX_VALUE
            }

            if (valleyRms < SILENCE_RMS_THRESHOLD &&
                valley >= prefix + msToSamples(SOFT_CUT_START_MS)
            ) {
                return flushForcedCut(
                    valley.coerceAtLeast(1), FlushReason.MAX_DURATION
                )
            }

            if (pendingMs >= HARD_CUT_MS) {
                val rawCut = minOf(
                    prefix + msToSamples(HARD_CUT_MS), pendingLength
                )
                return flushForcedCut(rawCut, FlushReason.MAX_DURATION)
            }
        }
        return null
    }

    /**
     * Flush a forced cut and keep the last 150 ms before the cut as the prefix
     * of the next segment so a syllable straddling the boundary stays intact.
     */
    private fun flushForcedCut(cutIndex: Int, reason: FlushReason): AudioChunk {
        val cut = cutIndex.coerceIn(1, pendingLength)
        val overlap = minOf(overlapSamples(), cut)
        val pcm = copyRange(0, cut)
        val rest = copyRange(cut - overlap, pendingLength)
        setPending(rest, rest.size)
        overlapPrefixSamples = overlap
        silenceDurationMs = 0
        lastVoiceEnd = pendingLength
        hasSpeech = true
        return makeChunk(pcm, reason)
    }

    /**
     * Flush whatever is buffered because the user released the key.
     *
     * The complete pending tail is returned (including post-roll and weak
     * final syllables the VAD never flagged as voiced) so releasing the key
     * cannot clip the last word. Only trailing audio that carries no new
     * energy beyond the replayed overlap / after a flushed pause is dropped,
     * preventing pure overlap or trailing silence from being committed again
     * as a spurious duplicate final segment.
     */
    fun flushSessionStop(): AudioChunk? {
        if (pendingLength == 0) {
            resetPending()
            return null
        }
        val overlap = overlapPrefixSamples.coerceAtMost(pendingLength)
        val newAudioStart = overlap
        val hasNewAudio = pendingLength > newAudioStart &&
            frameRms(pendingPcm, newAudioStart, pendingLength) >= TAIL_SILENCE_RMS_THRESHOLD
        if (!hasNewAudio) {
            resetPending()
            return null
        }
        val pcm = copyRange(0, pendingLength)
        resetPending()
        return makeChunk(pcm, FlushReason.SESSION_STOP)
    }

    fun reset() {
        resetPending()
        sessionDurationMs = 0L
        sessionLimitReached = false
        fuseFlushPending = false
        nextSessionFuseMs = maxSessionMs
    }

    private fun resetPending() {
        pendingLength = 0
        pendingPcm = FloatArray(0)
        silenceDurationMs = 0
        hasSpeech = false
        lastVoiceEnd = 0
        overlapPrefixSamples = 0
    }

    private fun append(source: FloatArray, offset: Int, count: Int) {
        if (pendingLength + count > pendingPcm.size) {
            var next = if (pendingPcm.isEmpty()) 4096 else pendingPcm.size * 2
            while (next < pendingLength + count) next *= 2
            pendingPcm = pendingPcm.copyOf(next)
        }
        System.arraycopy(source, offset, pendingPcm, pendingLength, count)
        pendingLength += count
    }

    /** Replace buffered audio with [source] (length clamped to its size). */
    private fun setPending(source: FloatArray, length: Int) {
        val clamped = length.coerceIn(0, source.size)
        pendingPcm = source.copyOf(clamped)
        pendingLength = clamped
    }

    private fun copyRange(from: Int, to: Int): FloatArray {
        val start = from.coerceIn(0, pendingLength)
        val end = to.coerceIn(start, pendingLength)
        return pendingPcm.copyOfRange(start, end)
    }

    private fun makeChunk(pcm: FloatArray, reason: FlushReason): AudioChunk =
        AudioChunk(
            pcm = pcm,
            reason = reason,
            isForcedCut = reason.isForcedCut,
            durationMs = durationMs(pcm.size)
        )

    companion object {
        const val VOICE_SAMPLE_RATE = 16_000
        const val FRAME_MS = 20
        const val VAD_PAUSE_MS = 700
        const val SOFT_CUT_START_MS = 9_000
        const val HARD_CUT_MS = 10_500
        const val OVERLAP_MS = 150
        const val OVERLAP_SAMPLES = VOICE_SAMPLE_RATE * OVERLAP_MS / 1000 // 2400
        const val TAIL_HANGOVER_MS = 400
        const val MAX_SEGMENT_SAMPLES = VOICE_SAMPLE_RATE * 10 // 160_000
        const val DEFAULT_MAX_SESSION_MS = 180_000L
        const val SILENCE_RMS_THRESHOLD = 0.02f
        /** Very low -60 dBFS floor used only to drop pure-silence release tails. */
        const val TAIL_SILENCE_RMS_THRESHOLD = 0.001f
        const val VAD_SPEECH_THRESHOLD = 0.5f

        /** Short-time RMS of [frame] samples. */
        fun frameRms(frame: FloatArray, from: Int = 0, to: Int = frame.size): Float {
            val start = from.coerceIn(0, frame.size)
            val end = to.coerceIn(start, frame.size)
            val length = end - start
            if (length <= 0) return 0f
            var sum = 0.0
            for (i in start until end) {
                val value = frame[i].coerceIn(-1f, 1f).toDouble()
                sum += value * value
            }
            return sqrt(sum / length).toFloat()
        }

        /**
         * Find the lowest-energy 20 ms frame inside [searchStartMs, searchEndMs)
         * and return its starting sample index. Ties keep the earliest frame.
         */
        fun findEnergyValley(
            pcm: FloatArray,
            sampleRate: Int = VOICE_SAMPLE_RATE,
            searchStartMs: Int,
            searchEndMs: Int,
            offset: Int = 0,
            length: Int = pcm.size - offset
        ): Int {
            if (pcm.isEmpty() || sampleRate <= 0) return 0
            val base = offset.coerceIn(0, pcm.size)
            val limit = (base + length).coerceIn(base, pcm.size)
            if (limit <= base) return base
            val frameLen = (sampleRate * FRAME_MS / 1000).coerceAtLeast(1)
            val totalMs = (limit - base) * 1000 / sampleRate
            val startMs = searchStartMs.coerceIn(0, totalMs)
            val endMs = searchEndMs.coerceAtLeast(startMs).coerceAtMost(totalMs)
            val start = (base + startMs * sampleRate / 1000).coerceAtMost(limit)
            val end = (base + endMs * sampleRate / 1000).coerceAtMost(limit)
            if (end <= start) return start
            var bestIndex = start
            var bestEnergy = Float.MAX_VALUE
            var frameStart = start
            while (frameStart < end) {
                val frameEnd = minOf(frameStart + frameLen, end)
                val energy = frameRms(pcm, frameStart, frameEnd)
                if (energy < bestEnergy) {
                    bestEnergy = energy
                    bestIndex = frameStart
                }
                frameStart += frameLen
            }
            return bestIndex
        }
    }
}
