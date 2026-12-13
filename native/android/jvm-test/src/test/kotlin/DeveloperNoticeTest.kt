package io.github.dhruv1110.ondeviceguard

import kotlinx.coroutines.runBlocking
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue
import java.util.Collections
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit

class DeveloperNoticeTest {
    @Test
    fun hostReleaseAndFlutterProfileStaySilentAndDebugClaimsOnce() {
        val messages = Collections.synchronizedList(mutableListOf<String>())
        OnDeviceGuardDeveloperNotice.configure(false) { messages.add(it) }
        GuardEngine(null).use {
            // A release host suppresses the constructor even when Rust itself was built in dev.
            assertTrue(messages.isEmpty())
            runBlocking { it.shutdown() }
        }
        OnDeviceGuardDeveloperNotice.configure(true) { messages.add(it) }
        GuardEngine(null, showDeveloperNotice = false).use {
            OnDeviceGuardDeveloperNotice.showIfDebug(false)
            assertTrue(messages.isEmpty())
            runBlocking { it.shutdown() }
        }
        val start = CountDownLatch(1)
        val pool = Executors.newFixedThreadPool(16)
        try {
            val attempts = List(16) {
                pool.submit {
                    start.await()
                    GuardEngine(null).use { engine -> runBlocking { engine.shutdown() } }
                }
            }
            start.countDown()
            attempts.forEach { it.get(30, TimeUnit.SECONDS) }
        } finally {
            pool.shutdownNow()
        }
        assertEquals(1, messages.size)
        assertTrue(messages.single().contains("https://tinyurl.com/ondeviceguard-feedback"))
        // Simulate a new Flutter engine/isolate attachment in the same native process.
        OnDeviceGuardDeveloperNotice.configure(true) { messages.add(it) }
        OnDeviceGuardDeveloperNotice.showIfDebug(true)
        assertEquals(1, messages.size)
    }
}
