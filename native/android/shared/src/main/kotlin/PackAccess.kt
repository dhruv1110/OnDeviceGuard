package io.github.dhruv1110.ondeviceguard

import java.io.Closeable

/** A single candidate finding in a v2 pack report. Never log caller rule IDs or spans with text. */
data class PackFinding(
    val startUtf8: Int,
    val endUtf8: Int,
    val startUtf16: Int,
    val endUtf16: Int,
    val detector: String,
    val ruleId: String,
    val category: String,
    val evidence: String,
) {
    override fun toString(): String = "PackFinding(category=$category, evidence=$evidence)"
}

/** Per-rule coverage entry in a v2 pack report. */
data class PackCoverage(
    val ruleId: String,
    val detector: String,
    val required: Boolean,
    val state: String,
    val processedUtf8Bytes: Int,
    val reason: String?,
) {
    override fun toString(): String = "PackCoverage(state=$state, required=$required)"
}

/** Typed local v2 report decoded from Rust `packReport()` JSON. Never log raw reports. */
data class PackReport(
    val schemaVersion: Int,
    val evaluationId: String,
    val snapshotId: String,
    val policyId: String,
    val policyVersion: String,
    val status: String,
    val action: String,
    val canSubmit: Boolean,
    val packs: List<String>,
    val findings: List<PackFinding>,
    val coverage: List<PackCoverage>,
    val warnings: List<String>,
    val elapsedMicros: Long,
    val queueWaitMicros: Long = 0L,
    val escalationMicros: Long = 0L,
) {
    /** Fixed SDK categories matched in this report (content-free, no caller rule IDs). */
    val matchedCategories: Set<String> get() = findings.mapTo(LinkedHashSet()) { it.category }

    /**
     * Returns a strictly content-free map safe for structured host logging (PRD FR-2).
     * Excludes matched text, caller policy/rule labels, and raw findings.
     */
    fun toSafeLogMap(): Map<String, Any> = linkedMapOf(
        "evaluationId" to evaluationId,
        "status" to status,
        "action" to action,
        "canSubmit" to canSubmit,
        "findingCount" to findings.size,
        "warningCount" to warnings.size,
        "matchedCategories" to matchedCategories.sorted(),
        "elapsedMicros" to elapsedMicros,
        "queueWaitMicros" to queueWaitMicros,
        "escalationMicros" to escalationMicros,
    )

    override fun toString(): String =
        "PackReport(status=$status, action=$action, canSubmit=$canSubmit, findings=${findings.size})"

    companion object {
        fun fromJson(json: String): PackReport = try {
            val root = GuardJson.parseObject(json)
            val schema = root.reqInt("schemaVersion")
            if (schema != 2) throw GuardException.InvalidReference()
            PackReport(
                schemaVersion = schema,
                evaluationId = root.reqString("evaluationId"),
                snapshotId = root.reqString("snapshotId"),
                policyId = root.reqString("policyId"),
                policyVersion = root.reqString("policyVersion"),
                status = root.reqString("status"),
                action = root.reqString("action"),
                canSubmit = root.reqBool("canSubmit"),
                packs = root.reqStringList("packs"),
                findings = root.reqObjectList("findings").map { row ->
                    PackFinding(
                        startUtf8 = row.reqInt("startUtf8"),
                        endUtf8 = row.reqInt("endUtf8"),
                        startUtf16 = row.reqInt("startUtf16"),
                        endUtf16 = row.reqInt("endUtf16"),
                        detector = row.reqString("detector"),
                        ruleId = row.reqString("ruleId"),
                        category = row.reqString("category"),
                        evidence = row.reqString("evidence"),
                    )
                },
                coverage = root.reqObjectList("coverage").map { row ->
                    PackCoverage(
                        ruleId = row.reqString("ruleId"),
                        detector = row.reqString("detector"),
                        required = row.reqBool("required"),
                        state = row.reqString("state"),
                        processedUtf8Bytes = row.reqInt("processedUtf8Bytes"),
                        reason = row.optString("reason"),
                    )
                },
                warnings = root.reqStringList("warnings"),
                elapsedMicros = root.reqLong("elapsedMicros"),
                queueWaitMicros = root.optLong("queueWaitMicros") ?: 0L,
                escalationMicros = root.optLong("escalationMicros") ?: 0L,
            )
        } catch (e: GuardException) {
            throw e
        } catch (_: Throwable) {
            throw GuardException.InvalidReference()
        }
    }
}

