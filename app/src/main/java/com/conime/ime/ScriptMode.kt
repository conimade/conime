package com.conime.ime

/**
 * Chinese script mode for candidate display and committed text.
 *
 * The preference value is stored under "script":
 *  - sc:    simplified candidates, simplified output
 *  - tc:    traditional candidates, traditional output (default)
 *  - tc_sc: traditional candidates, simplified output (繁简)
 *  - sc_tc: simplified candidates, traditional output (简繁)
 */
enum class ScriptMode(
    val prefValue: String,
    val displayTraditional: Boolean,
    val outputTraditional: Boolean
) {
    SIMPLIFIED("sc", false, false),
    TRADITIONAL("tc", true, true),
    TRADITIONAL_TO_SIMPLIFIED("tc_sc", true, false),
    SIMPLIFIED_TO_TRADITIONAL("sc_tc", false, true);

    companion object {
        fun fromPref(value: String?): ScriptMode =
            values().firstOrNull { it.prefValue == value } ?: TRADITIONAL
    }
}
