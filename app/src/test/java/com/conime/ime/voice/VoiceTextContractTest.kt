package com.conime.ime.voice

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class VoiceTextContractTest {

    @Test
    fun passwordFieldsNeverLearn() {
        assertFalse(VoiceText.shouldLearn(privateField = true))
        assertTrue(VoiceText.shouldLearn(privateField = false))
    }

    @Test
    fun languageGateAcceptsChineseEnglishAndRejectsOthers() {
        assertTrue(VoiceText.languageAccepted("zh"))
        assertTrue(VoiceText.languageAccepted("<|zh|>"))
        assertTrue(VoiceText.languageAccepted("zh-CN"))
        assertTrue(VoiceText.languageAccepted("yue"))
        assertTrue(VoiceText.languageAccepted("en"))
        assertTrue(VoiceText.languageAccepted("auto"))
        assertTrue(VoiceText.languageAccepted(""))
        assertFalse(VoiceText.languageAccepted("nospeech"))
        assertFalse(VoiceText.languageAccepted("no_speech"))
        assertFalse(VoiceText.languageAccepted("ja"))
        assertFalse(VoiceText.languageAccepted("<|ko|>"))
    }

    @Test
    fun fillerOnlyDetection() {
        assertTrue(VoiceText.isFillerOnly("嗯。"))
        assertTrue(VoiceText.isFillerOnly("额，"))
        assertFalse(VoiceText.isFillerOnly("你好"))
    }
}
