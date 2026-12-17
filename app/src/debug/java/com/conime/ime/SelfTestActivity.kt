package com.conime.ime

import android.app.Activity
import android.os.Bundle
import android.util.Log
import com.conime.ime.input.EnglishEngine
import com.conime.ime.input.LegacyEnglishEngine
import com.conime.ime.input.LegacyZhuyinEngine
import com.conime.ime.input.ZhuyinEngine
import java.util.Locale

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
                val actual = native.candidates(prefix)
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

    companion object {
        private const val TAG = "ConimeSelfTest"
    }
}
