package io.github.dhruv1110.ondeviceguardtest

import android.content.Context
import android.widget.TextView
import io.github.dhruv1110.ondeviceguard.*
import java.io.File
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject

internal object WorkflowBenchmark {
    fun launch(context: Context, output: TextView, scope: CoroutineScope) {
        output.text = "Running 100 workflow rounds…"
        scope.launch {
            output.text = try {
                withContext(Dispatchers.Default) {
                    val file = File(context.filesDir, "qualification.json")
                    file.writeText("""{"passed":false}""")
                    runChecks().toString().also { file.writeText(it) }
                }
            } catch (cancel: CancellationException) {
                throw cancel
            } catch (_: Exception) {
                "Benchmark failed. No result qualified."
            }
        }
    }

    private suspend fun runChecks(): JSONObject {
        val metrics = JSONObject()
        val times = mutableMapOf<String, MutableList<Long>>()
        fun record(label: String, tick: Long) {
            times.getOrPut(label) { mutableListOf() }.add(System.nanoTime() - tick)
        }
        val start = System.nanoTime()
        val engine = GuardEngine(null)
        try {
            engine.textSession(GuardPacks.PRESET_SAFE_LOGGING_V1).use { session ->
                check(session.evaluateReport("hello").canSubmit)
                metrics.put("engineAndFirstCheckUs", (System.nanoTime() - start) / 1000)
                engine.compilePlan("""{"schemaVersion":2,"id":"lab","version":"1","packs":["preset.safeLogging@v1"]}""").use { plan ->
                    engine.compilePlan("""{"schemaVersion":2,"id":"lab","version":"2","packs":["moderation.multilingual@v1"]}""").use { candidate ->
                        engine.openWorkflow(plan, candidate, 300u).use { workflow ->
                            try {
                                val input = "user@example.invalid"
                                val large = "hello ".repeat(1706) + "end."
                                val samples = listOf(input, "चूतिया", "hello")
                                repeat(100) {
                                    var tick = System.nanoTime()
                                    check(session.evaluateReport(large).canSubmit)
                                    record("check10KiB", tick)
                                    tick = System.nanoTime()
                                    val checked = workflow.protectJson("""{"nested":["user@example.invalid"]}""")
                                    check(checked == """{"nested":["[REDACTED_EMAIL_ADDRESS]"]}""")
                                    record("json", tick)
                                    tick = System.nanoTime()
                                    val token = workflow.pseudonymize(input)
                                    check(!token.contains("@") && workflow.restoreLocal(token) == input)
                                    record("aliases", tick)
                                    tick = System.nanoTime()
                                    val summary = JSONObject(workflow.compare(samples))
                                    check(summary.getInt("newHolds") == 1 && summary.getInt("newApprovals") == 1)
                                    record("compare", tick)
                                    tick = System.nanoTime()
                                    val impact = engine.impactMetrics()
                                    val expected = (it + 1).toULong()
                                    check(impact.jsonDocumentsRedacted == expected && impact.textsPseudonymized == expected)
                                    record("impact", tick)
                                    tick = System.nanoTime()
                                    check(engine.exportImpactMetrics().isNotEmpty())
                                    record("impactExport", tick)
                                }
                            } finally {
                                workflow.release()
                            }
                        }
                    }
                }
            }
        } finally {
            withContext(kotlinx.coroutines.NonCancellable) {
                try {
                    engine.shutdown()
                    val state = engine.diagnostics()
                    check(state.closing && state.queuedJobs == 0uL && state.unreleasedJobs == 0uL &&
                        state.retainedSnapshots == 0uL && state.retainedInputBytes == 0uL)
                } finally {
                    engine.destroy()
                }
            }
        }
        for ((key, values) in times) {
            values.sort()
            if (key == "impact") {
                metrics.put("impactP50Ns", values[49])
                metrics.put("impactP95Ns", values[94])
            }
            metrics.put(key + "P50Us", values[49] / 1000)
            metrics.put(key + "P95Us", values[94] / 1000)
        }
        return JSONObject().put("runs", 100).put("timings", metrics).put("passed", true)
    }
}
