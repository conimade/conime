package com.conime.ime.keyboard

import com.conime.ime.R

/** All keyboard layouts. Pure data, rebuilt whenever the mode or shift changes. */
object KeyLayouts {

    const val TONE_2 = "ˊ"
    const val TONE_3 = "ˇ"
    const val TONE_4 = "ˋ"
    const val TONE_5 = "˙"
    val TONES = setOf(TONE_2, TONE_3, TONE_4, TONE_5)

    private val INITIALS = setOf(
        "ㄅ", "ㄆ", "ㄇ", "ㄈ", "ㄉ", "ㄊ", "ㄋ", "ㄌ", "ㄍ", "ㄎ", "ㄏ",
        "ㄐ", "ㄑ", "ㄒ", "ㄓ", "ㄔ", "ㄕ", "ㄖ", "ㄗ", "ㄘ", "ㄙ"
    )

    fun isInitial(symbol: String) = symbol in INITIALS
    fun isTone(symbol: String) = symbol in TONES

    private fun insert(
        id: String,
        label: String,
        text: String = label,
        hint: String = "",
        below: String = "",
        weight: Float = 1f,
        size: Float = 21f,
        subSize: Float = 9f,
        style: KeyStyle = KeyStyle.NORMAL,
        longPress: LongPressAction = LongPressAction.NONE,
        longPressText: String = "",
        repeat: Boolean = false
    ) = Key(
        id = id,
        action = KeyAction.INSERT,
        text = text,
        label = label,
        hint = hint,
        belowText = below,
        weight = weight,
        labelSizeSp = size,
        subTextSizeSp = subSize,
        style = style,
        longPress = longPress,
        longPressText = longPressText,
        repeatOnLongPress = repeat
    )

    private fun tone(id: String, mark: String, description: String) =
        insert(id, mark, hint = "", below = description, size = 22f, subSize = 9f)

    private fun enterKey(icon: Int) = Key(
        id = "enter", action = KeyAction.ENTER, iconRes = icon,
        weight = 1.25f, style = KeyStyle.ACCENT
    )

    private fun backspaceKey(weight: Float = 1.15f) = Key(
        id = "backspace", action = KeyAction.BACKSPACE, iconRes = R.drawable.ic_backspace,
        weight = weight, style = KeyStyle.SPECIAL, repeatOnLongPress = true
    )

    private fun punctuation(label: String, text: String, alt: String) = Key(
        id = "punct_$label", action = KeyAction.INSERT, text = text, label = label,
        labelSizeSp = 19f, longPress = LongPressAction.ALT_INSERT, longPressText = alt
    )

    fun zhuyin(enterIcon: Int): KeyboardLayout {
        val rows = listOf(
            KeyRow(listOf(
                insert("b", "ㄅ", hint = "b"),
                insert("d", "ㄉ", hint = "d"),
                tone("tone3", TONE_3, "三聲"),
                tone("tone4", TONE_4, "四聲"),
                insert("zh", "ㄓ", hint = "zh"),
                tone("tone2", TONE_2, "二聲"),
                tone("tone5", TONE_5, "輕聲"),
                insert("a", "ㄚ", hint = "a"),
                insert("ai", "ㄞ", hint = "ai"),
                insert("an", "ㄢ", hint = "an")
            )),
            KeyRow(listOf(
                insert("p", "ㄆ", hint = "p"),
                insert("t", "ㄊ", hint = "t"),
                insert("g", "ㄍ", hint = "g"),
                insert("j", "ㄐ", hint = "j"),
                insert("ch", "ㄔ", hint = "ch"),
                insert("z", "ㄗ", hint = "z"),
                insert("i", "ㄧ", hint = "i"),
                insert("o", "ㄛ", hint = "o"),
                insert("ei", "ㄟ", hint = "ei"),
                insert("en", "ㄣ", hint = "en")
            )),
            KeyRow(listOf(
                insert("m", "ㄇ", hint = "m"),
                insert("n", "ㄋ", hint = "n"),
                insert("k", "ㄎ", hint = "k"),
                insert("q", "ㄑ", hint = "q"),
                insert("sh", "ㄕ", hint = "sh"),
                insert("c", "ㄘ", hint = "c"),
                insert("u", "ㄨ", hint = "u"),
                insert("e", "ㄜ", hint = "e"),
                insert("ao", "ㄠ", hint = "ao"),
                insert("ang", "ㄤ", hint = "ang")
            )),
            KeyRow(listOf(
                insert("f", "ㄈ", hint = "f"),
                insert("l", "ㄌ", hint = "l"),
                insert("h", "ㄏ", hint = "h"),
                insert("x", "ㄒ", hint = "x"),
                insert("r", "ㄖ", hint = "r"),
                insert("s", "ㄙ", hint = "s"),
                insert("v", "ㄩ", hint = "ü"),
                insert("eh", "ㄝ", hint = "ê"),
                insert("ou", "ㄡ", hint = "ou"),
                insert("eng", "ㄥ", hint = "eng")
            )),
            KeyRow(listOf(
                Key(
                    id = "symbols", action = KeyAction.SYMBOLS, label = "?123",
                    labelSizeSp = 15f, weight = 1.35f, style = KeyStyle.SPECIAL
                ),
                punctuation("，", "，", "。").copy(weight = 0.8f),
                Key(
                    id = "emoji", action = KeyAction.EMOJI, iconRes = R.drawable.ic_emoji,
                    weight = 0.95f, style = KeyStyle.SPECIAL
                ),
                Key(
                    id = "space", action = KeyAction.SPACE, label = "注音", aboveText = "zhuyin",
                    labelSizeSp = 15.5f, weight = 3.15f,
                    longPress = LongPressAction.VOICE
                ),
                insert("er", "ㄦ", hint = "er", weight = 1f, size = 20f),
                backspaceKey(),
                enterKey(enterIcon)
            ), heightFactor = 1.06f)
        )
        return KeyboardLayout(rows)
    }

