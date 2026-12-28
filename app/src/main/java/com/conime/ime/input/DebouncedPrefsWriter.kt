package com.conime.ime.input

import android.content.SharedPreferences
import android.os.Handler
import android.os.Looper
import java.util.concurrent.Executor
import java.util.concurrent.Executors
import java.util.concurrent.RejectedExecutionException

/**
 * Coalesces frequent in-memory learning updates into one asynchronous
 * SharedPreferences write.
 *
 * Callers only mark the state dirty on the hot path; [snapshot] is invoked on
 * the single background writer thread after a 2.5 s quiet period or an explicit
 * [flush]. Serialising on that thread keeps candidate selection free of string
 * building and disk/XML work. All writes run in FIFO order on one executor so
 * an older snapshot can never overwrite a newer one.
 */
internal class DebouncedPrefsWriter(
    private val snapshot: () -> String,
    private val schedule: (Runnable, Long) -> Unit,
    private val cancel: (Runnable) -> Unit,
    private val executor: Executor,
    private val write: (String) -> Unit,
    private val shutdown: () -> Unit
) {
    private val lock = Any()
    private var dirty = false
    private var closed = false
    private val debouncedFlush = Runnable { flush() }

    /** Mark the in-memory state as changed and restart the debounce timer. */
    fun markDirty() {
        synchronized(lock) {
            if (closed) return
            dirty = true
        }
        cancel(debouncedFlush)
        schedule(debouncedFlush, DEBOUNCE_MS)
    }

    /** Cancel the pending timer and persist the latest snapshot if dirty. */
    fun flush() {
        cancel(debouncedFlush)
        enqueue(allowClosed = false)
    }

    /**
     * Persist any pending change and reject further writes. The executor is
     * shut down gracefully, so the queued final write still completes.
     */
    fun flushAndShutdown() {
        cancel(debouncedFlush)
        synchronized(lock) { closed = true }
        enqueue(allowClosed = true)
        shutdown()
    }

    private fun enqueue(allowClosed: Boolean) {
        synchronized(lock) {
            if ((!allowClosed && closed) || !dirty) return
        }
        try {
            executor.execute {
                val payload = synchronized(lock) {
                    if (!dirty) return@execute
                    val data = snapshot()
                    dirty = false
                    data
                }
                write(payload)
            }
        } catch (_: RejectedExecutionException) {
            // The writer is already shut down; there is no live owner left to save.
        }
    }

    companion object {
        private const val DEBOUNCE_MS = 2_500L
        private val mainHandler: Handler by lazy { Handler(Looper.getMainLooper()) }

        fun forPrefs(
            prefs: SharedPreferences,
            key: String,
            snapshot: () -> String
        ): DebouncedPrefsWriter {
            val executor = Executors.newSingleThreadExecutor { runnable ->
                Thread(runnable, "conime-prefs-save").apply { isDaemon = true }
            }
            return DebouncedPrefsWriter(
                snapshot = snapshot,
                schedule = { task, delay -> mainHandler.postDelayed(task, delay) },
                cancel = { task -> mainHandler.removeCallbacks(task) },
                executor = executor,
                write = { data -> prefs.edit().putString(key, data).apply() },
                shutdown = { executor.shutdown() }
            )
        }
    }
}
