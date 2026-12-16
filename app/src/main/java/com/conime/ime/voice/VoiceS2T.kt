package com.conime.ime.voice

import android.content.Context

/**
 * Simplified -> traditional character map used to convert local ASR output.
 *
 * The map is generated from OpenCC's STCharacters.txt (Apache-2.0) and shared
 * with the candidate engine as `script_s2t.txt`, so both speech and keyboard
 * output follow the script chosen in settings. Lookups use Unicode code
 * points so non-BMP characters convert correctly too.
 */
class VoiceS2T(context: Context) {

    private val map: Map<Int, Int> by lazy {
        val result = HashMap<Int, Int>(4096)
        try {
            context.assets.open("script_s2t.txt").bufferedReader().useLines { lines ->
                for (line in lines) {
                    if (line.isEmpty() || line.startsWith("#")) continue
                    val tab = line.indexOf('\t')
                    if (tab <= 0 || tab + 1 >= line.length) continue
                    result[line.codePointAt(0)] = line.codePointAt(tab + 1)
                }
            }
        } catch (_: Exception) {
            // Missing map simply leaves text unchanged.
        }
        result
    }

    fun convert(text: String): String {
        if (text.isEmpty()) return text
        var changed = false
        val out = StringBuilder(text.length)
        var index = 0
        while (index < text.length) {
            val codePoint = text.codePointAt(index)
            val traditional = map[codePoint]
            if (traditional != null) {
                out.appendCodePoint(traditional)
                changed = true
            } else {
                out.appendCodePoint(codePoint)
            }
            index += Character.charCount(codePoint)
        }
        return if (changed) out.toString() else text
    }
}
