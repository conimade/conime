package com.conime.ime.input

import android.content.Context

/** Prefix suggestions for the English layout, plus a small user word list. */
class EnglishEngine(private val context: Context) {

    private var loaded = false
    private val words = ArrayList<String>()
    private val rank = HashMap<String, Int>()
    private val learned = ArrayList<String>()
    private val prefs = context.getSharedPreferences("english_words", Context.MODE_PRIVATE)
    private val cache = HashMap<String, List<String>>()

    fun ensureLoaded() {
        if (loaded) return
        loaded = true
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
            // Suggestions are best-effort.
        }
        prefs.getString("learned", null)?.split('\n')?.forEach { word ->
            if (word.isNotBlank() && learned.size < 300 && !learned.contains(word)) {
                learned.add(word)
            }
        }
    }

    fun suggestions(prefix: String, limit: Int = 10): List<String> {
        if (prefix.isEmpty()) return emptyList()
        ensureLoaded()
        cache[prefix]?.let { return it }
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
        if (cache.size > 128) cache.clear()
        cache[prefix] = result
        return result
    }

    fun learn(word: String) {
        val normalized = word.trim()
        if (normalized.length < 2 || normalized.length > 24) return
        if (!normalized.all { it.isLetter() || it == '\'' }) return
        ensureLoaded()
        val lower = normalized.lowercase()
        learned.remove(lower)
        learned.add(0, lower)
        while (learned.size > 300) learned.removeAt(learned.size - 1)
        prefs.edit().putString("learned", learned.joinToString("\n")).apply()
        cache.clear()
    }

    /** Copy the capitalisation of [sample] onto [word]. */
    fun matchCase(word: String, sample: String): String {
        if (sample.isEmpty()) return word
        val letters = sample.filter { it.isLetter() }
        if (letters.length > 1 && letters.all { it.isUpperCase() }) return word.uppercase()
        return if (sample.first().isUpperCase()) {
            word.replaceFirstChar { it.uppercase() }
        } else {
            word.lowercase()
        }
    }
}
