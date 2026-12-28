package com.conime.ime.voice

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import kotlin.math.PI
import kotlin.math.sin

class AudioSegmenterTest {

    private val sampleRate = AudioSegmenter.VOICE_SAMPLE_RATE
    private val frameLen = sampleRate * AudioSegmenter.FRAME_MS / 1000

    private fun sine(length: Int, freqHz: Double = 200.0, amplitude: Float = 0.3f): FloatArray =
        FloatArray(length) { i ->
            (sin(2.0 * PI * freqHz * i / sampleRate) * amplitude).toFloat()
        }

    @Test
    fun energyValleyFindsSilenceInContinuousSpeech() {
        val pcm = sine(sampleRate * 3)
        val valleyStart = sampleRate * 285 / 100 // 2.85 s
        val valleyLen = sampleRate * 100 / 1000 // 100 ms
        for (i in valleyStart until valleyStart + valleyLen) pcm[i] = 0f
        val index = AudioSegmenter.findEnergyValley(pcm, sampleRate, 2_700, 3_000)
        assertTrue("index=$index", index >= valleyStart && index < valleyStart + valleyLen)
    }

    @Test
    fun energyValleyOnPureSineStaysInsideSearchWindow() {
        val pcm = sine(sampleRate * 3)
        val index = AudioSegmenter.findEnergyValley(pcm, sampleRate, 2_700, 3_000)
        val windowStart = sampleRate * 2_700 / 1000
        assertTrue(index >= windowStart)
        assertTrue(index < sampleRate * 3)
        assertEquals(0, (index - windowStart) % frameLen)
    }

    @Test
    fun constantsMatchSpec() {
        assertEquals(48_000, AudioSegmenter.MAX_SEGMENT_SAMPLES)
        assertEquals(6_400, AudioSegmenter.OVERLAP_SAMPLES)
        assertEquals(700, AudioSegmenter.VAD_PAUSE_MS)
        assertEquals(2_700, AudioSegmenter.SOFT_CUT_START_MS)
        assertEquals(3_000, AudioSegmenter.HARD_CUT_MS)
    }

    @Test
    fun hardCutKeepsExact400msOverlap() {
        val segmenter = AudioSegmenter()
        val frame = sine(frameLen)
        var emitted: AudioSegmenter.AudioChunk? = null
        val frames = AudioSegmenter.HARD_CUT_MS / AudioSegmenter.FRAME_MS + 1
        for (i in 0 until frames) {
            val chunk = segmenter.pushFrame(frame, 1f)
            if (chunk != null) {
                emitted = chunk
                break
            }
        }
        val chunk = emitted
        assertNotNull(chunk)
        chunk!!
        assertEquals(AudioSegmenter.FlushReason.MAX_DURATION, chunk.reason)
        assertTrue(chunk.isForcedCut)
        assertEquals(AudioSegmenter.OVERLAP_SAMPLES, segmenter.pendingLengthSamples)
        assertEquals(sampleRate * 3, chunk.pcm.size)
        assertEquals(3_000, chunk.durationMs)
        val pending = segmenter.pendingPcm()
        val tail = chunk.pcm.copyOfRange(chunk.pcm.size - AudioSegmenter.OVERLAP_SAMPLES, chunk.pcm.size)
        assertTrue(pending.contentEquals(tail))
    }

    @Test
    fun softCutPrefersLowEnergyValley() {
        val segmenter = AudioSegmenter()
        var chunk: AudioSegmenter.AudioChunk? = null
        for (index in 0 until 600) {
            val quiet = index in 135 until 140
            val frame = if (quiet) FloatArray(frameLen) else sine(frameLen)
            val out = segmenter.pushFrame(frame, 1f)
            if (out != null) {
                chunk = out
                break
            }
        }
        assertNotNull(chunk)
        chunk!!
        assertEquals(AudioSegmenter.FlushReason.MAX_DURATION, chunk.reason)
        assertTrue(chunk.isForcedCut)
        assertTrue(chunk.durationMs >= AudioSegmenter.SOFT_CUT_START_MS)
        assertTrue(chunk.durationMs < AudioSegmenter.HARD_CUT_MS)
        // The next pending segment replays the last 400 ms before the cut.
        assertTrue(segmenter.pendingLengthSamples >= AudioSegmenter.OVERLAP_SAMPLES)
        val pending = segmenter.pendingPcm()
        val tail = chunk.pcm.copyOfRange(
            chunk.pcm.size - AudioSegmenter.OVERLAP_SAMPLES,
            chunk.pcm.size
        )
        assertTrue(pending.copyOfRange(0, AudioSegmenter.OVERLAP_SAMPLES).contentEquals(tail))
    }