/** Atomic v2 redaction outcome. `redactedText` is non-null strictly for `complete/redact`. */
data class PackRedactionOutcome(
    val report: PackReport,
    val redactedText: String?,
) {
    override fun toString(): String =
        "PackRedactionOutcome(status=${report.status}, action=${report.action}, hasRedactedText=${redactedText != null})"
}

/** Public descriptor for an embedded detector. */
data class PackDetectorDescriptor(
    val id: String,
    val category: String,
    val label: String,
    val view: String,
    val coverage: String,
    val evidence: String,
    val algorithm: String,
)

/** Public entry for an official pinned pack. */
data class PackCatalogEntry(
    val id: String,
    val detectors: List<String>,
    val includes: List<String>,
)

/** Embedded official pack and detector catalog for this binary. */
data class PackCatalog(
    val schemaVersion: Int,
    val detectors: List<PackDetectorDescriptor>,
    val packs: List<PackCatalogEntry>,
) {
    companion object {
        fun fromJson(json: String): PackCatalog = try {
            val root = GuardJson.parseObject(json)
            PackCatalog(
                schemaVersion = root.reqInt("schemaVersion"),
                detectors = root.reqObjectList("detectors").map { row ->
                    PackDetectorDescriptor(
                        id = row.reqString("id"),
                        category = row.reqString("category"),
                        label = row.reqString("label"),
                        view = row.reqString("view"),
                        coverage = row.reqString("coverage"),
                        evidence = row.reqString("evidence"),
                        algorithm = row.reqString("algorithm"),
                    )
                },
                packs = root.reqObjectList("packs").map { row ->
                    PackCatalogEntry(
                        id = row.reqString("id"),
                        detectors = row.reqStringList("detectors"),
                        includes = row.reqStringList("includes"),
                    )
                },
            )
        } catch (_: Throwable) {
            throw GuardException.InternalFailure()
        }
    }
}

/** Mockable session interface for Android/JVM unit tests without touching raw FFI handles. */
interface GuardTextSessionInterface : AutoCloseable, Closeable {
    suspend fun evaluate(text: String): String
    suspend fun evaluateReport(text: String): PackReport
    suspend fun redact(text: String): PackRedactionOutcome
    suspend fun submit(text: String, onReady: suspend (String) -> Unit): Boolean
    suspend fun <T> submitReturning(text: String, onReady: suspend (String) -> T): T?
}

/** Boundary matching mode for `termList@v1` lexicon rules. */
enum class PackLexiconMatchMode(val wireId: String) {
    WHOLE_WORD("wholeWord"),
    SUBSTRING("substring"),
}

/** Rule specification inside a local application pack. */
data class PackRuleSpec(
    val id: String,
    val detector: String,
    val required: Boolean = true,
    val onMatch: Action = Action.REDACT,
    val onUnavailable: Unavailable = Unavailable.NEEDS_REVIEW,
    val pattern: String? = null,
    val terms: List<String> = emptyList(),
    val matchMode: PackLexiconMatchMode? = null,
    val foldObfuscation: Boolean? = null,
    val allowlist: List<String> = emptyList(),
) {
    companion object {
        /** Declares a bounded multilingual Aho-Corasick lexicon rule (`termList@v1`). */
        fun termList(
            id: String,
            terms: List<String>,
            required: Boolean = true,
            onMatch: Action = Action.REDACT,
            onUnavailable: Unavailable = Unavailable.NEEDS_REVIEW,
            matchMode: PackLexiconMatchMode = PackLexiconMatchMode.WHOLE_WORD,
            foldObfuscation: Boolean = true,
            allowlist: List<String> = emptyList(),
        ): PackRuleSpec = PackRuleSpec(
            id = id,
            detector = GuardDetectors.TERM_LIST_V1,
            required = required,
            onMatch = onMatch,
            onUnavailable = onUnavailable,
            terms = terms,
            matchMode = matchMode,
            foldObfuscation = foldObfuscation,
            allowlist = allowlist,
        )
    }
}

/** Local application pack definition (`com.example.name@v1`). */
data class PackDefinitionSpec(
    val id: String,
    val includes: List<String> = emptyList(),
    val rules: List<PackRuleSpec> = emptyList(),
)

