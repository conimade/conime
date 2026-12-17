package com.conime.ime

import android.app.Activity
import android.graphics.Bitmap
import android.graphics.Canvas
import android.os.Bundle
import android.os.Debug
import android.util.Log
import android.view.View
import com.conime.ime.input.ZhuyinEngine
import com.conime.ime.keyboard.Key
import com.conime.ime.keyboard.KeyboardHost
import com.conime.ime.keyboard.KeyboardLayout
import com.conime.ime.keyboard.KeyRow
import java.util.Locale

/**
 * Debug-only microbenchmark. Not part of the release APK.
 *
 * Run:
 *   adb shell am start -n com.conime.ime/.BenchmarkActivity
 *   adb logcat -d -s ConimeBench:I
 */
class BenchmarkActivity : Activity() {

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        Thread {
            try {
                runEngineBenchmark()
                runOnUiThread { runRenderBenchmark() }
            } catch (t: Throwable) {
                Log.e(TAG, "benchmark failed", t)
                finish()
            }
        }.start()
    }

    private fun runEngineBenchmark() {
        val buffers = listOf(
            "ㄏㄟ", "ㄐㄧ", "ㄕ", "ㄕˇ", "ㄏㄡˋ", "ㄈㄚ", "ㄐㄧㄚ",
            "ㄓ", "ㄔ", "ㄗ", "ㄘ", "ㄙ", "ㄧ", "ㄨ", "ㄩ",
            "ㄚ", "ㄛ", "ㄜ", "ㄝ", "ㄞ"
        )
        val coldStart = System.nanoTime()
        val engine = ZhuyinEngine(this, "zhuyin.txt")
        engine.setLearningEnabled(false)
        val first = engine.candidates(buffers.first())
        val coldMs = (System.nanoTime() - coldStart) / 1_000_000.0
        Log.i(TAG, "engine.cold ms=" + fmt(coldMs) + " first=" + first.size)

        for (mode in ScriptMode.values()) {
            engine.setScriptMode(mode)
            var total = 0L
            var count = 0
            var worst = 0L
            for (buffer in buffers) {
                engine.setScriptMode(if (mode == ScriptMode.TRADITIONAL) ScriptMode.SIMPLIFIED else ScriptMode.TRADITIONAL)
                engine.setScriptMode(mode)
                val start = System.nanoTime()
                val result = engine.candidates(buffer)
                val elapsed = System.nanoTime() - start
                total += elapsed
                count += result.size
                if (elapsed > worst) worst = elapsed
            }
            Log.i(
                TAG,
                "engine.mode " + mode.name +
                    " total=" + fmt(total / 1_000_000.0) + "ms" +
                    " avg=" + fmt(total / 1_000_000.0 / buffers.size) + "ms" +
                    " worst=" + fmt(worst / 1_000_000.0) + "ms" +
                    " candidates=" + count
            )
        }

        engine.setScriptMode(ScriptMode.TRADITIONAL_TO_SIMPLIFIED)
        val sample = "後來麵乾幹發髮𨭆"
        val start = System.nanoTime()
        var converted = ""
        repeat(20_000) { converted = engine.toOutput(sample) }
        val convertMs = (System.nanoTime() - start) / 1_000_000.0
        Log.i(TAG, "engine.toOutput 20000x=" + fmt(convertMs) + "ms out=" + converted)

        val info = Debug.MemoryInfo()
        Debug.getMemoryInfo(info)
        Log.i(TAG, "memory.pss=" + info.totalPss + "KB")

        runGlyphBenchmark()
    }

    private fun runGlyphBenchmark() {
        val all = LinkedHashSet<Int>()
        assets.open("zhuyin.txt").bufferedReader().useLines { lines ->
            lines.forEach { raw ->
                val tab = raw.indexOf('\t')
                if (tab <= 0) return@forEach
                var i = tab + 1
                while (i < raw.length) {
                    val cp = raw.codePointAt(i)
                    all.add(cp)
                    i += Character.charCount(cp)
                }
            }
        }
        val bmp = all.filter { it <= 0xFFFF }.take(1000)
        val nonBmp = all.filter { it > 0xFFFF }.take(1000)
        for ((name, points) in listOf("bmp" to bmp, "nonbmp" to nonBmp)) {
            val paint = android.graphics.Paint()
            val samples = points.map { String(Character.toChars(it)) }
            var supported = 0
            var start = System.nanoTime()
            for (text in samples) if (paint.hasGlyph(text)) supported++
            val first = (System.nanoTime() - start) / 1_000_000.0
            start = System.nanoTime()
            for (text in samples) if (paint.hasGlyph(text)) supported++
            val second = (System.nanoTime() - start) / 1_000_000.0
            Log.i(TAG, "glyph." + name + ".1000 first=" + fmt(first) + "ms second=" + fmt(second) + "ms supported=" + supported)
        }
    }

    private fun runRenderBenchmark() {
        val width = resources.displayMetrics.widthPixels
        val height = resources.displayMetrics.heightPixels
        val host = KeyboardHost(this, object : KeyboardHost.Listener {
            override fun onKey(key: Key) = Unit
            override fun onLongPress(key: Key) = Unit
            override fun onLongPressEnd(key: Key) = Unit
            override fun onPageSwipe(delta: Int) = Unit
            override fun onCandidate(index: Int) = Unit
            override fun onModeChipTap() = Unit
            override fun onVoiceHoldStart() = Unit
            override fun onVoiceHoldEnd() = Unit
        })
        host.setLayout(KeyboardLayout(listOf(KeyRow(listOf(Key("empty"))))))
        val candidates = (0 until 500).map { String(Character.toChars(0x4E00 + it)) }
        val bitmap = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
        val canvas = Canvas(bitmap)
        val measureSpecW = View.MeasureSpec.makeMeasureSpec(width, View.MeasureSpec.EXACTLY)
        val measureSpecH = View.MeasureSpec.makeMeasureSpec(height, View.MeasureSpec.AT_MOST)

        fun drawOnce(): Long {
            val start = System.nanoTime()
            host.measure(measureSpecW, measureSpecH)
            host.layout(0, 0, width, host.measuredHeight)
            host.draw(canvas)
            return System.nanoTime() - start
        }

        drawOnce()
        var start = System.nanoTime()
        repeat(200) { host.setCandidates(candidates) }
        Log.i(TAG, "render.setCandidates 200x=" + fmt((System.nanoTime() - start) / 1_000_000.0) + "ms")

        start = System.nanoTime()
        repeat(200) { drawOnce() }
        Log.i(TAG, "render.strip 200x=" + fmt((System.nanoTime() - start) / 1_000_000.0) + "ms")

        val toggle = KeyboardHost::class.java.getDeclaredMethod("togglePanel", Boolean::class.javaPrimitiveType)
        toggle.isAccessible = true
        toggle.invoke(host, true)
        drawOnce()
        start = System.nanoTime()
        repeat(100) {
            toggle.invoke(host, false)
            toggle.invoke(host, true)
            drawOnce()
        }
        Log.i(TAG, "render.panel 100x=" + fmt((System.nanoTime() - start) / 1_000_000.0) + "ms")
        finish()
    }

    private fun fmt(value: Double): String = String.format(Locale.US, "%.3f", value)

    companion object {
        private const val TAG = "ConimeBench"
    }
}