    fun english(shift: Boolean, enterIcon: Int): KeyboardLayout {
        fun letter(ch: String) = insert(
            "letter_$ch",
            if (shift) ch.uppercase() else ch,
            hint = "",
            size = 21f
        )

        val rows = listOf(
            KeyRow(listOf(
                letter("q"), letter("w"), letter("e"), letter("r"), letter("t"),
                letter("y"), letter("u"), letter("i"), letter("o"), letter("p")
            )),
            KeyRow(listOf(
                letter("a"), letter("s"), letter("d"), letter("f"), letter("g"),
                letter("h"), letter("j"), letter("k"), letter("l")
            )),
            KeyRow(listOf(
                Key(
                    id = "shift", action = KeyAction.SHIFT, iconRes = R.drawable.ic_shift,
                    weight = 1.35f,
                    style = if (shift) KeyStyle.ACCENT else KeyStyle.SPECIAL,
                    longPress = LongPressAction.CAPS
                ),
                letter("z"), letter("x"), letter("c"), letter("v"),
                letter("b"), letter("n"), letter("m"),
                backspaceKey(1.35f)
            )),
            KeyRow(listOf(
                Key(
                    id = "symbols", action = KeyAction.SYMBOLS, label = "?123",
                    labelSizeSp = 15f, weight = 1.35f, style = KeyStyle.SPECIAL
                ),
                punctuation(",", ",", "。").copy(weight = 0.8f),
                Key(
                    id = "emoji", action = KeyAction.EMOJI, iconRes = R.drawable.ic_emoji,
                    weight = 0.9f, style = KeyStyle.SPECIAL
                ),
                Key(
                    id = "space", action = KeyAction.SPACE, label = "English",
                    labelSizeSp = 15f, weight = 3.15f,
                    longPress = LongPressAction.VOICE
                ),
                punctuation(".", ".", "…").copy(weight = 0.8f),
                enterKey(enterIcon)
            ), heightFactor = 1.06f)
        )
        return KeyboardLayout(rows)
    }

    fun symbols(enterIcon: Int, comma: String = "，"): KeyboardLayout {
        fun sym(label: String, text: String = label, weight: Float = 1f, size: Float = 20f) =
            insert("sym_$label", label, text = text, weight = weight, size = size)

        val rows = listOf(
            KeyRow(listOf(
                sym("1"), sym("2"), sym("3"), sym("4"), sym("5"),
                sym("6"), sym("7"), sym("8"), sym("9"), sym("0")
            )),
            KeyRow(listOf(
                sym("@"), sym("#"), sym("$"), sym("%"), sym("&"),
                sym("-"), sym("+"), sym("("), sym(")"), sym("/")
            )),
            KeyRow(listOf(
                sym("*"), sym("\""), sym("'"), sym(":"), sym(";"),
                sym("!"), sym("?"),
                backspaceKey(1.6f)
            )),
            KeyRow(listOf(
                Key(
                    id = "letters", action = KeyAction.LETTERS, label = "ABC",
                    labelSizeSp = 15f, weight = 1.35f, style = KeyStyle.SPECIAL
                ),
                punctuation(",", if (comma == "，") "，" else ",", if (comma == "，") "。" else ".")
                    .copy(weight = 0.8f),
                Key(
                    id = "space", action = KeyAction.SPACE, label = "",
                    weight = 3.3f, longPress = LongPressAction.VOICE
                ),
                punctuation(".", if (comma == "，") "。" else ".", if (comma == "，") "，" else ",")
                    .copy(weight = 0.8f),
                Key(
                    id = "emoji", action = KeyAction.EMOJI, iconRes = R.drawable.ic_emoji,
                    weight = 0.9f, style = KeyStyle.SPECIAL
                ),
                enterKey(enterIcon)
            ), heightFactor = 1.06f)
        )
        return KeyboardLayout(rows)
    }

