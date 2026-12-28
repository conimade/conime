package com.conime.ime.input

import android.content.Context

/** Prefix suggestions for the English layout, plus a small user word list. */
class EnglishEngine(private val context: Context) {

    private var loaded = false
    private var nativeReady = false
    private val learned = ArrayList<String>()
    private val learnedLock = Any()
    private val prefs = context.getSharedPreferences("english_words", Context.MODE_PRIVATE)
    private val saver = DebouncedPrefsWriter.forPrefs(prefs, "learned") {
        synchronized(learnedLock) { learned.joinToString("\n") }
    }
    private val cache = HashMap<String, List<String>>()

    fun ensureLoaded() {
        if (loaded) return
        loaded = true
        nativeReady = NativeCore.ensure(context)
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

        val learnedSnapshot = synchronized(learnedLock) { learned.toList() }
        for (word in learnedSnapshot) {
            if (result.size >= limit) break
            if (word.startsWith(lower) && seen.add(word)) result.add(word)
        }
        if (nativeReady && result.size < limit) {
            for (word in NativeCore.english(lower, limit + seen.size)) {
                if (word.isEmpty()) continue
                if (seen.add(word)) {
                    result.add(word)
                    if (result.size >= limit) break
                }
            }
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
        synchronized(learnedLock) {
            learned.remove(lower)
            learned.add(0, lower)
            while (learned.size > 300) learned.removeAt(learned.size - 1)
        }
        // Debounced background snapshot: no joinToString / preference write on
        // the selection hot path.
        saver.markDirty()
        cache.clear()
    }

    /** Persist pending learning changes asynchronously (keyboard hidden). */
    fun flushAsync() = saver.flush()

    /** Persist pending learning changes and release the writer thread. */
    fun flushAndShutdown() = saver.flushAndShutdown()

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
