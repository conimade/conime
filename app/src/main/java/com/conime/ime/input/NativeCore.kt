package com.conime.ime.input

import android.content.Context
import android.os.ParcelFileDescriptor
import com.conime.ime.BuildConfig
import java.nio.ByteBuffer
import java.nio.channels.FileChannel
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicLong

/**
 * Thin JNI bridge to the native zhuyin core.
 *
 * The packed dictionary is mapped read-only straight from the APK, so startup
 * does not parse UTF-8 assets, build hash maps or copy candidate strings.
 * All entry points are safe to call before the library has loaded: they simply
 * return empty results.
 */
internal object NativeCore {

    private const val ASSET = "conime_core.bin"
    private const val USER_HOTWORDS_FILE = "user_hotwords.bin"

    private val handle = AtomicLong(0L)

    // Keep the mapping reachable for as long as the native core uses it.
    @Volatile
    private var mapping: ByteBuffer? = null

    private val state = AtomicInteger(STATE_UNLOADED)
    private val closed = AtomicBoolean(false)

    @Volatile
    private var libraryLoaded = false

    /**
     * Guard against use-after-destroy JNI calls. Debug builds fail fast with
     * an [IllegalStateException] instead of letting native code touch a freed
     * handle; release builds return the safe default (0 / empty) instead.
     */
    private fun isClosed(): Boolean {
        if (!closed.get()) return false
        if (BuildConfig.DEBUG) {
            check(false) { "NativeCore used after destroy(); JNI call blocked" }
        }
        return true
    }

    private fun currentHandle(): Long {
        if (isClosed()) return 0L
        return handle.get()
    }

    /** Release the native core and block all later JNI calls until ensure() reloads it. */
    @Synchronized
    fun destroy() {
        val current = handle.getAndSet(0L)
        mapping = null
        state.set(STATE_UNLOADED)
        closed.set(true)
        if (current != 0L) {
            try {
                nativeDestroy(current)
            } catch (_: Throwable) {
                // Shutdown must never crash the IME process.
            }
        }
    }

    @Synchronized
    private fun loadLibrary(): Boolean {
        if (libraryLoaded) return true
        return try {
            System.loadLibrary("conime_core")
            libraryLoaded = true
            true
        } catch (_: Throwable) {
            false
        }
    }

    @Synchronized
    fun ensure(context: Context): Boolean {
        if (closed.get()) {
            // A recreated IME service may reuse this process after destroy().
            closed.set(false)
            state.set(STATE_UNLOADED)
            handle.set(0L)
            mapping = null
        }
        if (state.get() != STATE_UNLOADED) return state.get() == STATE_READY
        state.set(STATE_FAILED)
        try {
            if (!loadLibrary()) return false
            val descriptor = context.assets.openFd(ASSET)
            val hotwordsPath = java.io.File(context.filesDir, USER_HOTWORDS_FILE).absolutePath
            val buffer = try {
                // Duplicate the descriptor so closing our stream cannot close
                // the asset manager's copy.
                val duplicated = ParcelFileDescriptor.dup(descriptor.fileDescriptor)
                ParcelFileDescriptor.AutoCloseInputStream(duplicated).use { stream ->
                    stream.channel.map(
                        FileChannel.MapMode.READ_ONLY,
                        descriptor.startOffset,
                        descriptor.length
                    )
                }
            } finally {
                descriptor.close()
            }
            val created = nativeCreate(buffer, hotwordsPath)
            if (created == 0L) return false
            mapping = buffer
            handle.set(created)
            state.set(STATE_READY)
            nativeLoadVoiceLearner(created, hotwordsPath)
        } catch (_: Throwable) {
            // A missing or unreadable core must never crash the IME.
        }
        return state.get() == STATE_READY
    }

    @Synchronized
    fun candidates(prefix: String, traditional: Boolean): IntArray {
        val current = currentHandle()
        if (current == 0L) return EMPTY
        return nativeCandidates(current, prefix, traditional) ?: EMPTY
    }

