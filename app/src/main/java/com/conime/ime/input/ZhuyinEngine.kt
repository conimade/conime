package com.conime.ime.input

import android.content.Context
import com.conime.ime.keyboard.KeyLayouts

/**
 * Zhuyin candidate engine.
 *
 * The asset contains one line per (syllable + tone):
 *   ㄋㄧˇ<TAB>你尼泥擬...
 * with characters already ordered by corpus frequency. [zhuyin_order.txt] holds
 * a global character ranking so candidates coming from several tone bins can be
 * merged sensibly.
 */
class ZhuyinEngine(
    private val context: Context,
    private val assetName: String
) {
    private var loaded = false
    private val syllables = LinkedHashMap<String, String>()
    private val prefixes = HashSet<String>()
    private val charOrder = HashMap<Char, Int>()
    private val cache = LinkedHashMap<String, List<String>>()
    private val learned = LinkedHashMap<String, MutableList<String>>()
    private val prefs = context.getSharedPreferences("zhuyin_learned_$assetName", Context.MODE_PRIVATE)
    private var learningEnabled = true

    fun ensureLoaded() {
        if (loaded) return
        loaded = true
        try {
            context.assets.open("zhuyin_order.txt").bufferedReader().use { reader ->
                val line = reader.readLine().orEmpty()
                line.forEachIndexed { index, ch -> charOrder[ch] = index }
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
        prefs.getString("data", null)?.let { data ->
            for (line in data.split('\n')) {
                val tab = line.indexOf('\t')
                if (tab <= 0) continue
                val key = line.substring(0, tab)
                val chars = line.substring(tab + 1)
                if (chars.isEmpty()) continue
                learned[key] = chars.map { it.toString() }.toMutableList()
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
        val scores = LinkedHashMap<Char, Int>()
        val extended = LinkedHashMap<Char, Int>()
        for ((key, chars) in syllables) {
            if (!key.startsWith(buffer)) continue
            val target = if (onlyTonesAfter(key, buffer)) scores else extended
            chars.forEach { ch ->
                val learnedIndex = learnedChars?.indexOf(ch.toString()) ?: -1
                val score = when {
                    learnedIndex >= 0 -> -1000 + learnedIndex
                    else -> charOrder[ch] ?: 100_000
                }
                val previous = target[ch]
                if (previous == null || score < previous) target[ch] = score
            }
        }
        if (scores.isEmpty()) scores.putAll(extended)

        val result = scores.entries
            .sortedBy { it.value }
            .map { it.key.toString() }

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
}
