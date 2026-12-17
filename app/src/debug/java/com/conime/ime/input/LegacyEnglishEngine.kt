package com.conime.ime.input

import android.content.Context

/** Frozen copy of the v1.1.0 English engine, used only by debug parity tests. */
class LegacyEnglishEngine(private val context: Context) {
    private var loaded = false
    private val words = ArrayList<String>()
    private val rank = HashMap<String, Int>()
    private val learned = ArrayList<String>()
    private val prefs = context.getSharedPreferences("english_words", Context.MODE_PRIVATE)

    fun ensureLoaded() {
        if (loaded) return
        loaded = true
        prefs.getString("learned", null)?.split('\n')?.forEach { word ->
            if (word.isNotBlank() && learned.size < 300 && !learned.contains(word)) {
                learned.add(word)
            }
        }
        try {
            context.assets.open("english_words.txt").bufferedReader().useLines { lines ->
                lines.forEach { raw ->
                    val word = raw.trim()
                    if (word.isNotEmpty() && rank.putIfAbsent(word, words.size) == null) {
                        words.add(word)
                    }
                }
            }
        } catch (_: Exception) {
        }
    }

    fun suggestions(prefix: String, limit: Int = 10): List<String> {
        if (prefix.isEmpty()) return emptyList()
        ensureLoaded()
        val lower = prefix.lowercase()
        val result = ArrayList<String>(limit)
        val seen = HashSet<String>()
        for (word in learned) {
            if (result.size >= limit) break
            if (word.startsWith(lower) && !word.equals(lower, ignoreCase = true) || word == lower) {
                if (seen.add(word)) result.add(word)
            }
        }
        for (word in words) {
            if (result.size >= limit) break
            if (word.startsWith(lower) && seen.add(word)) result.add(word)
        }
        return result
    }
}
