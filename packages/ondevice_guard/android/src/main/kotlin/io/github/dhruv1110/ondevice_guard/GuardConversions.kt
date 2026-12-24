package io.github.dhruv1110.ondevice_guard

import io.github.dhruv1110.ondeviceguard.*

// Explicit, exhaustive transport conversions make enum changes visible at compile time.
internal fun GuardDetector.toNative(): Detector = when (this) {
    GuardDetector.PAYMENT_CARD -> Detector.PAYMENT_CARD
    GuardDetector.IBAN -> Detector.IBAN
    GuardDetector.US_SSN -> Detector.US_SSN
    GuardDetector.GITHUB_PAT -> Detector.GITHUB_PAT
    GuardDetector.PRIVATE_KEY -> Detector.PRIVATE_KEY
    GuardDetector.CUSTOM_REGEX -> Detector.CUSTOM_REGEX
}

internal fun Detector.toFlutter(): GuardDetector = when (this) {
    Detector.PAYMENT_CARD -> GuardDetector.PAYMENT_CARD
    Detector.IBAN -> GuardDetector.IBAN
    Detector.US_SSN -> GuardDetector.US_SSN
    Detector.GITHUB_PAT -> GuardDetector.GITHUB_PAT
    Detector.PRIVATE_KEY -> GuardDetector.PRIVATE_KEY
    Detector.CUSTOM_REGEX -> GuardDetector.CUSTOM_REGEX
}

internal fun GuardAction.toNative(): Action = when (this) {
    GuardAction.ALLOW -> Action.ALLOW
    GuardAction.WARN -> Action.WARN
    GuardAction.REDACT -> Action.REDACT
    GuardAction.NEEDS_REVIEW -> Action.NEEDS_REVIEW
    GuardAction.BLOCK -> Action.BLOCK
}

internal fun Action.toFlutter(): GuardAction = when (this) {
    Action.ALLOW -> GuardAction.ALLOW
    Action.WARN -> GuardAction.WARN
    Action.REDACT -> GuardAction.REDACT
    Action.NEEDS_REVIEW -> GuardAction.NEEDS_REVIEW
    Action.BLOCK -> GuardAction.BLOCK
}

internal fun GuardUnavailable.toNative(): Unavailable = when (this) {
    GuardUnavailable.RECORD_WARNING -> Unavailable.RECORD_WARNING
    GuardUnavailable.NEEDS_REVIEW -> Unavailable.NEEDS_REVIEW
    GuardUnavailable.BLOCK -> Unavailable.BLOCK
}

internal fun Status.toFlutter(): GuardStatus = when (this) {
    Status.COMPLETE -> GuardStatus.COMPLETE
    Status.INCOMPLETE -> GuardStatus.INCOMPLETE
    Status.CANCELED -> GuardStatus.CANCELED
    Status.FAILED -> GuardStatus.FAILED
}

internal fun CoverageState.toFlutter(): GuardCoverageState = when (this) {
    CoverageState.COMPLETED -> GuardCoverageState.COMPLETED
    CoverageState.SKIPPED -> GuardCoverageState.SKIPPED
    CoverageState.LIMIT_EXCEEDED -> GuardCoverageState.LIMIT_EXCEEDED
    CoverageState.FAILED -> GuardCoverageState.FAILED
    CoverageState.CANCELED -> GuardCoverageState.CANCELED
}

internal fun CancelAck.toFlutter(): GuardCancelAck = when (this) {
    CancelAck.REQUESTED -> GuardCancelAck.REQUESTED
    CancelAck.ALREADY_TERMINAL -> GuardCancelAck.ALREADY_TERMINAL
}

internal fun GuardLimits.toNative(): Limits {
    fun checked(value: Long): UInt {
        if (value < 0 || value > UInt.MAX_VALUE.toLong()) {
            throw FlutterError("InvalidConfiguration", null, null)
        }
        return value.toUInt()
    }
    return Limits(
        checked(maxInputBytes), checked(maxNormalizedBytes), checked(maxFindings),
        checked(maxSnapshots), checked(maxRetainedBytes), checked(maxQueuedJobs), checked(deadlineMs),
    )
}

internal fun GuardPolicy.toNative() = Policy(
    id, version, rules.map { rule ->
        Rule(
            rule.id, rule.detector.toNative(), rule.required, rule.onMatch.toNative(),
            rule.onUnavailable.toNative(), rule.pattern, rule.allowlist,
        )
    },
)

internal fun Capabilities.toFlutter() = GuardCapabilities(
    schemaVersion.toLong(), coreVersion, profile, detectors.map { it.toFlutter() },
    ibanCountries, models, ocr, images, streaming,
)

internal fun Diagnostics.toFlutter() = GuardDiagnostics(
    schemaVersion.toLong(), coreVersion, profile, completedEvaluations.toLong(),
    totalExecutionMicros.toLong(), retainedInputBytes.toLong(), retainedSnapshots.toLong(), closing,
)

