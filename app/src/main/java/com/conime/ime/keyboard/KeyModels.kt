package com.conime.ime.keyboard

import android.content.res.Resources

/**
 * The semantic action a key performs. Layouts only describe *what* a key means;
 * [com.conime.ime.ConimeImeService] decides how to apply it to the editor.
 */
enum class KeyAction {
    INSERT,
    SPACE,
    BACKSPACE,
    ENTER,
    SHIFT,
    SYMBOLS,
    SYMBOL_CATEGORY,
    LETTERS,
    EMOJI,
    LANGUAGE,
    PAGE_PREV,
    PAGE_NEXT,
    NONE
}

enum class LongPressAction {
    NONE,
    /** Hold to talk. Fires a start event at the long-press timeout, end event on release. */
    VOICE,
    /** Insert an alternate character once. */
    ALT_INSERT,
    /** Caps-lock the shift key. */
    CAPS
}

enum class KeyStyle {
    NORMAL,
    /** Modifier keys such as shift, symbols and backspace. */
    SPECIAL,
    /** Highlighted key (active shift, space while listening, ...). */
    ACCENT
}

data class Key(
    val id: String,
    val action: KeyAction = KeyAction.NONE,
    val text: String = "",
    val label: String = "",
    /** Small hint drawn in the top-right corner (latin spelling for zhuyin). */
    val hint: String = "",
    /** Small text drawn above the main label. */
    val aboveText: String = "",
    /** Small text drawn below the main label. */
    val belowText: String = "",
    val iconRes: Int = 0,
    val weight: Float = 1f,
    val labelSizeSp: Float = 21f,
    val subTextSizeSp: Float = 9f,
    val style: KeyStyle = KeyStyle.NORMAL,
    val longPress: LongPressAction = LongPressAction.NONE,
    val longPressText: String = "",
    val repeatOnLongPress: Boolean = false,
    val enabled: Boolean = true
) {
    val isEmpty: Boolean
        get() = action == KeyAction.NONE && text.isEmpty() && label.isEmpty() && iconRes == 0
}

data class KeyRow(
    val keys: List<Key>,
    val heightFactor: Float = 1f
)

data class KeyboardLayout(
    val rows: List<KeyRow>,
    /** Stable identity of this layout mode/page, used as a render cache key. */
    val cacheKey: String = ""
) {
    val heightUnits: Float
        get() = rows.sumOf { it.heightFactor.toDouble() }.toFloat()
}

/** Colors used to draw the keyboard, resolved from the current (day/night) theme. */
class KeyboardPalette(resources: Resources) {
    val background: Int = resources.getColor(com.conime.ime.R.color.kb_background, null)
    val panel: Int = resources.getColor(com.conime.ime.R.color.kb_panel, null)
    val key: Int = resources.getColor(com.conime.ime.R.color.key_background, null)
    val specialKey: Int = resources.getColor(com.conime.ime.R.color.key_special, null)
    val pressed: Int = resources.getColor(com.conime.ime.R.color.key_pressed, null)
    val longPress: Int = resources.getColor(com.conime.ime.R.color.key_longpress, null)
    val text: Int = resources.getColor(com.conime.ime.R.color.text_primary, null)
    val hint: Int = resources.getColor(com.conime.ime.R.color.text_hint, null)
    val accent: Int = resources.getColor(com.conime.ime.R.color.accent, null)
    val accentSoft: Int = resources.getColor(com.conime.ime.R.color.accent_soft, null)
    val candidateText: Int = resources.getColor(com.conime.ime.R.color.candidate_text, null)
    val candidateFirst: Int = resources.getColor(com.conime.ime.R.color.candidate_first, null)
    val divider: Int = resources.getColor(com.conime.ime.R.color.divider, null)
}
