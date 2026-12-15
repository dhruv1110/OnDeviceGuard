package io.github.dhruv1110.ondevice_guard

import io.github.dhruv1110.ondeviceguard.*
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.async
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import java.util.concurrent.atomic.AtomicInteger
import kotlin.test.*

class GuardBridgeLifecycleTest {
    private class FakeEngine(
        pendingShutdown: Boolean = false,
        val capabilityFailure: GuardException? = null,
        val shutdownFailure: GuardException? = null,
    ) : GuardEngine(NoHandle) {
        val shutdownEntered = CompletableDeferred<Unit>()
        val finishShutdown = CompletableDeferred<Unit>().apply {
            if (!pendingShutdown) complete(Unit)
        }
        val shutdowns = AtomicInteger()
        val destructions = AtomicInteger()

        override fun maxInputBytes() = 262144u

        override fun capabilities(): Capabilities {
            capabilityFailure?.let { throw it }
            return Capabilities(
                1u, "test", "strictLocal", emptyList(), emptyList(), false, false, false, false,
            )
        }

        override suspend fun shutdown() {
            shutdowns.incrementAndGet()
            shutdownEntered.complete(Unit)
            finishShutdown.await()
            shutdownFailure?.let { throw it }
        }

        override fun destroy() {
            destructions.incrementAndGet()
        }
    }

    @Test fun concurrentCloseJoinsOneShutdownAndDisposal() = runBlocking {
        withTimeout(10000) {
            val engine = FakeEngine(pendingShutdown = true)
            val bridge = GuardBridge({ engine }, { true })
            val id = bridge.createEngine(null, false).engineId
            val first = async { bridge.close(id) }
            engine.shutdownEntered.await()
            val second = async { bridge.close(id) }
            engine.finishShutdown.complete(Unit)
            first.await()
            second.await()
            bridge.close(id)
            assertEquals(1, engine.shutdowns.get())
            assertEquals(1, engine.destructions.get())
            bridge.detach().join()
        }
    }

    @Test fun cancellationOfCloseCallerCannotAbandonTeardown() = runBlocking {
        withTimeout(10000) {
            val engine = FakeEngine(pendingShutdown = true)
            val bridge = GuardBridge({ engine }, { true })
            val id = bridge.createEngine(null, false).engineId
            val first = async { bridge.close(id) }
            engine.shutdownEntered.await()
            first.cancel()
            val second = async { bridge.close(id) }
            engine.finishShutdown.complete(Unit)
            first.join()
            second.await()
            assertEquals(1, engine.shutdowns.get())
            assertEquals(1, engine.destructions.get())
            bridge.detach().join()
        }
    }

    @Test fun detachDrainsExistingCloseAndOtherSessions() = runBlocking {
        withTimeout(10000) {
            val firstEngine = FakeEngine(pendingShutdown = true)
            val secondEngine = FakeEngine()
            val engines = ArrayDeque(listOf(firstEngine, secondEngine))
            val bridge = GuardBridge({ engines.removeFirst() }, { true })
            val firstId = bridge.createEngine(null, false).engineId
            bridge.createEngine(null, false)
            val close = async { bridge.close(firstId) }
            firstEngine.shutdownEntered.await()
            val detach = bridge.detach()
            assertSame(detach, bridge.detach())
            firstEngine.finishShutdown.complete(Unit)
            close.await()
            detach.join()
            for (engine in listOf(firstEngine, secondEngine)) {
                assertEquals(1, engine.shutdowns.get())
                assertEquals(1, engine.destructions.get())
            }
            val error = assertFailsWith<FlutterError> { bridge.createEngine(null, false) }
            assertEquals("Closed", error.code)

            // Plugin reattachment constructs a new bridge, with a live teardown scope.
            val reattachedEngine = FakeEngine()
            val reattached = GuardBridge({ reattachedEngine }, { true })
            reattached.createEngine(null, false)
            reattached.detach().join()
            assertEquals(1, reattachedEngine.destructions.get())
        }
    }

    @Test fun completedCloseRestoresEngineCapacity() = runBlocking {
        withTimeout(10000) {
            val bridge = GuardBridge({ FakeEngine() }, { true })
            val ids = List(4) { bridge.createEngine(null, false).engineId }
            val error = assertFailsWith<FlutterError> { bridge.createEngine(null, false) }
            assertEquals("ResourceLimit", error.code)
            bridge.close(ids.first())
            bridge.createEngine(null, false)
            bridge.detach().join()
        }
    }

    @Test fun partialCreationFailureDisposesTheEngineAndPreservesItsCode() = runBlocking {
        val engine = FakeEngine(
            capabilityFailure = GuardException.InvalidConfiguration("deadlineMsOutOfRange"),
        )
        val bridge = GuardBridge({ engine }, { true })
        val error = assertFailsWith<FlutterError> { bridge.createEngine(null, false) }
        assertEquals("InvalidConfiguration", error.code)
        assertEquals("deadlineMsOutOfRange", error.details)
        assertEquals(1, engine.shutdowns.get())
        assertEquals(1, engine.destructions.get())
        bridge.detach().join()
    }

    @Test fun shutdownFailureStillDisposesAndReportsTheOriginalCode() = runBlocking {
        val engine = FakeEngine(shutdownFailure = GuardException.Closed())
        val bridge = GuardBridge({ engine }, { true })
        val id = bridge.createEngine(null, false).engineId
        val error = assertFailsWith<FlutterError> { bridge.close(id) }
        assertEquals("Closed", error.code)
        assertEquals(1, engine.destructions.get())
        bridge.detach().join()
    }
}