internal fun EvaluationResult.toFlutter() = GuardResult(
    evaluationId, snapshotId, policyId, policyVersion, status.toFlutter(), action.toFlutter(),
    findings.map { finding ->
        GuardFinding(
            finding.startUtf8.toLong(), finding.endUtf8.toLong(), finding.startUtf16.toLong(),
            finding.endUtf16.toLong(), finding.detector.toFlutter(), finding.ruleId,
            finding.category, finding.evidence,
        )
    },
    coverage.map { entry ->
        GuardCoverage(
            entry.ruleId, entry.detector.toFlutter(), entry.required, entry.state.toFlutter(),
            entry.processedUtf8Bytes.toLong(), entry.reason,
        )
    },
    warnings, elapsedMicros.toLong(),
)

internal fun GuardStreamEmitMode.toNative(): StreamEmitMode = when (this) {
    GuardStreamEmitMode.REDACT_IN_STREAM -> StreamEmitMode.REDACT_IN_STREAM
    GuardStreamEmitMode.HOLD_ON_MATCH -> StreamEmitMode.HOLD_ON_MATCH
}

internal fun GuardUnboundedCustomMode.toNative(): UnboundedCustomMode = when (this) {
    GuardUnboundedCustomMode.REJECT -> UnboundedCustomMode.REJECT
    GuardUnboundedCustomMode.BUFFER_UNTIL_FINISH -> UnboundedCustomMode.BUFFER_UNTIL_FINISH
}

internal fun GuardAdapterProfile.toNative(): AdapterProfile = when (this) {
    GuardAdapterProfile.STRICT_LOCAL -> AdapterProfile.STRICT_LOCAL
    GuardAdapterProfile.MANAGED_SERVICES -> AdapterProfile.MANAGED_SERVICES
}

internal fun AdapterProfile.toFlutter(): GuardAdapterProfile = when (this) {
    AdapterProfile.STRICT_LOCAL -> GuardAdapterProfile.STRICT_LOCAL
    AdapterProfile.MANAGED_SERVICES -> GuardAdapterProfile.MANAGED_SERVICES
}

internal fun GuardAdapterFailureReason.toNative(): AdapterFailureReason = when (this) {
    GuardAdapterFailureReason.ADAPTER_UNAVAILABLE -> AdapterFailureReason.ADAPTER_UNAVAILABLE
    GuardAdapterFailureReason.ADAPTER_SAFETY_REFUSAL -> AdapterFailureReason.ADAPTER_SAFETY_REFUSAL
    GuardAdapterFailureReason.ADAPTER_TIMEOUT -> AdapterFailureReason.ADAPTER_TIMEOUT
    GuardAdapterFailureReason.ADAPTER_CANCELED -> AdapterFailureReason.ADAPTER_CANCELED
    GuardAdapterFailureReason.ADAPTER_BUSY -> AdapterFailureReason.ADAPTER_BUSY
    GuardAdapterFailureReason.ADAPTER_MEMORY_LIMIT -> AdapterFailureReason.ADAPTER_MEMORY_LIMIT
    GuardAdapterFailureReason.ADAPTER_POLICY_MISMATCH -> AdapterFailureReason.ADAPTER_POLICY_MISMATCH
    GuardAdapterFailureReason.ADAPTER_ERROR -> AdapterFailureReason.ADAPTER_ERROR
}

internal fun SubmitAck.toFlutter(): GuardSubmitAck = when (this) {
    SubmitAck.ACCEPTED -> GuardSubmitAck.ACCEPTED
    SubmitAck.ALREADY_TERMINAL -> GuardSubmitAck.ALREADY_TERMINAL
}

internal fun GuardStreamConfig.toNative(): StreamConfig {
    fun checked(value: Long): UInt {
        if (value < 0 || value > UInt.MAX_VALUE.toLong()) {
            throw FlutterError("InvalidConfiguration", null, null)
        }
        return value.toUInt()
    }
    return StreamConfig(
        emitMode = emitMode.toNative(),
        perPushDeadlineMs = checked(perPushDeadlineMs),
        maxSessionBytes = checked(maxSessionBytes),
        maxHoldbackBytes = checked(maxHoldbackBytes),
        maxInvisibleRunBytes = checked(maxInvisibleRunBytes),
        maxGraphemeBytes = checked(maxGraphemeBytes),
        unboundedCustomMode = unboundedCustomMode.toNative(),
    )
}

internal fun StreamStepResult.toFlutter() = GuardStreamStep(
    held = held,
    text = text,
    withheldUtf8 = withheldUtf8.toLong(),
    emittedUtf8 = emittedUtf8.toLong(),
    findingsCount = findingsCount.toLong(),
    hadPartialOutput = hadPartialOutput,
    reportJson = reportJson,
)

internal fun StreamFinalResult.toFlutter() = GuardStreamFinal(
    emittedText = emittedText,
    held = held,
    hadPartialOutput = hadPartialOutput,
    reportJson = reportJson,
)

internal fun EscalationRequest.toFlutter() = GuardEscalationRequest(
    schemaVersion = schemaVersion.toLong(),
    evaluationId = evaluationId,
    snapshotId = snapshotId,
    requestNonce = requestNonce,
    ruleId = ruleId,
    inputText = inputText,
    requestedCategories = requestedCategories,
    deadlineRemainingMs = deadlineRemainingMs.toLong(),
    requiredPrivacyProfile = requiredPrivacyProfile.toFlutter(),
)