/** Detector-wide action/fallback override inside a v2 policy document. */
data class PackOverrideSpec(
    val detector: String,
    val onMatch: Action? = null,
    val onUnavailable: Unavailable? = null,
)

/** Fluent builder for schemaVersion 2 local policy JSON documents. */
class PackPolicyBuilder(
    private val id: String = "default",
    private val version: String = "1",
) {
    private val mandatory = mutableListOf<String>()
    private val packs = mutableListOf<String>()
    private val definitions = mutableListOf<PackDefinitionSpec>()
    private val exclude = mutableListOf<String>()
    private val overrides = mutableListOf<PackOverrideSpec>()
    private var semanticEscalation: SemanticEscalationRuleSpec? = null

    fun mandatory(vararg packIds: String) { mandatory.addAll(packIds) }
    fun pack(vararg packIds: String) { packs.addAll(packIds) }
    fun exclude(vararg detectorIds: String) { exclude.addAll(detectorIds) }

    fun semanticEscalation(rule: SemanticEscalationRuleSpec) {
        semanticEscalation = rule
    }

    fun definePack(
        id: String,
        version: Int,
        includes: List<String> = emptyList(),
        rules: List<PackRuleSpec> = emptyList(),
        include: Boolean = true,
    ) {
        val fullId = "$id@v$version"
        definitions.add(PackDefinitionSpec(fullId, includes, rules))
        if (include) packs.add(fullId)
    }

    fun override(detector: String, onMatch: Action? = null, onUnavailable: Unavailable? = null) {
        overrides.add(PackOverrideSpec(detector, onMatch, onUnavailable))
    }

    fun buildJson(): String {
        val map = linkedMapOf<String, Any?>(
            "schemaVersion" to if (semanticEscalation != null) 3 else 2,
            "id" to id,
            "version" to version,
            "mandatory" to mandatory,
            "packs" to packs,
            "definitions" to definitions.map { def ->
                linkedMapOf<String, Any?>(
                    "id" to def.id,
                    "includes" to def.includes,
                    "rules" to def.rules.map { rule ->
                        linkedMapOf<String, Any?>().apply {
                            put("id", rule.id)
                            put("detector", rule.detector)
                            put("required", rule.required)
                            put("onMatch", actionWire(rule.onMatch))
                            put("onUnavailable", unavailableWire(rule.onUnavailable))
                            put("allowlist", rule.allowlist)
                            if (rule.pattern != null) put("pattern", rule.pattern)
                            if (rule.terms.isNotEmpty()) put("terms", rule.terms)
                            if (rule.matchMode != null) put("matchMode", rule.matchMode.wireId)
                            if (rule.foldObfuscation != null) put("foldObfuscation", rule.foldObfuscation)
                        }
                    },
                )
            },
            "exclude" to exclude,
            "overrides" to overrides.map { ov ->
                linkedMapOf<String, Any?>().apply {
                    put("detector", ov.detector)
                    if (ov.onMatch != null) put("onMatch", actionWire(ov.onMatch))
                    if (ov.onUnavailable != null) put("onUnavailable", unavailableWire(ov.onUnavailable))
                }
            },
        )
        semanticEscalation?.let { map["semanticEscalation"] = it.toJsonMap() }
        return GuardJson.encode(map)
    }
}

/** Builds a schemaVersion 2 local policy JSON string using the Kotlin DSL. */
fun packPolicy(id: String = "default", version: String = "1", block: PackPolicyBuilder.() -> Unit): String =
    PackPolicyBuilder(id, version).apply(block).buildJson()

/** Ergonomic Int-based `Limits` factory with core defaults. */
fun defaultLimits(
    maxInputBytes: Int = 262_144,
    maxNormalizedBytes: Int = 1_048_576,
    maxFindings: Int = 4_096,
    maxSnapshots: Int = 8,
    maxRetainedBytes: Int = 1_048_576,
    maxQueuedJobs: Int = 4,
    deadlineMs: Int = 1_000,
): Limits {
    fun checked(value: Int, reason: String): UInt {
        if (value <= 0) throw GuardException.InvalidConfiguration(reason)
        return value.toUInt()
    }
    return Limits(
        maxInputBytes = checked(maxInputBytes, "maxInputBytesOutOfRange"),
        maxNormalizedBytes = checked(maxNormalizedBytes, "maxNormalizedBytesOutOfRange"),
        maxFindings = checked(maxFindings, "maxFindingsOutOfRange"),
        maxSnapshots = checked(maxSnapshots, "maxSnapshotsOutOfRange"),
        maxRetainedBytes = checked(maxRetainedBytes, "maxRetainedBytesOutOfRange"),
        maxQueuedJobs = checked(maxQueuedJobs, "maxQueuedJobsOutOfRange"),
        deadlineMs = checked(deadlineMs, "deadlineMsOutOfRange"),
    )
}

