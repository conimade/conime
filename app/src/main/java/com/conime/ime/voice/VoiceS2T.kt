package com.conime.ime.voice

import android.content.Context

/**
 * Simplified -> traditional character map used to convert local ASR output.
 *
 * The map is generated from OpenCC's STCharacters.txt (Apache-2.0) and shipped
 * as a tiny asset so speech output follows the script chosen in settings.
 */
class VoiceS2T(context: Context) {

    private val map: Map<Char, Char> by lazy {
        val result = HashMap<Char, Char>(4096)
        try {
            context.assets.open("voice_s2t.txt").bufferedReader().useLines { lines ->
                for (line in lines) {
                    if (line.length < 3 || line[1] != '\t') continue
                    result[line[0]] = line[2]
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
        val chars = CharArray(text.length)
        for (i in text.indices) {
            val ch = text[i]
            val traditional = map[ch]
            if (traditional != null) {
                chars[i] = traditional
                changed = true
            } else {
                chars[i] = ch
            }
        }
        return if (changed) String(chars) else text
    }
}