    private val EMOJI_FACES = listOf(
        "😀", "😃", "😄", "😁", "😆", "😅", "😂", "🤣",
        "😊", "😇", "🙂", "🙃", "😉", "😌", "😍", "🥰",
        "😘", "😗", "😙", "😚", "😋", "😛", "😝", "😜",
        "🤪", "🤨", "🧐", "🤓", "😎", "😏", "😒", "😞",
        "😔", "😟", "😕", "🙁", "☹️", "😣", "😖", "😫",
        "😩", "🥺", "😢", "😭", "😤", "😠", "😡", "🤬",
        "🤯", "😳", "🥵", "🥶", "😱", "😨", "😰", "😥",
        "😓", "🤗", "🤔", "🤭", "🤫", "🤥", "😶", "😐",
        "😑", "😬", "🙄", "😯", "😦", "😧", "😮", "😲",
        "🥱", "😴", "🤤", "😪", "😵", "🤐", "🥴", "🤢",
        "🤮", "🤧", "😷", "🤒", "🤕", "🤑", "🤠", "😈",
        "👿", "👹", "👺", "🤡", "💩", "👻", "💀", "☠️",
        "👽", "👾", "🤖", "🎃", "😺", "😸", "😹", "😻",
        "😼", "😽", "🙀", "😿", "😾", "❤️", "🧡", "💛",
        "💚", "💙", "💜", "🖤", "🤍", "🤎", "💔", "❣️",
        "💕", "💞", "💓", "💗", "💖", "💘", "💝", "💟"
    )

    private val EMOJI_GESTURES = listOf(
        "👍", "👎", "👌", "✌️", "🤞", "🤟", "🤘", "🤙",
        "👈", "👉", "👆", "👇", "☝️", "✋", "🤚", "🖐️",
        "🖖", "👋", "🤝", "🙏", "💪", "🦾", "🦵", "🦶",
        "👂", "🦻", "👃", "🧠", "🫀", "🫁", "👀", "👁️",
        "🧑", "👩", "👨", "👶", "👧", "👦", "🧓", "👴",
        "👵", "👮", "🕵️", "💂", "🧑‍⚕️", "🧑‍🍳", "🧑‍🎓", "🧑‍🏫",
        "🧑‍💻", "🧑‍🔧", "🧑‍🚀", "🧑‍🎨", "👰", "🤵", "🥷", "🦸",
        "🦹", "🧙", "🧚", "🧛", "🧜", "🧝", "🧞", "🧟"
    )

    private val EMOJI_SYMBOLS = listOf(
        "❤️", "🧡", "💛", "💚", "💙", "💜", "🖤", "🤍",
        "❗", "❓", "‼️", "⁉️", "💯", "✅", "❌", "⭕",
        "🔥", "⭐", "🌟", "✨", "⚡", "💥", "💫", "🌈",
        "☀️", "🌤️", "🌧️", "⛄", "🌊", "🍀", "🌸", "🌹",
        "🎉", "🎊", "🎁", "🎈", "🎂", "🍰", "☕", "🍺",
        "🍔", "🍕", "🍜", "🍣", "🍎", "🍉", "🍓", "🥂",
        "⚽", "🏀", "🎮", "🎵", "🎬", "📱", "💻", "⌚",
        "🚗", "✈️", "🚀", "🏠", "💡", "📌", "📎", "🔑"
    )

    private val ALL_EMOJIS = (EMOJI_FACES + EMOJI_GESTURES + EMOJI_SYMBOLS).distinct()
    private const val EMOJI_PER_PAGE = 32
    val EMOJI_PAGE_COUNT = (ALL_EMOJIS.size + EMOJI_PER_PAGE - 1) / EMOJI_PER_PAGE

    fun emoji(page: Int, enterIcon: Int): KeyboardLayout {
        val pages = EMOJI_PAGE_COUNT
        val current = ((page % pages) + pages) % pages
        val start = current * EMOJI_PER_PAGE
        val emojis = ALL_EMOJIS.subList(start, minOf(start + EMOJI_PER_PAGE, ALL_EMOJIS.size))
        val emojiRows = emojis.chunked(8).map { chunk ->
            KeyRow(chunk.mapIndexed { index, emoji ->
                Key(
                    id = "emoji_${current}_${index}",
                    action = KeyAction.INSERT,
                    text = emoji,
                    label = emoji,
                    labelSizeSp = 24f,
                    weight = 1f
                )
            })
        }
        val bottom = KeyRow(listOf(
            Key(
                id = "letters", action = KeyAction.LETTERS, label = "ABC",
                labelSizeSp = 15f, weight = 1.3f, style = KeyStyle.SPECIAL
            ),
            Key(
                id = "page_prev", action = KeyAction.PAGE_PREV, label = "◀",
                labelSizeSp = 14f, weight = 0.75f, style = KeyStyle.SPECIAL
            ),
            Key(
                id = "page_label", action = KeyAction.NONE,
                label = "${current + 1} / $pages",
                labelSizeSp = 11f, weight = 0.9f, style = KeyStyle.SPECIAL,
                enabled = true
            ),
            Key(
                id = "page_next", action = KeyAction.PAGE_NEXT, label = "▶",
                labelSizeSp = 14f, weight = 0.75f, style = KeyStyle.SPECIAL
            ),
            Key(
                id = "space", action = KeyAction.SPACE, label = "",
                weight = 3.0f, longPress = LongPressAction.VOICE
            ),
            backspaceKey(),
            enterKey(enterIcon)
        ), heightFactor = 1.06f)
        return KeyboardLayout(emojiRows + bottom)
    }
}
