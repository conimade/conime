package com.conime.ime.input

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.concurrent.Executor

class DebouncedPrefsWriterTest {

    private class FakeScheduler {
        val pending = mutableListOf<Pair<Runnable, Long>>()

        fun schedule(task: Runnable, delayMs: Long) {
            cancel(task)
            pending.add(task to delayMs)
        }

        fun cancel(task: Runnable) {
            pending.removeAll { it.first === task }
        }

        fun runDue() {
            val tasks = pending.toList()
            pending.clear()
            tasks.forEach { it.first.run() }
        }
    }

    private class QueuedExecutor : Executor {
        val tasks = ArrayDeque<Runnable>()

        override fun execute(command: Runnable) {
            tasks.addLast(command)
        }

        fun drain() {
            while (tasks.isNotEmpty()) tasks.removeFirst().run()
        }
    }

    @Test
    fun rapidSelectionsCoalesceIntoOneDebouncedBackgroundWrite() {
        val scheduler = FakeScheduler()
        val executor = QueuedExecutor()
        var snapshotCalls = 0
        var latest = ""
        val writes = ArrayList<String>()
        val writer = DebouncedPrefsWriter(
            snapshot = {
                snapshotCalls++
                latest
            },
            schedule = scheduler::schedule,
            cancel = scheduler::cancel,
            executor = executor,
            write = { writes.add(it) },
            shutdown = {}
        )

        repeat(50) { index ->
            latest = "选字-$index"
            writer.markDirty()
        }

        // Nothing is serialised or written while the user is selecting candidates.
        assertEquals(0, snapshotCalls)
        assertTrue(writes.isEmpty())
        assertEquals(1, scheduler.pending.size)
        assertEquals(2_500L, scheduler.pending.single().second)

        // Only when the debounce timer fires does one background task run.
        scheduler.runDue()
        assertEquals(0, snapshotCalls)
        executor.drain()

        assertEquals(1, snapshotCalls)
        assertEquals(listOf("选字-49"), writes)
        assertTrue(scheduler.pending.isEmpty())
    }

    @Test
    fun flushPersistsImmediatelyAndCancelsPendingTimer() {
        val scheduler = FakeScheduler()
        val executor = QueuedExecutor()
        val writes = ArrayList<String>()
        var latest = "before"
        val writer = DebouncedPrefsWriter(
            snapshot = { latest },
            schedule = scheduler::schedule,
            cancel = scheduler::cancel,
            executor = executor,
            write = { writes.add(it) },
            shutdown = {}
        )

        writer.markDirty()
        latest = "after"
        writer.flush()

        assertTrue(scheduler.pending.isEmpty())
        assertTrue(writes.isEmpty())
        executor.drain()
        assertEquals(listOf("after"), writes)

        // Clean flush must not schedule or perform another write.
        writer.flush()
        assertTrue(executor.tasks.isEmpty())
        assertEquals(1, writes.size)
    }

    @Test
    fun flushAndShutdownWritesFinalSnapshotAndRejectsLaterChanges() {
        val scheduler = FakeScheduler()
        val executor = QueuedExecutor()
        val writes = ArrayList<String>()
        var latest = "first"
        var shutdownCalls = 0
        val writer = DebouncedPrefsWriter(
            snapshot = { latest },
            schedule = scheduler::schedule,
            cancel = scheduler::cancel,
            executor = executor,
            write = { writes.add(it) },
            shutdown = { shutdownCalls++ }
        )

        writer.markDirty()
        latest = "final"
        writer.flushAndShutdown()
        assertEquals(1, shutdownCalls)
        writer.markDirty()
        executor.drain()

        assertEquals(listOf("final"), writes)
        assertTrue(scheduler.pending.isEmpty())
    }
}
