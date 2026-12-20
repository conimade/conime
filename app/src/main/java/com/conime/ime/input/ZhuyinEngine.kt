package com.conime.ime.input

import android.content.Context
import com.conime.ime.ScriptMode
import com.conime.ime.keyboard.KeyLayouts

/**
 * Zhuyin candidate engine backed by the Rust native core.
 *
 * The packed dictionary in [conime_core.bin] is mmapped straight from the APK.
 * Native code performs prefix matching, script filtering, ranking, learning
 * boosts and script conversion; Kotlin only checks glyph availability and
 * builds the final candidate strings.
 *
 * Characters are handled as Unicode code points (not UTF-16 units) and ones the
 * device font cannot draw are skipped, so the candidate panel never shows split
 * surrogate "?" or hollow tofu boxes for rare Extension B characters.
 */
class ZhuyinEngine(
    private val context: Context,
    private val assetName: String
) {
    private var loaded = false
    private var nativeReady = false
    private val cache = LinkedHashMap<String, List<String>>()
    private val learned = LinkedHashMap<String, MutableList<String>>()
    private val prefs = context.getSharedPreferences("zhuyin_learned_$assetName", Context.MODE_PRIVATE)
    private var scriptMode = ScriptMode.TRADITIONAL
    private var learningEnabled = true

    fun ensureLoaded() {
        if (loaded) return
        loaded = true
        GlyphCache.initialize(context)
        nativeReady = NativeCore.ensure(context)
        if (!nativeReady) return
        prefs.getString("data", null)?.let { data ->
            for (line in data.split('\n')) {
                val tab = line.indexOf('\t')
                if (tab <= 0 || tab + 1 >= line.length) continue
                val key = line.substring(0, tab)
                val chars = line.substring(tab + 1)
                if (chars.isEmpty()) continue
                val list = ArrayList<String>(6)
                forEachCodePoint(chars) { codePoint ->
                    list.add(String(Character.toChars(codePoint)))
                }
                learned[key] = list
                NativeCore.setLearned(key, chars)
            }
        }
        NativeCore.setLearningEnabled(learningEnabled)
        GlyphCache.startPrewarm()
    }

    fun candidates(buffer: String): List<String> {
        if (buffer.isEmpty()) return emptyList()
        ensureLoaded()
        cache[buffer]?.let { return it }
        if (!nativeReady) return emptyList()

        val points = NativeCore.candidates(buffer, scriptMode.displayTraditional)
        val result = ArrayList<String>(points.size)
        for (codePoint in points) {
            // Skip anything the system font cannot draw, otherwise the panel
            // ends up full of tofu boxes (common for Ext-B chars).
            if (!hasGlyph(codePoint)) continue
            result.add(String(Character.toChars(codePoint)))
        }

        if (cache.size > 64) cache.clear()
        cache[buffer] = result
        return result
    }

    fun isPrefix(buffer: String): Boolean {
        if (buffer.isEmpty()) return false
        ensureLoaded()
        return nativeReady && NativeCore.isPrefix(buffer)
    }

    /** Visits every code point so surrogate pairs are never split apart. */
    private inline fun forEachCodePoint(text: String, action: (codePoint: Int) -> Unit) {
        var index = 0
        while (index < text.length) {
            val codePoint = text.codePointAt(index)
            action(codePoint)
            index += Character.charCount(codePoint)
        }
    }

    /** False when the device font has no glyph for this code point. */
    private fun hasGlyph(codePoint: Int): Boolean = GlyphCache.isSupported(codePoint)

    fun learn(buffer: String, chosen: String) {
        if (!learningEnabled) return
        if (buffer.isEmpty() || chosen.isEmpty()) return
        ensureLoaded()
        val symbols = buffer.trimEnd { it.toString() in KeyLayouts.TONES }
        val list = learned.getOrPut(symbols) { mutableListOf() }
        list.remove(chosen)
        list.add(0, chosen)
        while (list.size > 6) list.removeAt(list.size - 1)
        val data = learned.entries.joinToString("\n") { (key, chars) ->
            key + "\t" + chars.joinToString("")
        }
        prefs.edit().putString("data", data).apply()
        if (nativeReady) NativeCore.learn(buffer, chosen.codePointAt(0))
        cache.clear()
    }

    /** Turning this off keeps existing history but stops it affecting ranking. */
    fun setLearningEnabled(enabled: Boolean) {
        if (learningEnabled == enabled) return
        learningEnabled = enabled
        if (loaded && nativeReady) NativeCore.setLearningEnabled(enabled)
        cache.clear()
    }

    fun setScriptMode(mode: ScriptMode) {
        if (scriptMode == mode) return
        scriptMode = mode
        cache.clear()
    }

    /**
     * Convert a displayed candidate to the output script required by the mode.
     * Learning always stores the displayed text; only committed output is
     * converted. Both maps are keyed by Unicode code points so non-BMP
     * characters (e.g. 𬭶/𨭆) convert as a single character.
     */
    fun toOutput(text: String): String {
        if (text.isEmpty()) return text
        ensureLoaded()
        val direction = when {
            scriptMode.displayTraditional && !scriptMode.outputTraditional -> DIRECTION_T2S
            !scriptMode.displayTraditional && scriptMode.outputTraditional -> DIRECTION_S2T
            else -> return text
        }
        if (!nativeReady) return text
        return NativeCore.toOutput(text, direction)
    }

    companion object {
        private const val DIRECTION_S2T = 1
        private const val DIRECTION_T2S = 2
    }
}
