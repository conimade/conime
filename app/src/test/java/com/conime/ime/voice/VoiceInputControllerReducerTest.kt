package com.conime.ime.voice

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class VoiceInputControllerReducerTest {

    private fun started(sessionId: Int = 1): VoiceState =
        reduce(VoiceState.Idle(sessionId - 1), VoiceEvent.Start(sessionId)).state

    @Test
    fun listeningCommitsThenFinalizesAndReturnsToIdle() {
        var state = started()
        assertTrue(state is VoiceState.Listening)

        var transition = reduce(state, VoiceEvent.Partial(1, 0, "你"))
        state = transition.state
        assertEquals(listOf(VoiceEffect.PartialResult(0, "你")), transition.effects)

        transition = reduce(state, VoiceEvent.SegmentCommit(1, 0, " 你好 "))
        state = transition.state
        assertEquals(listOf(VoiceEffect.SegmentCommit(0, "你好")), transition.effects)
        assertEquals(1, (state as VoiceState.Listening).segmentCursor)
        assertEquals(0, state.lastCommittedSegmentId)
        assertTrue(state.anySegment)

        // Duplicate commit of the same segment is ignored.
        transition = reduce(state, VoiceEvent.SegmentCommit(1, 0, "你好"))
        assertEquals(state, transition.state)
        assertTrue(transition.effects.isEmpty())

        // Stale preview from the already committed segment is dropped.
        transition = reduce(state, VoiceEvent.Partial(1, 0, "旧"))
        assertEquals(state, transition.state)
        assertTrue(transition.effects.isEmpty())

        transition = reduce(state, VoiceEvent.Stop(1))
        state = transition.state
        assertTrue(state is VoiceState.Finalizing)
        assertTrue(VoiceEffect.StopEngine in transition.effects)
        assertTrue(VoiceEffect.ScheduleSafetyTimeout in transition.effects)

        transition = reduce(state, VoiceEvent.SessionComplete(1))
        assertEquals(VoiceState.Idle(1), transition.state)
        assertEquals(
            listOf(VoiceEffect.FinalSessionComplete, VoiceEffect.Finished),
            transition.effects,
        )
    }

    @Test
    fun staleSessionTokenCannotCommitIntoNewSession() {
        val state = started(2)
        val staleCommit = reduce(state, VoiceEvent.SegmentCommit(1, 0, "串框"))
        assertEquals(state, staleCommit.state)
        assertTrue(staleCommit.effects.isEmpty())

        val stalePartial = reduce(state, VoiceEvent.Partial(1, 0, "旧"))
        assertEquals(state, stalePartial.state)
        assertTrue(stalePartial.effects.isEmpty())

        val staleComplete = reduce(state, VoiceEvent.SessionComplete(1))
        assertEquals(state, staleComplete.state)
        assertTrue(staleComplete.effects.isEmpty())
    }

    @Test
    fun cancelAdvancesSessionTokenAndReturnsToIdle() {
        val listening = started(1)
        val canceled = reduce(listening, VoiceEvent.Cancel(1))
        assertEquals(VoiceState.Canceled(2), canceled.state)
        assertTrue(VoiceEffect.CancelEngine in canceled.effects)
        assertTrue(VoiceEffect.ClearSafetyTimeout in canceled.effects)

        val ack = reduce(canceled.state, VoiceEvent.AckCancel(2))
        assertEquals(VoiceState.Idle(2), ack.state)

        // A fresh session must use the next token (3), not reuse old ids.
        val wrong = reduce(ack.state, VoiceEvent.Start(2))
        assertEquals(ack.state, wrong.state)
        val fresh = reduce(ack.state, VoiceEvent.Start(3))
        assertTrue(fresh.state is VoiceState.Listening)
        assertEquals(3, fresh.state.sessionId)
    }

    @Test
    fun safetyTimeoutFlushesTailAndCompletes() {
        var state = started(1)
        state = reduce(state, VoiceEvent.Partial(1, 2, "尾巴")).state
        state = reduce(state, VoiceEvent.Stop(1)).state
        val timeout = reduce(state, VoiceEvent.SafetyTimeout(1))
        assertEquals(VoiceState.Idle(1), timeout.state)
        assertEquals(
            listOf(
                VoiceEffect.SegmentCommit(2, "尾巴"),
                VoiceEffect.FinalSessionComplete,
                VoiceEffect.Finished,
            ),
            timeout.effects,
        )
    }

    @Test
    fun sessionCompleteWithoutSegmentsReportsNoMatch() {
        val state = reduce(started(1), VoiceEvent.Stop(1)).state
        val done = reduce(state, VoiceEvent.SessionComplete(1))
        assertEquals(VoiceState.Idle(1), done.state)
        assertEquals(
            listOf(VoiceEffect.NoMatchError, VoiceEffect.Finished),
            done.effects,
        )
    }

    @Test
    fun newerPreviewSurvivesOlderSegmentCommit() {
        var state = started(1)
        state = reduce(state, VoiceEvent.Partial(1, 1, "下一段")).state
        val commit = reduce(state, VoiceEvent.SegmentCommit(1, 0, "上一段"))
        val next = commit.state as VoiceState.Listening
        assertEquals("下一段", next.partial)
        assertEquals(1, next.partialSegmentId)
        assertEquals(1, next.segmentCursor)
        assertFalse(next.anySegment.not())
    }
}
