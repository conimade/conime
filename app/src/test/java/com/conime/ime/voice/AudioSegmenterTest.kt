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
        val pcm = sine(sampleRate * 10)
        val valleyStart = sampleRate * 95 / 10 // 9.5 s
        val valleyLen = sampleRate * 100 / 1000 // 100 ms
        for (i in valleyStart until valleyStart + valleyLen) pcm[i] = 0f
        val index = AudioSegmenter.findEnergyValley(pcm, sampleRate, 9_000, 10_200)
        assertTrue("index=$index", index >= valleyStart && index < valleyStart + valleyLen)
    }

    @Test
    fun energyValleyOnPureSineStaysInsideSearchWindow() {
        val pcm = sine(sampleRate * 10)
        val index = AudioSegmenter.findEnergyValley(pcm, sampleRate, 9_000, 10_000)
        assertTrue(index >= sampleRate * 9)
        assertTrue(index < sampleRate * 10)
        assertEquals(0, (index - sampleRate * 9) % frameLen)
    }

    @Test
    fun constantsMatchSpec() {
        assertEquals(160_000, AudioSegmenter.MAX_SEGMENT_SAMPLES)
        assertEquals(2_400, AudioSegmenter.OVERLAP_SAMPLES)
        assertEquals(700, AudioSegmenter.VAD_PAUSE_MS)
    }

    @Test
    fun hardCutKeepsExact150msOverlap() {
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
        assertTrue(chunk.pcm.size >= sampleRate * 10)
        val pending = segmenter.pendingPcm()
        val tail = chunk.pcm.copyOfRange(chunk.pcm.size - AudioSegmenter.OVERLAP_SAMPLES, chunk.pcm.size)
        assertTrue(pending.contentEquals(tail))
    }

    @Test
    fun softCutPrefersLowEnergyValley() {
        val segmenter = AudioSegmenter()
        var chunk: AudioSegmenter.AudioChunk? = null
        for (index in 0 until 600) {
            val quiet = index in 450 until 460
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
        for (index in 0 until 40) {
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
    fun twentyFiveSecondStreamYieldsThreeChunks() {
        val segmenter = AudioSegmenter()
        val frame = sine(frameLen)
        val chunks = ArrayList<AudioSegmenter.AudioChunk>()
        repeat(25_000 / AudioSegmenter.FRAME_MS) {
            segmenter.pushFrame(frame, 1f)?.let { chunks.add(it) }
        }
        segmenter.flushSessionStop()?.let { chunks.add(it) }
        assertEquals(3, chunks.size)
        val total = chunks.sumOf { it.durationMs }
        assertTrue("total=$total", total in 24_600..25_600)
        assertEquals(AudioSegmenter.FlushReason.MAX_DURATION, chunks[0].reason)
        assertEquals(AudioSegmenter.FlushReason.MAX_DURATION, chunks[1].reason)
        assertEquals(AudioSegmenter.FlushReason.SESSION_STOP, chunks[2].reason)
        assertTrue(chunks[0].durationMs in 10_000..10_600)
        assertTrue(chunks[2].durationMs in 3_000..5_000)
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
        assertTrue("chunks=${chunks.size}", chunks.size in 6..7)
        assertTrue("maxPending=$maxPending", maxPending <= 10_500 * sampleRate / 1000 + frameLen)
        assertTrue(chunks.dropLast(1).all { it.isForcedCut })
        assertEquals(AudioSegmenter.FlushReason.SESSION_STOP, chunks.last().reason)
        assertEquals(0, segmenter.pendingLengthSamples)
    }

    @Test
    fun fiveShortSentencesSplitOnNaturalPauses() {
        val segmenter = AudioSegmenter()
        val speech = sine(frameLen)
        val silence = FloatArray(frameLen)
        val chunks = ArrayList<AudioSegmenter.AudioChunk>()
        repeat(5) {
            repeat(3_000 / AudioSegmenter.FRAME_MS) {
                segmenter.pushFrame(speech, 0.9f)?.let { c -> chunks.add(c) }
            }
            repeat(800 / AudioSegmenter.FRAME_MS) {
                segmenter.pushFrame(silence, 0f)?.let { c -> chunks.add(c) }
            }
        }
        segmenter.flushSessionStop()?.let { chunks.add(it) }
        assertEquals(5, chunks.size)
        assertTrue(chunks.all { it.reason == AudioSegmenter.FlushReason.VAD_PAUSE })
        assertTrue(chunks.all { !it.isForcedCut })
        assertTrue(chunks.all { it.durationMs in 2_900..3_100 })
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
    fun trailingSilenceAfterPauseDoesNotProduceEmptyChunk() {
        val segmenter = AudioSegmenter()
        val speech = sine(frameLen)
        val silence = FloatArray(frameLen)
        var paused = false
        for (i in 0 until 100) {
            if (segmenter.pushFrame(speech, 0.9f) != null) paused = true
        }
        for (i in 0 until 40) {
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