    @Synchronized
    fun allCandidates(): IntArray {
        val current = currentHandle()
        if (current == 0L) return EMPTY
        return nativeAllCandidates(current) ?: EMPTY
    }

    @Synchronized
    fun isPrefix(prefix: String): Boolean {
        val current = currentHandle()
        return current != 0L && nativeIsPrefix(current, prefix)
    }

    @Synchronized
    fun toOutput(text: String, direction: Int): String {
        val current = currentHandle()
        if (current == 0L) return text
        return nativeToOutput(current, text, direction)
    }

    @Synchronized
    fun english(prefix: String, limit: Int): Array<String> {
        val current = currentHandle()
        if (current == 0L) return emptyArray()
        return nativeEnglish(current, prefix, limit) ?: emptyArray()
    }

    @Synchronized
    fun setLearned(key: String, chars: String) {
        val current = currentHandle()
        if (current != 0L) nativeSetLearned(current, key, chars)
    }

    @Synchronized
    fun clearLearned() {
        val current = currentHandle()
        if (current != 0L) nativeClearLearned(current)
    }

    @Synchronized
    fun learn(buffer: String, codePoint: Int) {
        val current = currentHandle()
        if (current != 0L) nativeLearn(current, buffer, codePoint)
    }

    @Synchronized
    fun setLearningEnabled(enabled: Boolean) {
        val current = currentHandle()
        if (current != 0L) nativeSetLearningEnabled(current, enabled)
    }

    @Synchronized
    fun onVoiceCommitted(text: String) {
        val current = currentHandle()
        if (current != 0L && text.isNotEmpty()) nativeVoiceCommitted(current, text)
    }

    @Synchronized
    fun onBackspace() {
        val current = currentHandle()
        if (current != 0L) nativeVoiceBackspace(current)
    }

    @Synchronized
    fun onManualCommit(text: String) {
        val current = currentHandle()
        if (current != 0L && text.isNotEmpty()) nativeVoiceManualCommit(current, text)
    }

    @Synchronized
    fun flushVoiceLearner() {
        val current = currentHandle()
        if (current != 0L) nativeVoiceFlush(current)
    }

    @Synchronized
    fun saveVoiceLearner(): Boolean {
        val current = currentHandle()
        if (current == 0L) return false
        return nativeVoiceSave(current)
    }

    /** Persist the learned word list off the UI thread (keyboard hide path). */
    fun saveVoiceLearnerAsync() {
        Thread({ saveVoiceLearner() }, "conime-voice-save").apply {
            isDaemon = true
            start()
        }
    }

    @Synchronized
    fun clearVoiceLearner(): Boolean {
        val current = currentHandle()
        if (current == 0L) return false
        return nativeVoiceClear(current)
    }

    data class VoiceLearnerEntry(
        val wrong: String,
        val correct: String,
        val weight: Int,
        val lastSeq: Long
    )

    /** Page through learned corrections newest-first; an empty page means the end. */
    @Synchronized
    fun voiceLearnerEntries(offset: Int, limit: Int): List<VoiceLearnerEntry> {
        val current = currentHandle()
        if (current == 0L || offset < 0 || limit <= 0) return emptyList()
        val raw = try {
            nativeVoiceEntries(current, offset, limit)
        } catch (_: Throwable) {
            null
        } ?: return emptyList()
        if (raw.isEmpty()) return emptyList()
        return raw.split('\u001E').mapNotNull { record ->
            val parts = record.split('\u001F')
            if (parts.size < 4) return@mapNotNull null
            val weight = parts[2].toIntOrNull() ?: return@mapNotNull null
            val lastSeq = parts[3].toLongOrNull() ?: return@mapNotNull null
            VoiceLearnerEntry(parts[0], parts[1], weight, lastSeq)
        }
    }

    /** Delete one learned pair, clear it from memory and persist atomically. */
    @Synchronized
    fun removeVoiceLearnerEntry(wrong: String): Boolean {
        val current = currentHandle()
        if (current == 0L || wrong.isEmpty()) return false
        val removed = try {
            nativeVoiceRemoveEntry(current, wrong)
        } catch (_: Throwable) {
            false
        }
        if (!removed) return false
        return saveVoiceLearner()
    }

