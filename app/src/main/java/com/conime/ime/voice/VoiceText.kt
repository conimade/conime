package com.conime.ime.voice

/**
 * Language gate for dictation.
 *
 * The Chinese keyboard must only produce Chinese text: SenseVoice may return
 * English, Japanese or Korean for short/noisy clips, and the streaming model is
 * bilingual. Everything that is not Chinese is dropped before it reaches the
 * editor, and the same rule is applied to English mode in the other direction.
 */
internal object VoiceText {

    private val LANGUAGE_TAG = Regex("<\\|([^|]+)\\|>")

    fun filter(text: String, chinese: Boolean): String =
        if (chinese) chineseOnly(text) else englishOnly(text)

    /**
     * SenseVoice reports the recognised language. Reject anything that clearly
     * belongs to another language; an empty/unknown value falls back to the
     * character filter below.
     */
    fun languageAccepted(lang: String, chinese: Boolean): Boolean {
        // SenseVoice reports tokens such as "<|zh|>"; normalise both forms.
        val token = LANGUAGE_TAG.find(lang)?.groupValues?.get(1)
        val value = (token ?: lang).trim().lowercase()
        if (value.isEmpty() || value == "auto" || value == "unknown") return true
        if (value == "nospeech" || value == "no_speech") return false
        return if (chinese) {
            value == "zh" || value == "yue" ||
                value.startsWith("zh-") || value.startsWith("yue-")
        } else {
            value == "en" || value.startsWith("en-")
        }
    }

    private fun chineseOnly(text: String): String {
        val out = StringBuilder(text.length)
        var hasContent = false
        var lastSpace = false
        var i = 0
        while (i < text.length) {
            val cp = text.codePointAt(i)
            i += Character.charCount(cp)
            when {
                isCjk(cp) -> {
                    out.appendCodePoint(cp)
                    hasContent = true
                    lastSpace = false
                }
                isDigit(cp) -> {
                    out.appendCodePoint(cp)
                    hasContent = true
                    lastSpace = false
                }
                isChinesePunctuation(cp) -> {
                    out.appendCodePoint(cp)
                    lastSpace = false
                }
                cp == ' '.code || cp == '\u3000'.code || cp == '\n'.code || cp == '\t'.code -> {
                    if (!lastSpace && out.isNotEmpty()) {
                        out.append(' ')
                        lastSpace = true
                    }
                }
            }
        }
        return if (hasContent) out.toString().trim() else ""
    }

    private fun englishOnly(text: String): String {
        val out = StringBuilder(text.length)
        var hasContent = false
        var lastSpace = false
        var i = 0
        while (i < text.length) {
            val cp = text.codePointAt(i)
            i += Character.charCount(cp)
            when {
                isCjk(cp) || isKana(cp) || isHangul(cp) -> Unit
                isLatinOrDigit(cp) -> {
                    out.appendCodePoint(cp)
                    hasContent = true
                    lastSpace = false
                }
                cp in 0x20..0x7E -> {
                    if (cp == ' '.code) {
                        if (!lastSpace && out.isNotEmpty()) {
                            out.append(' ')
                            lastSpace = true
                        }
                    } else {
                        out.appendCodePoint(cp)
                        lastSpace = false
                    }
                }
                cp == '\n'.code || cp == '\t'.code -> {
                    if (!lastSpace && out.isNotEmpty()) {
                        out.append(' ')
                        lastSpace = true
                    }
                }
            }
        }
        return if (hasContent) out.toString().trim() else ""
    }

    private fun isCjk(cp: Int): Boolean =
        cp in 0x4E00..0x9FFF ||
            cp in 0x3400..0x4DBF ||
            cp in 0x20000..0x2FA1F ||
            cp == 0x3007 || // 〇
            cp == 0x3005 // 々

    private fun isKana(cp: Int): Boolean =
        cp in 0x3040..0x30FF || cp in 0x31F0..0x31FF

    private fun isHangul(cp: Int): Boolean =
        cp in 0xAC00..0xD7AF || cp in 0x1100..0x11FF

    private fun isDigit(cp: Int): Boolean =
        cp in '0'.code..'9'.code || cp in 0xFF10..0xFF19

    private fun isLatinOrDigit(cp: Int): Boolean {
        if (isDigit(cp)) return true
        if (cp in 'A'.code..'Z'.code || cp in 'a'.code..'z'.code) return true
        if (cp in 0xC0..0x24F) return true // Latin-1 supplement / extended
        return false
    }

    private fun isChinesePunctuation(cp: Int): Boolean = when (cp) {
        '，'.code, '。'.code, '！'.code, '？'.code, '、'.code, '；'.code, '：'.code,
        '“'.code, '”'.code, '‘'.code, '’'.code, '（'.code, '）'.code,
        '《'.code, '》'.code, '〈'.code, '〉'.code, '【'.code, '】'.code,
        '〔'.code, '〕'.code, '「'.code, '」'.code, '『'.code, '』'.code,
        '…'.code, '—'.code, '·'.code, '～'.code,
        ','.code, '.'.code, '!'.code, '?'.code, ';'.code, ':'.code,
        '\''.code, '"'.code, '('.code, ')'.code, '['.code, ']'.code,
        '-'.code, '_'.code, '/'.code, '%'.code, '$'.code, '#'.code,
        '@'.code, '&'.code, '*'.code, '+'.code, '='.code -> true
        else -> false
    }
}
