package com.conime.ime.input

import android.content.Context
import android.graphics.Paint
import android.os.Build
import android.os.Process
import java.io.File
import java.io.FileInputStream
import java.io.FileOutputStream
import java.nio.ByteBuffer
import java.util.Arrays
import java.util.Locale
import java.util.Objects

/**
 * Process-wide glyph availability cache.
 *
 * Paint.hasGlyph is accurate but costs ~15-30 µs for a character it has not
 * seen before, and the dictionaries contain 44k distinct candidate characters.
 * Results are kept compactly (two BMP bitsets plus sorted non-BMP arrays),
 * persisted to the app's files directory (keyed by build + locale so an OTA
 * that changes system fonts invalidates it), and filled on a low-priority
 * background thread after startup.
 *
 * Probing happens outside [lock], using one Paint per thread, so the UI thread
 * never waits for a background hasGlyph call.
 */
internal object GlyphCache {

    private const val MAGIC = 0x474C5946  // "GLYF"
    private const val VERSION = 2
    private const val FILE_NAME = "glyph_cache_v2.bin"
    private const val BMP_BYTES = 8192
    private const val MAX_NON_BMP = 100_000
    private const val HEADER_BYTES = 4 + 4 + 8 + BMP_BYTES * 2 + 4
    private const val NON_BMP_ENTRY_BYTES = 5

    private val lock = Any()
    private val paint = ThreadLocal.withInitial { Paint() }
    @Volatile
    private var prewarmComplete = false
    private var initialized = false
    private var prewarmStarted = false
    private var file: File? = null
    private var fingerprint = 0L
    private var bmpSupported = ByteArray(BMP_BYTES)
    private var bmpUnsupported = ByteArray(BMP_BYTES)
    private var nonBmpCps = IntArray(0)
    private var nonBmpSupported = BooleanArray(0)
    private val nonBmpPending = HashMap<Int, Boolean>()
    private var dirty = false

    fun initialize(context: Context) {
        synchronized(lock) {
            if (initialized) return
            initialized = true
            fingerprint = Objects.hash(
                Build.FINGERPRINT,
                Build.VERSION.SDK_INT,
                Locale.getDefault().toLanguageTag()
            ).toLong()
            val target = File(context.applicationContext.filesDir, FILE_NAME)
            file = target
            loadLocked(target)
        }
    }

    /** Starts the one-time background fill of every dictionary character. */
    fun startPrewarm() {
        synchronized(lock) {
            if (!initialized || prewarmStarted) return
            prewarmStarted = true
        }
        Thread({
            try {
                Thread.sleep(600L)
                Process.setThreadPriority(Process.THREAD_PRIORITY_BACKGROUND)
                val points = NativeCore.allCandidates()
                var processed = 0
                for (codePoint in points) {
                    isSupported(codePoint)
                    processed++
                    if (processed and 0xFF == 0) Thread.yield()
                }
                flush()
                prewarmComplete = true
            } catch (_: Throwable) {
                // Best effort only; the synchronous fallback still works.
            }
        }, "conime-glyph-cache").apply {
            isDaemon = true
            start()
        }
    }

    /** True once the background pass over every dictionary character has finished. */
    fun isPrewarmComplete(): Boolean = prewarmComplete

    fun isSupported(codePoint: Int): Boolean {
        synchronized(lock) {
            if (!initialized) return true
            if (codePoint in 0..0xFFFF) {
                val index = codePoint shr 3
                val bit = 1 shl (codePoint and 7)
                if ((bmpSupported[index].toInt() and bit) != 0) return true
                if ((bmpUnsupported[index].toInt() and bit) != 0) return false
            } else {
                nonBmpPending[codePoint]?.let { return it }
                val found = Arrays.binarySearch(nonBmpCps, codePoint)
                if (found >= 0) return nonBmpSupported[found]
            }
        }
        val supported = check(codePoint)
        synchronized(lock) {
            if (codePoint in 0..0xFFFF) {
                val index = codePoint shr 3
                val bit = 1 shl (codePoint and 7)
                if (supported) {
                    bmpSupported[index] = (bmpSupported[index].toInt() or bit).toByte()
                } else {
                    bmpUnsupported[index] = (bmpUnsupported[index].toInt() or bit).toByte()
                }
            } else {
                nonBmpPending[codePoint] = supported
            }
            dirty = true
        }
        return supported
    }