/** Decodes the embedded official pack and detector catalog for this binary. */
fun GuardEngine.packCatalogModel(): PackCatalog = PackCatalog.fromJson(packCatalog())

/** Creates a managed text session from the Kotlin policy DSL. */
fun GuardEngine.textSession(
    id: String = "default",
    version: String = "1",
    block: PackPolicyBuilder.() -> Unit,
): GuardTextSession = textSessionFromJson(packPolicy(id, version, block))

/**
 * Safely runs [block] against this engine, awaiting `shutdown()` and calling `destroy()`
 * in nested `finally` blocks so worker exit and native disposal always complete.
 */
suspend fun <T> GuardEngine.useSuspending(block: suspend (GuardEngine) -> T): T = try {
    block(this)
} finally {
    try {
        shutdown()
    } finally {
        destroy()
    }
}

internal fun actionWire(action: Action): String = when (action) {
    Action.ALLOW -> "allow"
    Action.WARN -> "warn"
    Action.REDACT -> "redact"
    Action.NEEDS_REVIEW -> "needsReview"
    Action.BLOCK -> "block"
}

internal fun unavailableWire(unavailable: Unavailable): String = when (unavailable) {
    Unavailable.RECORD_WARNING -> "recordWarning"
    Unavailable.NEEDS_REVIEW -> "needsReview"
    Unavailable.BLOCK -> "block"
}

// Zero-dependency JSON encoder/decoder so PackAccess works identically on Android and JVM unit tests.
internal object GuardJson {
    fun encode(value: Any?): String = buildString { appendValue(value) }

    private fun StringBuilder.appendValue(value: Any?) {
        when (value) {
            null -> append("null")
            is Boolean -> append(if (value) "true" else "false")
            is Number -> append(value.toString())
            is String -> appendString(value)
            is List<*> -> {
                append('[')
                value.forEachIndexed { idx, item ->
                    if (idx > 0) append(',')
                    appendValue(item)
                }
                append(']')
            }
            is Map<*, *> -> {
                append('{')
                var first = true
                for ((k, v) in value) {
                    if (!first) append(',')
                    first = false
                    appendString(k.toString())
                    append(':')
                    appendValue(v)
                }
                append('}')
            }
            else -> throw IllegalArgumentException("Unsupported JSON value")
        }
    }

    private fun StringBuilder.appendString(s: String) {
        append('"')
        for (ch in s) {
            when (ch) {
                '"' -> append("\\\"")
                '\\' -> append("\\\\")
                '\b' -> append("\\b")
                '\u000C' -> append("\\f")
                '\n' -> append("\\n")
                '\r' -> append("\\r")
                '\t' -> append("\\t")
                else -> if (ch.code < 0x20) {
                    append("\\u%04x".format(ch.code))
                } else {
                    append(ch)
                }
            }
        }
        append('"')
    }

    @Suppress("UNCHECKED_CAST")
    fun parseObject(input: String): Map<String, Any?> {
        val parser = Parser(input)
        val result = parser.readValue()
        parser.skipWs()
        if (!parser.eof()) throw IllegalArgumentException("Trailing JSON content")
        return result as? Map<String, Any?> ?: throw IllegalArgumentException("Expected object")
    }

    private class Parser(private val s: String) {
        private var pos = 0
        fun eof(): Boolean = pos >= s.length
        fun skipWs() {
            while (pos < s.length && (s[pos] == ' ' || s[pos] == '\n' || s[pos] == '\r' || s[pos] == '\t')) pos++
        }

