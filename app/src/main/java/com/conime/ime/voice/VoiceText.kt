package com.conime.ime.voice

import com.conime.ime.BuildConfig
import com.conime.ime.input.NativeCore

/**
 * Language handling for local dictation.
 *
 * Both keyboards accept Chinese, English and mixed Chinese/English speech:
 * the streaming and final models are bilingual/multilingual, so the keyboard
 * language only selects punctuation style, never which language may be kept.
 * Japanese kana, Korean hangul and other unsupported scripts are still
 * dropped because SenseVoice can hallucinate them for short/noisy clips.
 */
internal object VoiceText {

    private val LANGUAGE_TAG = Regex("<\\|([^|]+)\\|>")

    /** Debug-only contract guard: fail fast with IllegalStateException. */
    private fun debugContract(condition: Boolean, message: () -> String) {
        if (BuildConfig.DEBUG) check(condition, message)
    }

    fun filter(text: String, chinese: Boolean): String {
        val gated = supportedOnly(text)
        if (gated.isEmpty()) return ""
        val out = NativeCore.cleanVoiceText(gated, chinese)
        debugContract(!containsUnsupportedScript(out)) {
            "voice language gate leaked unsupported script: '$out'"
        }
        return out
    }

    /**
     * Clean one finalized voice segment. Natural pause cuts keep sentence
     * punctuation; forced duration cuts strip trailing terminal punctuation.
     */
    fun filterSegment(text: String, chinese: Boolean, isForcedCut: Boolean): String {
        val gated = supportedOnly(text)
        if (gated.isEmpty()) return ""
        val out = NativeCore.cleanVoiceSegment(gated, chinese, isForcedCut)
        debugContract(!containsUnsupportedScript(out)) {
            "voice language gate leaked unsupported script: '$out'"
        }
        return out
    }

    /**
     * Password fields must never feed any learning store. The postcondition is
     * asserted in debug builds so a rule regression fails fast instead of
     * silently learning private input.
     */
    fun shouldLearn(privateField: Boolean): Boolean {
        val learn = !privateField
        debugContract(!privateField || !learn) {
            "password field must not learn input"
        }
        return learn
    }

    /** True when [text] still contains kana or hangul that the gate must drop. */
    private fun containsUnsupportedScript(text: String): Boolean {
        var i = 0
        while (i < text.length) {
            val cp = text.codePointAt(i)
            i += Character.charCount(cp)
            if (isKana(cp) || isHangul(cp)) return true
        }
        return false
    }

    /**
     * Remove a duplicated boundary prefix when a forced cut replayed the last
     * 150 ms of audio at the start of the next segment.
     */
    fun mergeOverlap(prevTail: String, currText: String): String {
        if (prevTail.isEmpty() || currText.isEmpty()) return currText
        return NativeCore.mergeSegmentOverlap(prevTail, currText)
    }

    /**
     * SenseVoice reports the recognised language.  Chinese and English are
     * always accepted regardless of the active keyboard (mixed speech may be
     * tagged as either); Japanese, Korean and no-speech results are rejected.
     */
    fun languageAccepted(lang: String): Boolean {
        // SenseVoice reports tokens such as "<|zh|>"; normalise both forms.
        val token = LANGUAGE_TAG.find(lang)?.groupValues?.get(1)
        val value = (token ?: lang).trim().lowercase()
        val accepted = when {
            value.isEmpty() || value == "auto" || value == "unknown" -> true
            value == "nospeech" || value == "no_speech" -> false
            else -> isSupportedLanguageTag(value)
        }
        debugContract(!isSupportedLanguageTag(value) || accepted) {
            "supported language '$value' must pass the voice language gate"
        }
        debugContract(value != "nospeech" || !accepted) {
            "no-speech result must be rejected by the voice language gate"
        }
        return accepted
    }

    private fun isSupportedLanguageTag(value: String): Boolean =
        value == "zh" || value.startsWith("zh-") ||
            value == "yue" || value.startsWith("yue-") ||
            value == "en" || value.startsWith("en-")

    /**
     * Detect an unreliable `auto` SenseVoice result that deserves one retry
     * with the keyboard's primary language forced (zh/en): rejected language,
     * empty/garbled text, or a lone syllable with no confident language tag.
     */
    fun needsLanguageFallback(text: String, lang: String): Boolean {
        if (!languageAccepted(lang)) return true
        if (text.contains('\uFFFD')) return true
        val gated = supportedOnly(text)
        if (gated.isEmpty()) return true
        val token = LANGUAGE_TAG.find(lang)?.groupValues?.get(1)
        val value = (token ?: lang).trim().lowercase()
        val autoLike = value.isEmpty() || value == "auto" || value == "unknown"
        return gated.length <= 1 && autoLike
    }

    private val FILLER_CHARS = setOf(
        '嗯', '恩', '额', '呃', '啊', '哦', '唔', '噢', '诶', '唉', '呣', '吖'
    )

    /**
     * True when a segment contains nothing but hesitation fillers and
     * punctuation (e.g. "嗯。", "额，"). SenseVoice frequently hallucinates
     * these for noise / clipped audio; committing them looks like the IME is
     * stuck outputting "嗯". Fillers inside real sentences are preserved.
     */
    fun isFillerOnly(text: String): Boolean {
        val gated = supportedOnly(text)
        if (gated.isEmpty()) return false
        var hasContent = false
        var i = 0
        while (i < gated.length) {
            val cp = gated.codePointAt(i)
            i += Character.charCount(cp)
            when {
                cp == ' '.code -> Unit
                isPunctuation(cp) -> Unit
                cp <= 0xFFFF && cp.toChar() in FILLER_CHARS -> hasContent = true
                else -> return false
            }
        }
        return hasContent
    }

    /** Keep Han/Latin letters, digits and punctuation; drop kana/hangul. */
    private fun supportedOnly(text: String): String {
        val out = StringBuilder(text.length)
        var hasContent = false
        var lastSpace = false
        var i = 0
        while (i < text.length) {
            val cp = text.codePointAt(i)
            i += Character.charCount(cp)
            when {
                isKana(cp) || isHangul(cp) -> Unit
                isCjk(cp) || isLatinOrDigit(cp) -> {
                    out.appendCodePoint(cp)
                    hasContent = true
                    lastSpace = false
                }
                isPunctuation(cp) -> {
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

    private fun isCjk(cp: Int): Boolean =
        cp in 0x4E00..0x9FFF ||
            cp in 0x3400..0x4DBF ||
            cp in 0xF900..0xFAFF ||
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

    private fun isPunctuation(cp: Int): Boolean = when (cp) {
        '，'.code, '。'.code, '！'.code, '？'.code, '、'.code, '；'.code, '：'.code,
        '“'.code, '”'.code, '‘'.code, '’'.code, '（'.code, '）'.code,
        '《'.code, '》'.code, '〈'.code, '〉'.code, '【'.code, '】'.code,
        '〔'.code, '〕'.code, '「'.code, '」'.code, '『'.code, '』'.code,
        '…'.code, '—'.code, '·'.code, '～'.code,
        ','.code, '.'.code, '!'.code, '?'.code, ';'.code, ':'.code,
        '\''.code, '"'.code, '('.code, ')'.code, '['.code, ']'.code,
        '-'.code, '_'.code, '/'.code, '%'.code, '$'.code, '#'.code,
        '@'.code, '&'.code, '*'.code, '+'.code, '='.code, '~'.code -> true
        else -> false
    }
}
