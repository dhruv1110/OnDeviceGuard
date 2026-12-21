package io.github.dhruv1110.ondevice_guard.lifecycle

import io.github.dhruv1110.ondeviceguard.*
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.async
import kotlinx.coroutines.runBlocking
import kotlin.test.*

class OwnedEvaluationTest {
    private class FakeHandle : EvaluationHandle(NoHandle) {
        val entered = CompletableDeferred<Unit>()
        val completion = CompletableDeferred<EvaluationResult>()
        var releases = 0
        var destructions = 0

        override suspend fun result(): EvaluationResult {
            check(destructions == 0) { "Native wrapper destroyed before result entry" }
            entered.complete(Unit)
            return completion.await()
        }

        override fun release() {
            check(destructions == 0)
            releases += 1
            completion.completeExceptionally(GuardException.ReleasedReference())
        }

        override fun destroy() {
            destructions += 1
        }
    }

    private fun canceledResult() = EvaluationResult(
        "job", "snapshot", "policy", "1", Status.CANCELED, Action.NEEDS_REVIEW,
        emptyList(), emptyList(), emptyList(), 0u, 0u,
    )

    @Test fun releaseBeforeNativeEntryKeepsWrapperAlive() = runBlocking {
        val handle = FakeHandle()
        val owner = OwnedEvaluation(handle)
        val lease = assertNotNull(owner.acquireResult())

        owner.release()
        assertEquals(1, handle.releases)
        assertEquals(0, handle.destructions)
        assertNull(owner.acquireResult())
        try {
            assertFailsWith<GuardException.ReleasedReference> { lease.result() }
        } finally {
            lease.close()
        }
        owner.release()
        lease.close()
        assertEquals(1, handle.releases)
        assertEquals(1, handle.destructions)
    }

    @Test fun releaseWhileAwaitingPreservesReleasedReference() = runBlocking {
        val handle = FakeHandle()
        val owner = OwnedEvaluation(handle)
        val lease = assertNotNull(owner.acquireResult())
        val result = async(start = CoroutineStart.UNDISPATCHED) {
            try {
                runCatching { lease.result() }
            } finally {
                lease.close()
            }
        }
        handle.entered.await()
        owner.release()
        assertIs<GuardException.ReleasedReference>(result.await().exceptionOrNull())
        assertEquals(1, handle.releases)
        assertEquals(1, handle.destructions)
    }

    @Test fun shutdownDisposalPreservesAdmittedTerminalMetadata() = runBlocking {
        val handle = FakeHandle()
        val owner = OwnedEvaluation(handle)
        val lease = assertNotNull(owner.acquireResult())

        // Shutdown can complete between lease acquisition and the first FFI call.
        owner.disposeAfterShutdown()
        assertNull(owner.acquireResult())
        assertEquals(0, handle.releases)
        assertEquals(0, handle.destructions)
        val expected = canceledResult()
        handle.completion.complete(expected)
        assertEquals(expected, lease.result())
        lease.close()
        owner.disposeAfterShutdown()
        assertEquals(1, handle.releases)
        assertEquals(1, handle.destructions)
    }

    @Test fun disposalWaitsForEveryReaderAndIsIdempotent() {
        val handle = FakeHandle()
        val owner = OwnedEvaluation(handle)
        val first = assertNotNull(owner.acquireResult())
        val second = assertNotNull(owner.acquireResult())
        owner.disposeAfterShutdown()
        first.close()
        first.close()
        assertEquals(0, handle.destructions)
        second.close()
        owner.release()
        assertEquals(1, handle.releases)
        assertEquals(1, handle.destructions)
    }

    @Test fun canceledWaitStillDropsItsLease() = runBlocking {
        val handle = FakeHandle()
        val owner = OwnedEvaluation(handle)
        val lease = assertNotNull(owner.acquireResult())
        val result = async(start = CoroutineStart.UNDISPATCHED) {
            try {
                lease.result()
            } finally {
                lease.close()
            }
        }
        handle.entered.await()
        owner.disposeAfterShutdown()
        result.cancel()
        result.join()
        assertEquals(1, handle.releases)
        assertEquals(1, handle.destructions)
    }
}