    /** Apply learned tone-tolerant homophone corrections before final output. */
    @Synchronized
    fun correctVoiceText(text: String): String {
        val current = currentHandle()
        if (current == 0L || text.isEmpty()) return text
        return try {
            nativeCorrectVoiceText(current, text) ?: text
        } catch (_: Throwable) {
            text
        }
    }

    /** Clean dictation text; works even when the dictionary failed to load. */
    @Synchronized
    fun cleanVoiceText(text: String, chinese: Boolean): String {
        if (isClosed() || text.isEmpty() || !loadLibrary()) return text
        return try {
            nativeCleanVoiceText(text, chinese) ?: text
        } catch (_: Throwable) {
            text
        }
    }

    /** Clean one committed voice segment; forced cuts drop trailing sentence punctuation. */
    @Synchronized
    fun cleanVoiceSegment(text: String, chinese: Boolean, isForcedCut: Boolean): String {
        if (isClosed() || text.isEmpty() || !loadLibrary()) return text
        return try {
            val current = currentHandle()
            if (current != 0L) {
                nativeCleanVoiceSegmentLearned(current, text, chinese, isForcedCut) ?: text
            } else {
                nativeCleanVoiceSegment(text, chinese, isForcedCut) ?: text
            }
        } catch (_: Throwable) {
            text
        }
    }

    private external fun nativeCreate(buffer: ByteBuffer, hotwordsPath: String): Long
    private external fun nativeLoadVoiceLearner(handle: Long, path: String): Boolean
    private external fun nativeVoiceCommitted(handle: Long, text: String)
    private external fun nativeVoiceBackspace(handle: Long)
    private external fun nativeVoiceManualCommit(handle: Long, text: String)
    private external fun nativeVoiceFlush(handle: Long)
    private external fun nativeVoiceSave(handle: Long): Boolean
    private external fun nativeVoiceClear(handle: Long): Boolean
    private external fun nativeVoiceEntries(handle: Long, offset: Int, limit: Int): String?
    private external fun nativeVoiceRemoveEntry(handle: Long, wrong: String): Boolean
    private external fun nativeCorrectVoiceText(handle: Long, text: String): String?
    private external fun nativeCleanVoiceSegmentLearned(
        handle: Long,
        text: String,
        chinese: Boolean,
        isForcedCut: Boolean
    ): String?
    private external fun nativeDestroy(handle: Long)
    private external fun nativeCandidates(handle: Long, prefix: String, traditional: Boolean): IntArray?
    private external fun nativeAllCandidates(handle: Long): IntArray?
    private external fun nativeIsPrefix(handle: Long, prefix: String): Boolean
    private external fun nativeToOutput(handle: Long, text: String, direction: Int): String
    private external fun nativeEnglish(handle: Long, prefix: String, limit: Int): Array<String>?
    private external fun nativeSetLearned(handle: Long, key: String, chars: String)
    private external fun nativeClearLearned(handle: Long)
    private external fun nativeLearn(handle: Long, buffer: String, codePoint: Int)
    private external fun nativeSetLearningEnabled(handle: Long, enabled: Boolean)
    private external fun nativeCleanVoiceText(text: String, chinese: Boolean): String?
    private external fun nativeCleanVoiceSegment(text: String, chinese: Boolean, isForcedCut: Boolean): String?

    /** Remove a duplicated prefix caused by the 400 ms forced-cut audio overlap. */
    fun mergeSegmentOverlap(prevTail: String, currText: String): String {
        if (isClosed() || prevTail.isEmpty() || currText.isEmpty() || !loadLibrary()) return currText
        return try {
            nativeMergeSegmentOverlap(prevTail, currText) ?: currText
        } catch (_: Throwable) {
            currText
        }
    }

    private external fun nativeMergeSegmentOverlap(prevTail: String, currText: String): String?

    private val EMPTY = IntArray(0)

    private const val STATE_UNLOADED = 0
    private const val STATE_READY = 1
    private const val STATE_FAILED = 2
}
