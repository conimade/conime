package com.conime.ime.input

import android.content.Context
import android.os.ParcelFileDescriptor
import java.nio.ByteBuffer
import java.nio.channels.FileChannel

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

    @Volatile
    private var handle = 0L

    // Keep the mapping reachable for as long as the native core uses it.
    @Volatile
    private var mapping: ByteBuffer? = null

    @Volatile
    private var state = STATE_UNLOADED

    @Volatile
    private var libraryLoaded = false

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
        if (state != STATE_UNLOADED) return state == STATE_READY
        state = STATE_FAILED
        try {
            if (!loadLibrary()) return false
            val descriptor = context.assets.openFd(ASSET)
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
            val created = nativeCreate(buffer)
            if (created == 0L) return false
            mapping = buffer
            handle = created
            state = STATE_READY
        } catch (_: Throwable) {
            // A missing or unreadable core must never crash the IME.
        }
        return state == STATE_READY
    }

    fun candidates(prefix: String, traditional: Boolean): IntArray {
        val current = handle
        if (current == 0L) return EMPTY
        return nativeCandidates(current, prefix, traditional) ?: EMPTY
    }

    fun allCandidates(): IntArray {
        val current = handle
        if (current == 0L) return EMPTY
        return nativeAllCandidates(current) ?: EMPTY
    }

    fun isPrefix(prefix: String): Boolean {
        val current = handle
        return current != 0L && nativeIsPrefix(current, prefix)
    }

    fun toOutput(text: String, direction: Int): String {
        val current = handle
        if (current == 0L) return text
        return nativeToOutput(current, text, direction)
    }

    fun english(prefix: String, limit: Int): String {
        val current = handle
        if (current == 0L) return ""
        return nativeEnglish(current, prefix, limit)
    }

    fun setLearned(key: String, chars: String) {
        val current = handle
        if (current != 0L) nativeSetLearned(current, key, chars)
    }

    fun clearLearned() {
        val current = handle
        if (current != 0L) nativeClearLearned(current)
    }

    fun learn(buffer: String, codePoint: Int) {
        val current = handle
        if (current != 0L) nativeLearn(current, buffer, codePoint)
    }

    fun setLearningEnabled(enabled: Boolean) {
        val current = handle
        if (current != 0L) nativeSetLearningEnabled(current, enabled)
    }

    /** Clean dictation text; works even when the dictionary failed to load. */
    fun cleanVoiceText(text: String, chinese: Boolean): String {
        if (text.isEmpty() || !loadLibrary()) return text
        return try {
            nativeCleanVoiceText(text, chinese) ?: text
        } catch (_: Throwable) {
            text
        }
    }

    /** Clean one committed voice segment; forced cuts drop trailing sentence punctuation. */
    fun cleanVoiceSegment(text: String, chinese: Boolean, isForcedCut: Boolean): String {
        if (text.isEmpty() || !loadLibrary()) return text
        return try {
            nativeCleanVoiceSegment(text, chinese, isForcedCut) ?: text
        } catch (_: Throwable) {
            text
        }
    }

    private external fun nativeCreate(buffer: ByteBuffer): Long
    private external fun nativeDestroy(handle: Long)
    private external fun nativeCandidates(handle: Long, prefix: String, traditional: Boolean): IntArray?
    private external fun nativeAllCandidates(handle: Long): IntArray?
    private external fun nativeIsPrefix(handle: Long, prefix: String): Boolean
    private external fun nativeToOutput(handle: Long, text: String, direction: Int): String
    private external fun nativeEnglish(handle: Long, prefix: String, limit: Int): String
    private external fun nativeSetLearned(handle: Long, key: String, chars: String)
    private external fun nativeClearLearned(handle: Long)
    private external fun nativeLearn(handle: Long, buffer: String, codePoint: Int)
    private external fun nativeSetLearningEnabled(handle: Long, enabled: Boolean)
    private external fun nativeCleanVoiceText(text: String, chinese: Boolean): String?
    private external fun nativeCleanVoiceSegment(text: String, chinese: Boolean, isForcedCut: Boolean): String?

    /** Remove a duplicated prefix caused by the 400 ms forced-cut audio overlap. */
    fun mergeSegmentOverlap(prevTail: String, currText: String): String {
        if (prevTail.isEmpty() || currText.isEmpty() || !loadLibrary()) return currText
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