    @Test
    fun naturalPauseFlushesAfter700msSilence() {
        val segmenter = AudioSegmenter()
        val speech = sine(frameLen)
        for (i in 0 until 100) {
            assertNull(segmenter.pushFrame(speech, 0.9f))
        }
        assertTrue(segmenter.speechDetected)
        val silence = FloatArray(frameLen)
        var chunk: AudioSegmenter.AudioChunk? = null
        for (index in 0 until 200) {
            val out = segmenter.pushFrame(silence, 0f)
            if (out != null) {
                assertEquals(AudioSegmenter.FlushReason.VAD_PAUSE, out.reason)
                assertFalse(out.isForcedCut)
                chunk = out
                assertTrue(index >= AudioSegmenter.VAD_PAUSE_MS / AudioSegmenter.FRAME_MS - 1)
                break
            }
        }
        assertNotNull(chunk)
    }

    @Test
    fun twentyFiveSecondStreamYieldsNineChunks() {
        val segmenter = AudioSegmenter()
        val frame = sine(frameLen)
        val chunks = ArrayList<AudioSegmenter.AudioChunk>()
        repeat(25_000 / AudioSegmenter.FRAME_MS) {
            segmenter.pushFrame(frame, 1f)?.let { chunks.add(it) }
        }
        segmenter.flushSessionStop()?.let { chunks.add(it) }
        assertEquals(9, chunks.size)
        val total = chunks.sumOf { it.durationMs }
        // Eight 400 ms overlaps are replayed across boundaries while the
        // transcript cut cadence stays at every 3 s of new audio.
        assertTrue("total=$total", total in 28_000..28_400)
        assertTrue(chunks.dropLast(1).all { it.reason == AudioSegmenter.FlushReason.MAX_DURATION })
        assertEquals(AudioSegmenter.FlushReason.SESSION_STOP, chunks.last().reason)
        assertTrue(chunks[0].durationMs in 3_000..3_060)
        assertTrue(chunks.subList(1, 8).all { it.durationMs in 3_350..3_460 })
        assertTrue(chunks.last().durationMs in 1_350..1_450)
        assertEquals(0, segmenter.pendingLengthSamples)
    }

    @Test
    fun sixtySecondContinuousStreamStaysBounded() {
        val segmenter = AudioSegmenter()
        val frame = sine(frameLen)
        val chunks = ArrayList<AudioSegmenter.AudioChunk>()
        var maxPending = 0
        repeat(60_000 / AudioSegmenter.FRAME_MS) {
            segmenter.pushFrame(frame, 1f)?.let { chunks.add(it) }
            maxPending = maxOf(maxPending, segmenter.pendingLengthSamples)
        }
        segmenter.flushSessionStop()?.let { chunks.add(it) }
        assertTrue("chunks=${chunks.size}", chunks.size in 20..23)
        assertTrue(
            "maxPending=$maxPending",
            maxPending <= AudioSegmenter.HARD_CUT_MS * sampleRate / 1000 +
                AudioSegmenter.OVERLAP_SAMPLES + frameLen
        )
        assertTrue(chunks.all { it.isForcedCut })
        assertEquals(0, segmenter.pendingLengthSamples)
    }

    @Test
    fun fiveShortSentencesSplitOnNaturalPauses() {
        val segmenter = AudioSegmenter()
        val speech = sine(frameLen)
        val silence = FloatArray(frameLen)
        val chunks = ArrayList<AudioSegmenter.AudioChunk>()
        repeat(5) {
            repeat(2_000 / AudioSegmenter.FRAME_MS) {
                segmenter.pushFrame(speech, 0.9f)?.let { c -> chunks.add(c) }
            }
            repeat(AudioSegmenter.VAD_PAUSE_MS / AudioSegmenter.FRAME_MS) {
                segmenter.pushFrame(silence, 0f)?.let { c -> chunks.add(c) }
            }
        }
        segmenter.flushSessionStop()?.let { chunks.add(it) }
        assertEquals(5, chunks.size)
        assertTrue(chunks.all { it.reason == AudioSegmenter.FlushReason.VAD_PAUSE })
        assertTrue(chunks.all { !it.isForcedCut })
        // 2 s speech + the 400 ms hangover kept after the last voiced frame.
        assertTrue(chunks.all { it.durationMs in 2_300..2_500 })
    }

