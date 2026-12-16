package com.conime.ime.input

import android.content.Context
import android.graphics.Paint
import com.conime.ime.ScriptMode
import com.conime.ime.keyboard.KeyLayouts

/**
 * Zhuyin candidate engine.
 *
 * The asset contains one line per (syllable + tone):
 *   ㄋㄧˇ<TAB>你尼泥擬...
 * with characters already ordered by corpus frequency. [zhuyin_order.txt] holds
 * a global character ranking so candidates coming from several tone bins can be
 * merged sensibly.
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
    private val syllables = LinkedHashMap<String, String>()
    private val prefixes = HashSet<String>()
    private val charOrder = HashMap<Int, Int>()
    private val cache = LinkedHashMap<String, List<String>>()
    private val learned = LinkedHashMap<String, MutableList<String>>()
    private val prefs = context.getSharedPreferences("zhuyin_learned_$assetName", Context.MODE_PRIVATE)
    private val glyphPaint = Paint()
    private val glyphCache = HashMap<Int, Boolean>()
    private val simplifiedChars = HashSet<Int>()
    private val traditionalChars = HashSet<Int>()
    private val s2tMap = HashMap<Int, Int>()
    private val t2sMap = HashMap<Int, Int>()
    private var scriptCharsLoaded = false
    private var scriptMode = ScriptMode.TRADITIONAL
    private var learningEnabled = true

    fun ensureLoaded() {
        if (loaded) return
        loaded = true
        try {
            context.assets.open("zhuyin_order.txt").bufferedReader().use { reader ->
                val line = reader.readLine().orEmpty()
                var rank = 0
                forEachCodePoint(line) { codePoint ->
                    charOrder[codePoint] = rank
                    rank++
                }
            }
            context.assets.open(assetName).bufferedReader().useLines { lines ->
                for (raw in lines) {
                    if (raw.isEmpty() || raw.startsWith("#")) continue
                    val tab = raw.indexOf('\t')
                    if (tab <= 0) continue
                    val key = raw.substring(0, tab)
                    val chars = raw.substring(tab + 1)
                    if (chars.isEmpty()) continue
                    syllables[key] = chars
                    for (i in 1..key.length) prefixes.add(key.substring(0, i))
                }
            }
        } catch (_: Exception) {
            // A missing asset simply means no candidates; never crash the IME.
        }
        loadScriptAssets()
        prefs.getString("data", null)?.let { data ->
            for (line in data.split('\n')) {
                val tab = line.indexOf('\t')
                if (tab <= 0) continue
                val key = line.substring(0, tab)
                val chars = line.substring(tab + 1)
                if (chars.isEmpty()) continue
                val list = mutableListOf<String>()
                forEachCodePoint(chars) { codePoint ->
                    list.add(String(Character.toChars(codePoint)))
                }
                learned[key] = list
            }
        }
    }

    fun candidates(buffer: String): List<String> {
        if (buffer.isEmpty()) return emptyList()
        ensureLoaded()
        cache[buffer]?.let { return it }

        val symbols = buffer.trimEnd { it.toString() in KeyLayouts.TONES }
        val learnedChars = if (learningEnabled) learned[symbols] else null

        // Two tiers: syllables that are exactly what was typed (only tone marks
        // may follow, e.g. ㄐㄧ / ㄐㄧˇ / ㄐㄧˋ) come first, longer syllables that
        // merely start with the buffer (ㄐㄧㄚ, ㄐㄧㄝ…) are only used when the
        // typed symbols are not a syllable yet. Otherwise typing ㄐㄧ would flood
        // the bar with 就 (ㄐㄧㄡ) / 家 (ㄐㄧㄚ) instead of jī/jí/jǐ/jì.
        val scores = LinkedHashMap<Int, Int>()
        val extended = LinkedHashMap<Int, Int>()
        for ((key, chars) in syllables) {
            if (!key.startsWith(buffer)) continue
            val target = if (onlyTonesAfter(key, buffer)) scores else extended
            // Work on code points, not UTF-16 units: supplementary-plane
            // characters (e.g. 𢖛 in ㄏㄟ) must stay a single candidate instead
            // of splitting into two lone surrogates that render as "?".
            forEachCodePoint(chars) { codePoint ->
                // Skip anything the system font cannot draw, otherwise the
                // panel ends up full of tofu boxes (common for Ext-B chars).
                if (!hasGlyph(codePoint)) return@forEachCodePoint
                if (!isDisplayChar(codePoint)) return@forEachCodePoint
                val text = String(Character.toChars(codePoint))
                val learnedIndex = learnedChars?.indexOf(text) ?: -1
                val score = when {
                    learnedIndex >= 0 -> -1000 + learnedIndex
                    else -> charOrder[codePoint] ?: 100_000
                }
                val previous = target[codePoint]
                if (previous == null || score < previous) target[codePoint] = score
            }
        }
        if (scores.isEmpty()) scores.putAll(extended)

        val result = scores.entries
            .sortedBy { it.value }
            .map { String(Character.toChars(it.key)) }

        if (cache.size > 64) cache.clear()
        cache[buffer] = result
        return result
    }

    fun isPrefix(buffer: String): Boolean {
        ensureLoaded()
        return buffer.isNotEmpty() && prefixes.contains(buffer)
    }

    /** True when [key] equals [buffer] or only adds tone marks to it. */
    private fun onlyTonesAfter(key: String, buffer: String): Boolean {
        if (key.length == buffer.length) return true
        for (index in buffer.length until key.length) {
            if (key[index].toString() !in KeyLayouts.TONES) return false
        }
        return true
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
    private fun hasGlyph(codePoint: Int): Boolean =
        glyphCache.getOrPut(codePoint) {
            glyphPaint.hasGlyph(String(Character.toChars(codePoint)))
        }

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
        cache.clear()
    }

    /** Turning this off keeps existing history but stops it affecting ranking. */
    fun setLearningEnabled(enabled: Boolean) {
        if (learningEnabled == enabled) return
        learningEnabled = enabled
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
        val map = when {
            scriptMode.displayTraditional && !scriptMode.outputTraditional -> t2sMap
            !scriptMode.displayTraditional && scriptMode.outputTraditional -> s2tMap
            else -> return text
        }
        if (map.isEmpty()) return text
        val out = StringBuilder(text.length)
        var changed = false
        var index = 0
        while (index < text.length) {
            val codePoint = text.codePointAt(index)
            val converted = map[codePoint]
            if (converted != null) {
                out.appendCodePoint(converted)
                changed = true
            } else {
                out.appendCodePoint(codePoint)
            }
            index += Character.charCount(codePoint)
        }
        return if (changed) out.toString() else text
    }

    private fun isDisplayChar(codePoint: Int): Boolean {
        if (!scriptCharsLoaded) return true
        val set = if (scriptMode.displayTraditional) traditionalChars else simplifiedChars
        return set.isEmpty() || set.contains(codePoint)
    }

    private fun loadScriptAssets() {
        try {
            context.assets.open("script_chars.txt").bufferedReader().useLines { lines ->
                for (raw in lines) {
                    if (raw.isEmpty() || raw.startsWith("#")) continue
                    val tab = raw.indexOf('\t')
                    if (tab <= 0) continue
                    val set = when (raw.substring(0, tab)) {
                        "sc" -> simplifiedChars
                        "tc" -> traditionalChars
                        else -> null
                    } ?: continue
                    forEachCodePoint(raw.substring(tab + 1)) { codePoint ->
                        set.add(codePoint)
                    }
                }
            }
            if (simplifiedChars.isNotEmpty() && traditionalChars.isNotEmpty()) {
                scriptCharsLoaded = true
            }
        } catch (_: Exception) {
            // Fall back to the legacy unfiltered list if the asset is missing.
        }
        loadCodePointMap("script_s2t.txt", s2tMap)
        loadCodePointMap("script_t2s.txt", t2sMap)
    }

    private fun loadCodePointMap(asset: String, target: HashMap<Int, Int>) {
        try {
            context.assets.open(asset).bufferedReader().useLines { lines ->
                for (raw in lines) {
                    if (raw.isEmpty() || raw.startsWith("#")) continue
                    val tab = raw.indexOf('\t')
                    if (tab <= 0 || tab + 1 >= raw.length) continue
                    target[raw.codePointAt(0)] = raw.codePointAt(tab + 1)
                }
            }
        } catch (_: Exception) {
            // A missing map simply leaves committed text unchanged.
        }
    }
}
