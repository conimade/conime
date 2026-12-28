package com.conime.ime.voice

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayOutputStream
import java.nio.ByteBuffer
import java.nio.ByteOrder

class VoiceHotwordsTest {

    @Test
    fun builtinsComeFirstAndLearnedWordsAreDeduplicated() {
        val content = VoiceHotwords.buildContent(
            listOf("鸿蒙系统", "rust", "  Conime  ", "bad:score", "", "Rust")
        )
        val lines = content.trimEnd('\n').split('\n')
        assertEquals(listOf("TSF", "Rust", "Bopomofo", "Conime", "鸿蒙系统"), lines)
    }

    @Test
    fun readsCorrectedWordsFromLearnedBinaryFile() {
        val bytes = buildLearnedFile(
            listOf(
                Pair("红梦系统", "鸿蒙系统") to 4,
                Pair("不对", "补偿") to 1
            )
        )
        val words = VoiceHotwords.readLearnedCorrections(bytes)
        assertEquals(listOf("鸿蒙系统", "补偿"), words)
    }

    @Test
    fun corruptLearnedFileYieldsNoWords() {
        assertTrue(VoiceHotwords.readLearnedCorrections(ByteArray(0)).isEmpty())
        assertTrue(VoiceHotwords.readLearnedCorrections("not a word list".toByteArray()).isEmpty())
    }

    @Test
    fun shortUnreliableAutoResultsTriggerLanguageFallback() {
        assertTrue(VoiceText.needsLanguageFallback("", "zh"))
        assertTrue(VoiceText.needsLanguageFallback("こんにちは", "<|ja|>"))
        assertTrue(VoiceText.needsLanguageFallback("是", ""))
        assertTrue(VoiceText.needsLanguageFallback("a", "auto"))
        assertTrue(VoiceText.needsLanguageFallback("坏\uFFFD", "zh"))
        assertFalse(VoiceText.needsLanguageFallback("是", "<|zh|>"))
        assertFalse(VoiceText.needsLanguageFallback("hello", "<|en|>"))
        assertFalse(VoiceText.needsLanguageFallback("你好世界", "zh"))
    }

    private fun buildLearnedFile(entries: List<Pair<Pair<String, String>, Int>>): ByteArray {
        val entriesBytes = ByteArrayOutputStream()
        for ((pair, weight) in entries) {
            val wrong = pair.first.toByteArray(Charsets.UTF_8)
            val right = pair.second.toByteArray(Charsets.UTF_8)
            entriesBytes.write(byteArrayOf(wrong.size.toByte(), (wrong.size shr 8).toByte()))
            entriesBytes.write(wrong)
            entriesBytes.write(byteArrayOf(right.size.toByte(), (right.size shr 8).toByte()))
            entriesBytes.write(right)
            entriesBytes.write(intLe(weight))
            entriesBytes.write(longLe(1L))
        }
        val out = ByteArrayOutputStream()
        out.write("CNVL".toByteArray(Charsets.US_ASCII))
        out.write(intLe(1))
        out.write(longLe(1L))
        out.write(intLe(entries.size))
        out.write(entriesBytes.toByteArray())
        return out.toByteArray()
    }

    private fun intLe(value: Int): ByteArray =
        ByteBuffer.allocate(4).order(ByteOrder.LITTLE_ENDIAN).putInt(value).array()

    private fun longLe(value: Long): ByteArray =
        ByteBuffer.allocate(8).order(ByteOrder.LITTLE_ENDIAN).putLong(value).array()
}