    @Test
    fun sessionFuseRollsOverWithoutStoppingCapture() {
        val segmenter = AudioSegmenter()
        segmenter.setMaxSessionMs(1_000L)
        val frame = sine(frameLen)
        val chunks = ArrayList<AudioSegmenter.AudioChunk>()
        repeat(200) {
            segmenter.pushFrame(frame, 1f)?.let { chunks.add(it) }
        }
        assertTrue(segmenter.isSessionLimitReached)
        assertTrue("chunks=${chunks.size}", chunks.size >= 4)
        assertTrue(chunks.all { it.reason == AudioSegmenter.FlushReason.MAX_DURATION })
        val accepted = chunks.sumOf { it.pcm.size }
        assertTrue("accepted=$accepted", accepted > sampleRate * 4)
        // Keep speaking past the 180 s-style fuse: audio must still be sliced.
        repeat(100) {
            segmenter.pushFrame(frame, 1f)?.let { chunks.add(it) }
        }
        assertTrue("chunks=${chunks.size}", chunks.size >= 6)
        assertTrue(segmenter.pendingLengthSamples > 0)
    }

    @Test
    fun overlapOnlyTailAfterForcedCutIsDiscarded() {
        val segmenter = AudioSegmenter()
        val speech = sine(frameLen)
        val silence = FloatArray(frameLen)
        var forced: AudioSegmenter.AudioChunk? = null
        for (i in 0 until AudioSegmenter.HARD_CUT_MS / AudioSegmenter.FRAME_MS + 1) {
            forced = segmenter.pushFrame(speech, 1f)
            if (forced != null) break
        }
        assertNotNull(forced)
        assertEquals(AudioSegmenter.OVERLAP_SAMPLES, segmenter.pendingLengthSamples)
        // Trailing silence after the forced cut must not flush the replayed
        // overlap as a duplicate segment.
        for (i in 0 until 50) {
            assertNull(segmenter.pushFrame(silence, 0f))
        }
        assertNull(segmenter.flushSessionStop())
        assertEquals(0, segmenter.pendingLengthSamples)
    }

    @Test
    fun trailingWeakSpeechAfterLastVoicedFrameIsKept() {
        val segmenter = AudioSegmenter()
        val speech = sine(frameLen)
        val weak = sine(frameLen, amplitude = 0.05f)
        // 1 s voiced speech followed by 3 weak frames classified as silence.
        for (i in 0 until 50) segmenter.pushFrame(speech, 1f)
        for (i in 0 until 3) segmenter.pushFrame(weak, 0f)
        val chunk = segmenter.flushSessionStop()
        assertNotNull(chunk)
        chunk!!
        // The weak tail must be included (not truncated at the last voiced sample).
        assertTrue(chunk.pcm.size > sampleRate)
        assertEquals(sampleRate + 3 * frameLen, chunk.pcm.size)
    }

    @Test
    fun sessionStopKeepsLongWeakTailBeyondHangover() {
        val segmenter = AudioSegmenter()
        val speech = sine(frameLen)
        val weak = sine(frameLen, amplitude = 0.05f)
        // 1 s voiced speech followed by 30 weak frames (600 ms) all classified
        // as non-speech: releasing the key must still keep every weak frame.
        for (i in 0 until 50) segmenter.pushFrame(speech, 1f)
        for (i in 0 until 30) segmenter.pushFrame(weak, 0f)
        val chunk = segmenter.flushSessionStop()
        assertNotNull(chunk)
        chunk!!
        assertEquals(sampleRate + 30 * frameLen, chunk.pcm.size)
    }

    @Test
    fun trailingSilenceAfterPauseDoesNotProduceEmptyChunk() {
        val segmenter = AudioSegmenter()
        val speech = sine(frameLen)
        val silence = FloatArray(frameLen)
        var paused = false
        for (i in 0 until 100) {
            if (segmenter.pushFrame(speech, 0.9f) != null) paused = true
        }
        for (i in 0 until 200) {
            val out = segmenter.pushFrame(silence, 0f)
            if (out != null) {
                assertEquals(AudioSegmenter.FlushReason.VAD_PAUSE, out.reason)
                paused = true
                break
            }
        }
        assertTrue(paused)
        for (i in 0 until 20) segmenter.pushFrame(silence, 0f)
        assertNull(segmenter.flushSessionStop())
    }
}
