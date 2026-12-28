package com.conime.ime.voice

import android.content.Context
import java.io.File
import java.io.FileOutputStream
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.charset.StandardCharsets

/**
 * Builds the contextual-biasing hotword list for the streaming Zipformer.
 *
 * Sources are all local: built-in technical proper nouns, the user's learned
 * English words from SharedPreferences, optional custom hotwords from the
 * settings preferences, and the corrected words of the voice-correction
 * learner file (`user_hotwords.bin`). Nothing leaves the device.
 */
internal object VoiceHotwords {
    const val FILE_NAME = "voice_hotwords.txt"
    private const val MAX_WORDS = 256
    private const val MAX_CHARS = 32
    private val BUILTIN = listOf("TSF", "Rust", "Bopomofo", "Conime")

    fun buildContent(extraWords: Iterable<String>): String {
        val seen = HashSet<String>()
        val lines = ArrayList<String>()
        for (candidate in BUILTIN + extraWords) {
            val clean = sanitize(candidate) ?: continue
            if (!seen.add(clean.lowercase())) continue
            lines.add(clean)
            if (lines.size >= MAX_WORDS) break
        }
        return if (lines.isEmpty()) "" else lines.joinToString("\n") + "\n"
    }

    private fun sanitize(word: String): String? {
        val cleaned = word.trim().filter { ch -> !ch.isISOControl() }
        if (cleaned.isEmpty() || cleaned.length > MAX_CHARS) return null
        if (cleaned.contains(':') || cleaned.contains('\n') || cleaned.contains('\r')) {
            return null
        }
        return cleaned
    }

    /** Collect candidate hotwords from local preferences and learned files. */
    fun collect(context: Context): List<String> {
        val words = ArrayList<String>()
        val settings = context.getSharedPreferences("conime_settings", Context.MODE_PRIVATE)
        settings.getString("voice_hotwords", null)?.let { raw ->
            raw.split('\n', '\r', ',').forEach { if (it.isNotBlank()) words.add(it) }
        }
        context.getSharedPreferences("english_words", Context.MODE_PRIVATE)
            .getString("learned", null)
            ?.split('\n')
            ?.forEach { if (it.isNotBlank()) words.add(it) }
        val learnerFile = File(context.filesDir, "user_hotwords.bin")
        if (learnerFile.isFile) {
            try {
                words.addAll(readLearnedCorrections(learnerFile.readBytes()))
            } catch (_: Throwable) {
                // Corrupt or unreadable learner file: keep the other sources.
            }
        }
        return words
    }

    /**
     * Regenerate `voice_hotwords.txt` atomically in app storage and return it,
     * or null when the file could not be written.
     */
    fun refresh(context: Context): File? {
        val file = File(context.filesDir, FILE_NAME)
        val content = buildContent(collect(context))
        if (content.isEmpty()) return null
        val temp = File(file.parentFile, "$FILE_NAME.tmp")
        return try {
            FileOutputStream(temp).use { out ->
                out.write(content.toByteArray(StandardCharsets.UTF_8))
                out.flush()
                out.fd.sync()
            }
            if (!temp.renameTo(file)) {
                temp.delete()
                if (file.isFile && file.length() > 0) file else null
            } else {
                file
            }
        } catch (_: Throwable) {
            temp.delete()
            if (file.isFile && file.length() > 0) file else null
        }
    }

    /**
     * Extract the corrected replacement words from the compact `CNVL` binary
     * `user_hotwords.bin` format without modifying it.
     */
    fun readLearnedCorrections(bytes: ByteArray): List<String> {
        if (bytes.size < 20) return emptyList()
        if (bytes[0] != 'C'.code.toByte() || bytes[1] != 'N'.code.toByte() ||
            bytes[2] != 'V'.code.toByte() || bytes[3] != 'L'.code.toByte()
        ) {
            return emptyList()
        }
        val buffer = ByteBuffer.wrap(bytes).order(ByteOrder.LITTLE_ENDIAN)
        buffer.position(4)
        val version = buffer.int
        if (version != 1) return emptyList()
        buffer.long // global_seq
        val count = buffer.int
        if (count < 0 || count > 10_000) return emptyList()
        val words = ArrayList<String>()
        repeat(count) {
            if (buffer.remaining() < 2) return emptyList()
            val wrongLen = buffer.short.toInt() and 0xFFFF
            if (wrongLen > buffer.remaining()) return emptyList()
            buffer.position(buffer.position() + wrongLen)
            if (buffer.remaining() < 2) return emptyList()
            val rightLen = buffer.short.toInt() and 0xFFFF
            if (rightLen > buffer.remaining()) return emptyList()
            val rightBytes = ByteArray(rightLen)
            buffer.get(rightBytes)
            if (buffer.remaining() < 12) return emptyList()
            val weight = buffer.int
            buffer.long // last_seq
            if (weight >= 1) {
                val word = String(rightBytes, StandardCharsets.UTF_8)
                if (word.isNotBlank()) words.add(word)
            }
        }
        return words
    }
}
