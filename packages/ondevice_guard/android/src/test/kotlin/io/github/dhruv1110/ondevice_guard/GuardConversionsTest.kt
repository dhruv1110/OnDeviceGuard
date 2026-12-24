package io.github.dhruv1110.ondevice_guard

import io.github.dhruv1110.ondeviceguard.*
import kotlin.test.*

class GuardConversionsTest {
    @Test fun everyDetectorAndActionKeepsItsMeaning() {
        GuardDetector.entries.forEach { value ->
            assertEquals(value.name, value.toNative().name)
            assertEquals(value, value.toNative().toFlutter())
        }
        GuardAction.entries.forEach { value ->
            assertEquals(value.name, value.toNative().name)
            assertEquals(value, value.toNative().toFlutter())
        }
        GuardUnavailable.entries.forEach { value ->
            assertEquals(value.name, value.toNative().name)
        }
    }

    @Test fun everyResultEnumKeepsItsMeaning() {
        Status.entries.forEach { assertEquals(it.name, it.toFlutter().name) }
        CoverageState.entries.forEach { assertEquals(it.name, it.toFlutter().name) }
        CancelAck.entries.forEach { assertEquals(it.name, it.toFlutter().name) }
        GuardStreamEmitMode.entries.forEach { assertEquals(it.name, it.toNative().name) }
        GuardUnboundedCustomMode.entries.forEach { assertEquals(it.name, it.toNative().name) }
        GuardAdapterProfile.entries.forEach {
            assertEquals(it.name, it.toNative().name)
            assertEquals(it, it.toNative().toFlutter())
        }
        GuardAdapterFailureReason.entries.forEach { assertEquals(it.name, it.toNative().name) }
        SubmitAck.entries.forEach { assertEquals(it.name, it.toFlutter().name) }
    }

    @Test fun policyConversionPreservesRuleSemantics() {
        val policy = GuardPolicy(
            "custom", "v1", listOf(
                GuardRule(
                    "rule", GuardDetector.CUSTOM_REGEX, true, GuardAction.BLOCK,
                    GuardUnavailable.NEEDS_REVIEW, "synthetic", listOf("allowed"),
                ),
            ),
        ).toNative()
        assertEquals("custom", policy.id)
        assertEquals("v1", policy.version)
        val rule = policy.rules.single()
        assertEquals(Detector.CUSTOM_REGEX, rule.detector)
        assertEquals(Action.BLOCK, rule.onMatch)
        assertEquals(Unavailable.NEEDS_REVIEW, rule.onUnavailable)
        assertEquals("synthetic", rule.pattern)
        assertEquals(listOf("allowed"), rule.allowlist)
    }
}
