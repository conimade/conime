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
    private val rawCache = LinkedHashMap<String, List<String>>()
    private val cache = LinkedHashMap<String, List<String>>()
    private val learned = LinkedHashMap<String, MutableList<String>>()
    private val learnedLock = Any()
    private val prefs = context.getSharedPreferences("zhuyin_learned_$assetName", Context.MODE_PRIVATE)
    private val saver = DebouncedPrefsWriter.forPrefs(prefs, "data") {
        synchronized(learnedLock) {
            learned.entries.joinToString("\n") { (key, chars) ->
                key + "\t" + chars.joinToString("")
            }
        }
    }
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
        if (!nativeReady) return emptyList()

        // Before the background glyph prewarm finishes, only synchronously
        // check the handful of candidates visible in the strip; the rest are
        // checked lazily when the expanded panel or a later page shows them.
        if (GlyphCache.isPrewarmComplete()) {
            cache[buffer]?.let { return it }
            val raw = rawCandidates(buffer)
            val result = ArrayList<String>(raw.size)
            for (text in raw) {
                if (hasGlyphText(text)) result.add(text)
            }
            putLimited(cache, buffer, result)
            return result
        }

        val raw = rawCandidates(buffer)
        val result = ArrayList<String>(raw.size)
        for (index in raw.indices) {
            val text = raw[index]
            // Skip anything the system font cannot draw, otherwise the panel
            // ends up full of tofu boxes (common for Ext-B chars).
            if (index < COLD_STRIP_LIMIT && !hasGlyphText(text)) continue
            result.add(text)
        }
        return result
    }

    private fun rawCandidates(buffer: String): List<String> {
        rawCache[buffer]?.let { return it }
        val points = NativeCore.candidates(buffer, scriptMode.displayTraditional)
        val raw = ArrayList<String>(points.size)
        for (codePoint in points) {
            raw.add(String(Character.toChars(codePoint)))
        }
        putLimited(rawCache, buffer, raw)
        return raw
    }

    /**
     * Lazily filters a visible page [start, end) of [items] through the glyph
     * cache. Returns null when every checked candidate has a glyph, otherwise
     * the updated candidate list with unsupported entries removed.
     */
    fun filterGlyphs(items: List<String>, start: Int, end: Int): List<String>? {
        if (!nativeReady) return null
        val from = start.coerceIn(0, items.size)
        val to = end.coerceIn(from, items.size)
        if (from == to) return null
        var result: ArrayList<String>? = null
        for (index in items.indices) {
            val text = items[index]
            if (index in from until to && !hasGlyphText(text)) {
                if (result == null) {
                    result = ArrayList(items.size)
                    for (kept in 0 until index) result.add(items[kept])
                }
                continue
            }
            result?.add(text)
        }
        return result
    }

    private fun <T> putLimited(target: LinkedHashMap<String, T>, key: String, value: T) {
        if (target.size > 64) target.clear()
        target[key] = value
    }

    private fun hasGlyphText(text: String): Boolean {
        var index = 0
        while (index < text.length) {
            val codePoint = text.codePointAt(index)
            if (!hasGlyph(codePoint)) return false
            index += Character.charCount(codePoint)
        }
        return true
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
        synchronized(learnedLock) {
            val list = learned.getOrPut(symbols) { mutableListOf() }
            list.remove(chosen)
            list.add(0, chosen)
            while (list.size > 6) list.removeAt(list.size - 1)
        }
        // Only touch memory on the selection hot path; the debounced writer
        // serialises and persists a snapshot in the background.
        saver.markDirty()
        if (nativeReady) NativeCore.learn(buffer, chosen.codePointAt(0))
        clearCaches()
    }

    /** Persist pending learning changes asynchronously (keyboard hidden). */
    fun flushAsync() = saver.flush()

    /** Persist pending learning changes and release the writer thread. */
    fun flushAndShutdown() = saver.flushAndShutdown()

    private fun clearCaches() {
        rawCache.clear()
        cache.clear()
    }

    /** Turning this off keeps existing history but stops it affecting ranking. */
    fun setLearningEnabled(enabled: Boolean) {
        if (learningEnabled == enabled) return
        learningEnabled = enabled
        if (loaded && nativeReady) NativeCore.setLearningEnabled(enabled)
        clearCaches()
    }

    fun setScriptMode(mode: ScriptMode) {
        if (scriptMode == mode) return
        scriptMode = mode
        clearCaches()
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
        private const val COLD_STRIP_LIMIT = 10
    }
}