    private fun check(codePoint: Int): Boolean =
        try {
            paint.get().hasGlyph(String(Character.toChars(codePoint)))
        } catch (_: Throwable) {
            true
        }

    private fun loadLocked(target: File) {
        if (!target.exists()) return
        try {
            val bytes = FileInputStream(target).use { it.readBytes() }
            if (bytes.size < HEADER_BYTES) return
            val buffer = ByteBuffer.wrap(bytes)
            if (buffer.int != MAGIC) return
            if (buffer.int != VERSION) return
            if (buffer.long != fingerprint) return
            val supported = ByteArray(BMP_BYTES)
            val unsupported = ByteArray(BMP_BYTES)
            buffer.get(supported)
            buffer.get(unsupported)
            val count = buffer.int
            if (count < 0 || count > MAX_NON_BMP) return
            if (buffer.remaining() < count * NON_BMP_ENTRY_BYTES) return
            val cps = IntArray(count)
            val flags = BooleanArray(count)
            var previous = -1
            for (index in 0 until count) {
                val codePoint = buffer.int
                if (codePoint <= previous) return
                previous = codePoint
                cps[index] = codePoint
                flags[index] = buffer.get() != 0.toByte()
            }
            bmpSupported = supported
            bmpUnsupported = unsupported
            nonBmpCps = cps
            nonBmpSupported = flags
            nonBmpPending.clear()
            dirty = false
        } catch (_: Throwable) {
            // Corrupt cache: start fresh, the prewarm fills it again.
        }
    }

    fun flush() {
        val target: File
        val fp: Long
        val supported: ByteArray
        val unsupported: ByteArray
        val cpsSnapshot: IntArray
        val flagsSnapshot: BooleanArray
        synchronized(lock) {
            if (!dirty || !initialized) return
            val current = file ?: return
            dirty = false
            if (nonBmpPending.isNotEmpty()) {
                val merged = HashMap<Int, Boolean>(nonBmpCps.size + nonBmpPending.size)
                for (index in nonBmpCps.indices) merged[nonBmpCps[index]] = nonBmpSupported[index]
                for ((codePoint, ok) in nonBmpPending) merged[codePoint] = ok
                val cps = merged.keys.toIntArray()
                cps.sort()
                val flags = BooleanArray(cps.size) { merged[cps[it]] == true }
                nonBmpCps = cps
                nonBmpSupported = flags
                nonBmpPending.clear()
            }
            target = current
            fp = fingerprint
            supported = bmpSupported.copyOf()
            unsupported = bmpUnsupported.copyOf()
            cpsSnapshot = nonBmpCps
            flagsSnapshot = nonBmpSupported
        }
        try {
            val size = HEADER_BYTES + cpsSnapshot.size * NON_BMP_ENTRY_BYTES
            val bytes = ByteArray(size)
            val buffer = ByteBuffer.wrap(bytes)
            buffer.putInt(MAGIC)
            buffer.putInt(VERSION)
            buffer.putLong(fp)
            buffer.put(supported)
            buffer.put(unsupported)
            buffer.putInt(cpsSnapshot.size)
            for (index in cpsSnapshot.indices) {
                buffer.putInt(cpsSnapshot[index])
                buffer.put(if (flagsSnapshot[index]) 1.toByte() else 0.toByte())
            }
            val temp = File(target.parentFile, target.name + ".tmp")
            FileOutputStream(temp).use { it.write(bytes) }
            if (!temp.renameTo(target)) {
                target.delete()
                temp.renameTo(target)
            }
        } catch (_: Throwable) {
            synchronized(lock) { dirty = true }
        }
    }
}