        fun readValue(): Any? {
            skipWs()
            if (eof()) throw IllegalArgumentException("Unexpected EOF")
            return when (s[pos]) {
                '{' -> readObject()
                '[' -> readArray()
                '"' -> readString()
                't' -> { expect("true"); true }
                'f' -> { expect("false"); false }
                'n' -> { expect("null"); null }
                else -> readNumber()
            }
        }

        private fun expect(literal: String) {
            if (!s.startsWith(literal, pos)) throw IllegalArgumentException("Expected $literal")
            pos += literal.length
        }

        private fun readObject(): Map<String, Any?> {
            pos++ // '{'
            skipWs()
            val map = LinkedHashMap<String, Any?>()
            if (!eof() && s[pos] == '}') { pos++; return map }
            while (true) {
                skipWs()
                val key = readString()
                skipWs()
                if (eof() || s[pos] != ':') throw IllegalArgumentException("Expected ':'")
                pos++
                map[key] = readValue()
                skipWs()
                if (eof()) throw IllegalArgumentException("Unterminated object")
                when (s[pos]) {
                    ',' -> pos++
                    '}' -> { pos++; return map }
                    else -> throw IllegalArgumentException("Expected ',' or '}'")
                }
            }
        }

        private fun readArray(): List<Any?> {
            pos++ // '['
            skipWs()
            val list = ArrayList<Any?>()
            if (!eof() && s[pos] == ']') { pos++; return list }
            while (true) {
                list.add(readValue())
                skipWs()
                if (eof()) throw IllegalArgumentException("Unterminated array")
                when (s[pos]) {
                    ',' -> pos++
                    ']' -> { pos++; return list }
                    else -> throw IllegalArgumentException("Expected ',' or ']'")
                }
            }
        }

        private fun readString(): String {
            if (eof() || s[pos] != '"') throw IllegalArgumentException("Expected '\"'")
            pos++
            val sb = StringBuilder()
            while (pos < s.length) {
                val c = s[pos++]
                when (c) {
                    '"' -> return sb.toString()
                    '\\' -> {
                        if (eof()) throw IllegalArgumentException("Unterminated escape")
                        when (val esc = s[pos++]) {
                            '"', '\\', '/' -> sb.append(esc)
                            'b' -> sb.append('\b')
                            'f' -> sb.append('\u000C')
                            'n' -> sb.append('\n')
                            'r' -> sb.append('\r')
                            't' -> sb.append('\t')
                            'u' -> {
                                if (pos + 4 > s.length) throw IllegalArgumentException("Short unicode escape")
                                sb.append(s.substring(pos, pos + 4).toInt(16).toChar())
                                pos += 4
                            }
                            else -> throw IllegalArgumentException("Invalid escape")
                        }
                    }
                    else -> sb.append(c)
                }
            }
            throw IllegalArgumentException("Unterminated string")
        }

        private fun readNumber(): Long {
            val start = pos
            if (s[pos] == '-') pos++
            while (pos < s.length && s[pos] in '0'..'9') pos++
            if (pos == start || (pos == start + 1 && s[start] == '-')) {
                throw IllegalArgumentException("Invalid number")
            }
            return s.substring(start, pos).toLong()
        }
    }
}

private fun Map<String, Any?>.reqString(key: String): String =
    this[key] as? String ?: throw GuardException.InvalidReference()

private fun Map<String, Any?>.optString(key: String): String? =
    this[key] as? String

private fun Map<String, Any?>.reqBool(key: String): Boolean =
    this[key] as? Boolean ?: throw GuardException.InvalidReference()

private fun Map<String, Any?>.reqLong(key: String): Long =
    (this[key] as? Number)?.toLong() ?: throw GuardException.InvalidReference()

private fun Map<String, Any?>.optLong(key: String): Long? =
    (this[key] as? Number)?.toLong()

private fun Map<String, Any?>.reqInt(key: String): Int =
    reqLong(key).toInt()

private fun Map<String, Any?>.reqStringList(key: String): List<String> {
    val raw = this[key] as? List<*> ?: throw GuardException.InvalidReference()
    return raw.map { it as? String ?: throw GuardException.InvalidReference() }
}

@Suppress("UNCHECKED_CAST")
private fun Map<String, Any?>.reqObjectList(key: String): List<Map<String, Any?>> {
    val raw = this[key] as? List<*> ?: throw GuardException.InvalidReference()
    return raw.map { it as? Map<String, Any?> ?: throw GuardException.InvalidReference() }
}
