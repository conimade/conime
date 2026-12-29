package com.conime.ime

import android.app.Activity
import android.os.Bundle
import android.util.Log
import com.conime.ime.input.EnglishEngine
import com.conime.ime.input.LegacyEnglishEngine
import com.conime.ime.input.LegacyZhuyinEngine
import com.conime.ime.input.ZhuyinEngine
import com.conime.ime.voice.AudioSegmenter
import com.conime.ime.voice.VoiceS2T
import com.conime.ime.voice.VoiceText
import java.util.Locale
import kotlin.math.PI
import kotlin.math.sin

/** Debug-only differential check: native core vs frozen Kotlin v1.1.0 engine. */
class SelfTestActivity : Activity() {

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        Thread {
            try {
                run()
            } catch (t: Throwable) {
                Log.e(TAG, "self test crashed", t)
            }
            finish()
        }.start()
    }

    private var checks = 0L
    private var failures = 0L
    private val started = System.nanoTime()

    private fun fail(message: String) {
        failures++
        if (failures <= 20) Log.e(TAG, "MISMATCH $message")
    }

    private fun run() {
        testZhuyinPrefixes()
        testZhuyinConversion()
        testEnglish()
        testVoiceSegmentation()
        testVoiceForcedCutAndScriptModes()
        val ms = (System.nanoTime() - started) / 1_000_000.0
        Log.i(TAG, "done checks=$checks failures=$failures ms=" + String.format(Locale.US, "%.1f", ms))
    }

    private fun testZhuyinPrefixes() {
        val keys = ArrayList<String>()
        val prefixes = LinkedHashSet<String>()
        assets.open("zhuyin.txt").bufferedReader().useLines { lines ->
            lines.forEach { raw ->
                if (raw.isEmpty() || raw.startsWith("#")) return@forEach
                val tab = raw.indexOf('\t')
                if (tab <= 0) return@forEach
                val key = raw.substring(0, tab)
                keys.add(key)
                for (index in 1..key.length) prefixes.add(key.substring(0, index))
            }
        }
        val legacy = LegacyZhuyinEngine(this, "zhuyin.txt")
        val native = ZhuyinEngine(this, "zhuyin.txt")
        legacy.setLearningEnabled(false)
        native.setLearningEnabled(false)
        legacy.ensureLoaded()
        native.ensureLoaded()

        val samples = LinkedHashSet<String>()
        for (prefix in prefixes) if (prefix.codePointCount(0, prefix.length) == 1) samples.add(prefix)
        val list = prefixes.toList()
        var seed = 20261217L
        while (samples.size < 260) {
            seed = (seed * 1103515245L + 12345L) and 0x7FFFFFFFL
            samples.add(list[(seed ushr 8).toInt() % list.size])
        }
        for (key in keys) if (key.length >= 3) samples.add(key)

        for (mode in ScriptMode.values()) {
            legacy.setScriptMode(mode)
            native.setScriptMode(mode)
            for (prefix in samples) {
                checks++
                val expected = legacy.candidates(prefix)
                val rawActual = native.candidates(prefix)
                // 冷启动字形预热完成前，candidates() 只同步过滤候选条前 10 项，
                // 其余候选由展开面板/翻页按需过滤；差分测试按完整过滤结果比对。
                val actual = native.filterGlyphs(rawActual, 0, rawActual.size) ?: rawActual
                if (expected != actual) {
                    fail("prefix mode=" + mode.name + " prefix=" + prefix +
                        " expected=" + expected.size + ":" + expected.take(8) +
                        " actual=" + actual.size + ":" + actual.take(8))
                }
                checks++
                if (legacy.isPrefix(prefix) != native.isPrefix(prefix)) {
                    fail("isPrefix prefix=" + prefix)
                }
            }
        }
        val probes = listOf("", "ㄅ", "ㄅㄅ", "x", "abc", "ㄓㄨㄥ", "ㄓㄨㄥˊ")
        for (probe in probes) {
            checks++
            if (legacy.isPrefix(probe) != native.isPrefix(probe)) fail("isPrefix probe=" + probe)
        }
        Log.i(TAG, "zhuyin prefixes=" + samples.size + " keys=" + keys.size +
            " checks=$checks failures=$failures")
    }

    private fun testZhuyinConversion() {
        val legacy = LegacyZhuyinEngine(this, "zhuyin.txt")
        val native = ZhuyinEngine(this, "zhuyin.txt")
        legacy.ensureLoaded()
        native.ensureLoaded()
        val samples = ArrayList<String>()
        samples.add("後來麵乾幹發髮𨭆abc123")
        samples.add("")
        for (name in listOf("script_s2t.txt", "script_t2s.txt")) {
            assets.open(name).bufferedReader().useLines { lines ->
                val sb = StringBuilder()
                lines.forEach { raw ->
                    if (raw.isEmpty() || raw.startsWith("#")) return@forEach
                    val tab = raw.indexOf('\t')
                    if (tab <= 0 || tab + 1 >= raw.length) return@forEach
                    samples.add(raw.substring(0, 1))
                    samples.add(raw.substring(tab + 1, tab + 2))
                    sb.append(raw.substring(tab + 1, tab + 2))
                    if (sb.length >= 64) {
                        samples.add(sb.toString())
                        sb.setLength(0)
                    }
                }
                if (sb.isNotEmpty()) samples.add(sb.toString())
            }
        }
        assets.open("script_chars.txt").bufferedReader().useLines { lines ->
            var chunk = StringBuilder()
            lines.forEach { raw ->
                if (raw.isEmpty() || raw.startsWith("#")) return@forEach
                val tab = raw.indexOf('\t')
                if (tab <= 0) return@forEach
                val chars = raw.substring(tab + 1)
                var i = 0
                while (i < chars.length) {
                    val cp = chars.codePointAt(i)
                    chunk.appendCodePoint(cp)
                    i += Character.charCount(cp)
                    if (chunk.length >= 100) {
                        samples.add(chunk.toString())
                        chunk = StringBuilder()
                    }
                }
                if (chunk.isNotEmpty()) {
                    samples.add(chunk.toString())
                    chunk = StringBuilder()
                }
            }
        }
        for (mode in ScriptMode.values()) {
            legacy.setScriptMode(mode)
            native.setScriptMode(mode)
            for (sample in samples) {
                checks++
                val expected = legacy.toOutput(sample)
                val actual = native.toOutput(sample)
                if (expected != actual) {
                    fail("toOutput mode=" + mode.name + " sample=" + sample.take(20) +
                        " expected=" + expected.take(20) + " actual=" + actual.take(20))
                }
            }
        }
        Log.i(TAG, "conversion samples=" + samples.size + " checks=$checks failures=$failures")
    }

    private fun testEnglish() {
        val legacy = LegacyEnglishEngine(this)
        val native = EnglishEngine(this)
        legacy.ensureLoaded()
        native.ensureLoaded()
        val words = ArrayList<String>()
        assets.open("english_words.txt").bufferedReader().useLines { lines ->
            lines.forEach { raw -> if (raw.isNotBlank()) words.add(raw.trim()) }
        }
        val prefixes = LinkedHashSet<String>()
        for (word in words) {
            if (word.isEmpty()) continue
            prefixes.add(word.substring(0, 1))
            if (word.length > 1) prefixes.add(word.substring(0, 2))
            if (word.length > 3) prefixes.add(word.substring(0, 3))
        }
        var count = 0
        for (prefix in prefixes) {
            checks++
            count++
            val expected = legacy.suggestions(prefix)
            val actual = native.suggestions(prefix)
            if (expected != actual) {
                fail("english prefix=" + prefix + " expected=" + expected + " actual=" + actual)
            }
            if (count > 800) break
        }
        Log.i(TAG, "english words=" + words.size + " perms=" + count +
            " checks=$checks failures=$failures")
    }

    private fun testVoiceSegmentation() {
        val rate = AudioSegmenter.VOICE_SAMPLE_RATE
        val frameLen = rate * AudioSegmenter.FRAME_MS / 1000
        fun sine(length: Int): FloatArray = FloatArray(length) { i ->
            (sin(2.0 * PI * 200.0 * i / rate) * 0.3).toFloat()
        }

        checks++
        if (AudioSegmenter.MAX_SEGMENT_SAMPLES != 160_000) {
            fail("voice max segment samples=${AudioSegmenter.MAX_SEGMENT_SAMPLES}")
        }
        checks++
        if (AudioSegmenter.OVERLAP_SAMPLES != 2_400 || AudioSegmenter.VAD_PAUSE_MS != 700 ||
            AudioSegmenter.SOFT_CUT_START_MS != 9_000 || AudioSegmenter.HARD_CUT_MS != 10_500
        ) {
            fail("voice segmenter constants mismatch")
        }

        // Energy valley detection inside the 9.0–10.5 s search window.
        val valleyPcm = sine(rate * 11)
        val valleyStart = rate * 985 / 100
        val valleyLen = rate * 100 / 1000
        for (i in valleyStart until valleyStart + valleyLen) valleyPcm[i] = 0f
        val valley = AudioSegmenter.findEnergyValley(valleyPcm, rate, 9_000, 10_500)
        checks++
        if (valley < valleyStart || valley >= valleyStart + valleyLen) {
            fail("voice energy valley=$valley expected $valleyStart..${valleyStart + valleyLen}")
        }

        // Hard cut at 10.5 s keeps exactly 150 ms overlap.
        val hard = AudioSegmenter()
        val speechFrame = sine(frameLen)
        var hardChunk: AudioSegmenter.AudioChunk? = null
        repeat(AudioSegmenter.HARD_CUT_MS / AudioSegmenter.FRAME_MS + 1) {
            if (hardChunk == null) hardChunk = hard.pushFrame(speechFrame, 1f)
        }
        checks++
        val hc = hardChunk
        if (hc == null || hc.reason != AudioSegmenter.FlushReason.MAX_DURATION ||
            !hc.isForcedCut || hard.pendingLengthSamples != 2_400 ||
            hc.pcm.size != 168_000
        ) {
            fail("voice hard cut reason/overlap mismatch")
        }

        // Natural 700 ms pause flush.
        val pause = AudioSegmenter()
        repeat(100) { pause.pushFrame(speechFrame, 0.9f) }
        var pauseChunk: AudioSegmenter.AudioChunk? = null
        val silenceFrame = FloatArray(frameLen)
        for (i in 0 until 40) {
            if (pauseChunk == null) pauseChunk = pause.pushFrame(silenceFrame, 0f)
        }
        checks++
        val pc = pauseChunk
        if (pc == null || pc.reason != AudioSegmenter.FlushReason.VAD_PAUSE || pc.isForcedCut) {
            fail("voice natural pause flush mismatch")
        }

        // A 25 s continuous stream yields two 10.5 s cuts plus a ~4.15 s tail.
        val stream = AudioSegmenter()
        val chunks = ArrayList<AudioSegmenter.AudioChunk>()
        repeat(25_000 / AudioSegmenter.FRAME_MS) {
            stream.pushFrame(speechFrame, 1f)?.let { chunks.add(it) }
        }
        stream.flushSessionStop()?.let { chunks.add(it) }
        checks++
        if (chunks.size != 3) fail("voice 25s chunks=${chunks.size}")
        checks++
        if (chunks.isNotEmpty() && (chunks[0].reason != AudioSegmenter.FlushReason.MAX_DURATION ||
                chunks[0].durationMs !in 10_500..10_560)
        ) {
            fail("voice 25s first chunk=${chunks[0].durationMs}ms")
        }
        checks++
        if (chunks.isNotEmpty() && (chunks.last().reason != AudioSegmenter.FlushReason.SESSION_STOP ||
                chunks.last().durationMs !in 4_100..4_200)
        ) {
            fail("voice 25s last chunk=${chunks.last().durationMs}ms")
        }
        Log.i(TAG, "voice segmentation checks=$checks failures=$failures")
    }

    private fun testVoiceForcedCutAndScriptModes() {
        val s2t = VoiceS2T(this)
        val natural = VoiceText.filterSegment("你好。", true, false)
        val forced = VoiceText.filterSegment("你好。", true, true)
        checks++
        if (natural != "你好。") fail("voice natural punctuation='$natural'")
        checks++
        if (forced != "你好") fail("voice forced cut punctuation='$forced'")
        checks++
        if (VoiceText.filterSegment("Hello world!", false, true) != "Hello world") {
            fail("voice forced cut english punctuation")
        }
        checks++
        if (VoiceText.filterSegment("我想说的是，", true, true) != "我想说的是，") {
            fail("voice forced cut should preserve comma")
        }
        checks++
        if (VoiceText.mergeOverlap("今天天气真不错", "不错，我们出去走走") != "我们出去走走") {
            fail("voice overlap dedup mismatch")
        }
        checks++
        if (VoiceText.mergeOverlap("今天天气", "明天去") != "明天去") {
            fail("voice overlap dedup changed non-overlap text")
        }

        // Segment output consistency across the four script modes.
        val rawNatural = "我觉得明天可以去公园。"
        val rawForced = "我觉得明天可以去公园！"
        for (mode in ScriptMode.values()) {
            val cleaned = VoiceText.filterSegment(rawNatural, true, false)
            val out = if (mode.outputTraditional) s2t.convert(cleaned) else cleaned
            val expected = if (mode.outputTraditional) "我覺得明天可以去公園。" else "我觉得明天可以去公园。"
            checks++
            if (out != expected) {
                fail("voice script mode=${mode.name} natural='$out' expected='$expected'")
            }
            val cleanedForced = VoiceText.filterSegment(rawForced, true, true)
            val outForced = if (mode.outputTraditional) s2t.convert(cleanedForced) else cleanedForced
            val expectedForced = if (mode.outputTraditional) "我覺得明天可以去公園" else "我觉得明天可以去公园"
            checks++
            if (outForced != expectedForced) {
                fail("voice script mode=${mode.name} forced='$outForced' expected='$expectedForced'")
            }
        }
        Log.i(TAG, "voice forced-cut/script checks=$checks failures=$failures")
    }

    companion object {
        private const val TAG = "ConimeSelfTest"
    }
}
