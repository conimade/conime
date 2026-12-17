package com.conime.ime.input

import android.content.Context
import android.graphics.Paint
import com.conime.ime.ScriptMode
import com.conime.ime.keyboard.KeyLayouts

/** Frozen copy of the v1.1.0 Kotlin engine, used only by debug parity tests. */
class LegacyZhuyinEngine(
    private val context: Context,
    private val assetName: String
) {
    private var loaded = false
    private val syllables = LinkedHashMap<String, String>()
    private val prefixes = HashSet<String>()
    private val charOrder = HashMap<Int, Int>()
    private val cache = LinkedHashMap<String, List<String>>()
    private val learned = LinkedHashMap<String, MutableList<String>>()
    private val prefs = context.getSharedPreferences("legacy_zhuyin_test", Context.MODE_PRIVATE)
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
        }
        loadScriptAssets()
    }

    fun candidates(buffer: String): List<String> {
        if (buffer.isEmpty()) return emptyList()
        ensureLoaded()
        cache[buffer]?.let { return it }
        val symbols = buffer.trimEnd { it.toString() in KeyLayouts.TONES }
        val learnedChars = if (learningEnabled) learned[symbols] else null
        val scores = LinkedHashMap<Int, Int>()
        val extended = LinkedHashMap<Int, Int>()
        for ((key, chars) in syllables) {
            if (!key.startsWith(buffer)) continue
            val target = if (onlyTonesAfter(key, buffer)) scores else extended
            forEachCodePoint(chars) { codePoint ->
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
        val result = scores.entries.sortedBy { it.value }.map { String(Character.toChars(it.key)) }
        if (cache.size > 64) cache.clear()
        cache[buffer] = result
        return result
    }

    fun isPrefix(buffer: String): Boolean {
        ensureLoaded()
        return buffer.isNotEmpty() && prefixes.contains(buffer)
    }

    private fun onlyTonesAfter(key: String, buffer: String): Boolean {
        if (key.length == buffer.length) return true
        for (index in buffer.length until key.length) {
            if (key[index].toString() !in KeyLayouts.TONES) return false
        }
        return true
    }

    private inline fun forEachCodePoint(text: String, action: (codePoint: Int) -> Unit) {
        var index = 0
        while (index < text.length) {
            val codePoint = text.codePointAt(index)
            action(codePoint)
            index += Character.charCount(codePoint)
        }
    }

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
        cache.clear()
    }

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
        }
    }
}
