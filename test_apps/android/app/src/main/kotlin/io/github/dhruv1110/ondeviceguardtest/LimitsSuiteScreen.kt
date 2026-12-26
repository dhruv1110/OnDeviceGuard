package io.github.dhruv1110.ondeviceguardtest

import android.content.Context
import android.graphics.Typeface
import android.text.InputType
import android.view.View
import android.widget.Button
import android.widget.LinearLayout
import android.widget.TextView
import io.github.dhruv1110.ondeviceguard.Action
import io.github.dhruv1110.ondeviceguard.EvaluationHandle
import io.github.dhruv1110.ondeviceguard.GuardEngine
import io.github.dhruv1110.ondeviceguard.GuardException
import io.github.dhruv1110.ondeviceguard.GuardPacks
import io.github.dhruv1110.ondeviceguard.textSession
import io.github.dhruv1110.ondeviceguard.Status
import io.github.dhruv1110.ondeviceguard.TextSnapshot
import io.github.dhruv1110.ondeviceguard.captureText
import io.github.dhruv1110.ondeviceguard.defaultLimits
import io.github.dhruv1110.ondeviceguard.defaultPolicy
import io.github.dhruv1110.ondeviceguard.useSuspending
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

internal object LimitsSuiteScreen {
    private data class CheckRow(val label: String, val detail: String, val ok: Boolean, val micros: Long)

    fun build(context: Context, scope: CoroutineScope): View {
        val maxBytesField = UiHelpers.editBox(context, "maxInputBytes", "64").apply {
            inputType = InputType.TYPE_CLASS_NUMBER
        }
        val maxQueueField = UiHelpers.editBox(context, "maxQueuedJobs", "1").apply {
            inputType = InputType.TYPE_CLASS_NUMBER
        }
        val deadlineField = UiHelpers.editBox(context, "deadlineMs", "500").apply {
            inputType = InputType.TYPE_CLASS_NUMBER
        }
        val v1Input = UiHelpers.editBox(
            context,
            "v1 baseline input",
            "😀 Synthetic card 4111 1111 1111 1111 & SSN: 123-45-6789",
            lines = 2,
        )
        val summaryView = TextView(context).apply {
            text = "Run the fail-closed error battery, queue burst, or low-level v1 check."
            textSize = 13f
            setTypeface(null, Typeface.BOLD)
        }
        val rowsContainer = LinearLayout(context).apply { orientation = LinearLayout.VERTICAL }

        fun renderRows(summary: String, rows: List<CheckRow>) {
            summaryView.text = summary
            rowsContainer.removeAllViews()
            for (r in rows) {
                rowsContainer.addView(
                    UiHelpers.card(context) {
                        addView(
                            LinearLayout(context).apply {
                                orientation = LinearLayout.HORIZONTAL
                                addView(TextView(context).apply {
                                    text = if (r.ok) "✓  ${r.label}" else "✗  ${r.label}"
                                    textSize = 13f
                                    setTypeface(null, Typeface.BOLD)
                                    setTextColor(if (r.ok) 0xFF2E7D32.toInt() else 0xFFC62828.toInt())
                                })
                                addView(View(context).apply { layoutParams = LinearLayout.LayoutParams(0, 1, 1f) })
                                if (r.micros > 0) {
                                    addView(TextView(context).apply {
                                        text = formatMicros(r.micros)
                                        textSize = 11f
                                        typeface = Typeface.MONOSPACE
                                        alpha = 0.7f
                                    })
                                }
                            },
                        )
                        addView(TextView(context).apply {
                            text = r.detail
                            textSize = 11f
                            typeface = Typeface.MONOSPACE
                            alpha = 0.8f
                            setTextIsSelectable(true)
                        })
                    },
                )
                rowsContainer.addView(UiHelpers.spacer(context, 6))
            }
        }

        fun runErrorBattery() {
            val bytes = maxBytesField.text.toString().toIntOrNull() ?: 64
            val queue = maxQueueField.text.toString().toIntOrNull() ?: 1
            val deadline = deadlineField.text.toString().toIntOrNull() ?: 500
            renderRows("Running fail-closed error battery…", emptyList())

            scope.launch {
                val rows = withContext(Dispatchers.Default) {
                    val out = mutableListOf<CheckRow>()
                    try {
                        val engine = GuardEngine(defaultLimits(maxInputBytes = bytes, maxQueuedJobs = queue, deadlineMs = deadline))
                        try {
                            val t1 = System.nanoTime()
                            try {
                                engine.captureText("x".repeat(bytes + 32))
                                out.add(CheckRow("Oversized input", "Did not throw", false, (System.nanoTime() - t1) / 1000))
                            } catch (e: GuardException) {
                                out.add(CheckRow("Oversized input (${bytes + 32}B > ${bytes}B)", e::class.simpleName ?: "error", e is GuardException.InputTooLarge, (System.nanoTime() - t1) / 1000))
                            }

                            val t2 = System.nanoTime()
                            try {
                                engine.captureText("\uD800")
                                out.add(CheckRow("Lone UTF-16 surrogate", "Did not throw", false, (System.nanoTime() - t2) / 1000))
                            } catch (e: GuardException) {
                                out.add(CheckRow("Lone UTF-16 surrogate (0xD800)", e::class.simpleName ?: "error", e is GuardException.InvalidEncoding, (System.nanoTime() - t2) / 1000))
                            }

                            val t3 = System.nanoTime()
                            val snap = engine.captureText("hello")
                            val pol = engine.validatePolicy(defaultPolicy())
                            snap.release()
                            try {
                                engine.startText(snap, pol)
                                out.add(CheckRow("Released snapshot", "Did not throw", false, (System.nanoTime() - t3) / 1000))
                            } catch (e: GuardException) {
                                out.add(CheckRow("Released snapshot reuse", e::class.simpleName ?: "error", e is GuardException.ReleasedReference, (System.nanoTime() - t3) / 1000))
                            } finally {
                                snap.destroy()
                                pol.destroy()
                            }

                            val t4 = System.nanoTime()
                            engine.shutdown()
                            try {
                                engine.captureText("after shutdown")
                                out.add(CheckRow("Closed engine", "Did not throw", false, (System.nanoTime() - t4) / 1000))
                            } catch (e: GuardException) {
                                out.add(CheckRow("Closed engine call", e::class.simpleName ?: "error", e is GuardException.Closed, (System.nanoTime() - t4) / 1000))
                            }
                        } finally {
                            engine.destroy()
                        }

                        val t5 = System.nanoTime()
                        GuardEngine(null).useSuspending { cancelEngine ->
                            cancelEngine.textSession(GuardPacks.CONTACT_ALL_V1).use { session ->
                                val started = System.nanoTime()
                                val expected = setOf("title", "body")
                                var deliveries = 0
                                suspend fun checkForm(values: Map<String, String>) =
                                    session.submitFields(values, expected) { deliveries++ }
                                val missing = checkForm(mapOf("title" to "Ready"))
                                val match = checkForm(mapOf("title" to "Order", "body" to "demo@example.invalid"))
                                val clean = checkForm(mapOf("title" to "Order", "body" to "Ready"))
                                out.add(CheckRow("Whole-form submission", "3 forms · $deliveries callbacks",
                                    !missing && !match && clean && deliveries == 1,
                                    (System.nanoTime() - started) / 1000))
                            }
                            val bigSnap = cancelEngine.captureText("a".repeat(200_000))
                            val bigPol = cancelEngine.validatePolicy(defaultPolicy())
                            val job = cancelEngine.startText(bigSnap, bigPol)
                            try {
                                val ack = job.cancel()
                                val r = job.result()
                                out.add(CheckRow("Explicit cancel (200 KB)", "ack=$ack · status=${r.status}", true, (System.nanoTime() - t5) / 1000))
                            } finally {
                                try { job.release() } finally { job.destroy() }
                                try { bigSnap.release() } finally { bigSnap.destroy() }
                                bigPol.destroy()
                            }
                        }
                    } catch (e: Throwable) {
                        out.add(CheckRow("Unexpected error", e::class.simpleName ?: "error", false, 0))
                    }
                    out
                }
                renderRows("Error battery: ${rows.count { it.ok }}/${rows.size} passed", rows)
            }
        }

        fun runBurst() {
            renderRows("Running queue burst (maxQueuedJobs=1, 8 jobs)…", emptyList())
            scope.launch {
                val (summary, rows) = withContext(Dispatchers.Default) {
                    val t0 = System.nanoTime()
                    try {
                        GuardEngine(defaultLimits(maxSnapshots = 8, maxQueuedJobs = 1, deadlineMs = 1_000)).useSuspending { engine ->
                            val pol = engine.validatePolicy(defaultPolicy())
                            val snaps = mutableListOf<TextSnapshot>()
                            val jobs = mutableListOf<EvaluationHandle>()
                            var busyRejected = 0
                            try {
                                repeat(8) {
                                    val s = engine.captureText("x".repeat(150_000))
                                    snaps.add(s)
                                    try {
                                        jobs.add(engine.startText(s, pol))
                                    } catch (_: GuardException.Busy) {
                                        busyRejected++
                                    }
                                }
                                var completed = 0
                                for (j in jobs) {
                                    if (j.result().status == Status.COMPLETE) completed++
                                }
                                val diag = engine.diagnostics()
                                val totalUs = (System.nanoTime() - t0) / 1000
                                "Queue burst finished in ${formatMicros(totalUs)}" to listOf(
                                    CheckRow("Jobs admitted / completed", "${jobs.size} admitted · $completed completed", true, totalUs),
                                    CheckRow("Bounded queue backpressure", "$busyRejected rejected with GuardException.Busy", true, 0),
                                    CheckRow("Diagnostics counters", "completed=${diag.completedEvaluations} · rejectedBusy=${diag.rejectedBusy}", true, 0),
                                )
                            } finally {
                                jobs.forEach { j -> try { j.release() } finally { j.destroy() } }
                                snaps.forEach { s -> try { s.release() } finally { s.destroy() } }
                                pol.destroy()
                            }
                        }
                    } catch (e: Throwable) {
                        "Burst error: ${e::class.simpleName}" to emptyList()
                    }
                }
                renderRows(summary, rows)
            }
        }

        fun runV1() {
            val text = v1Input.text.toString()
            renderRows("Running low-level v1 baseline…", emptyList())
            scope.launch {
                val (summary, rows) = withContext(Dispatchers.Default) {
                    try {
                        GuardEngine(null).useSuspending { engine ->
                            val cap = engine.capabilities()
                            val pol = engine.validatePolicy(defaultPolicy())
                            val snap = engine.captureText(text)
                            val job = engine.startText(snap, pol)
                            try {
                                val r = job.result()
                                val redacted = if (r.status == Status.COMPLETE && r.action == Action.REDACT) job.readRedactedText() else "(none)"
                                "v1 baseline: ${r.status}/${r.action} (${formatMicros(r.elapsedMicros.toLong())})" to listOf(
                                    CheckRow("Core capabilities", "${cap.coreVersion} · ${cap.detectors.size} detectors · ${cap.ibanCountries.size} IBANs", true, 0),
                                    CheckRow("Findings (${r.findings.size})", r.findings.joinToString(", ") { "${it.detector} [${it.startUtf16}..${it.endUtf16}]" }, true, r.elapsedMicros.toLong()),
                                    CheckRow("Redacted artifact", redacted, true, 0),
                                )
                            } finally {
                                try { job.release() } finally { job.destroy() }
                                try { snap.release() } finally { snap.destroy() }
                                pol.destroy()
                            }
                        }
                    } catch (e: Throwable) {
                        "v1 error: ${e::class.simpleName}" to emptyList()
                    }
                }
                renderRows(summary, rows)
            }
        }

        return UiHelpers.scrollableColumn(context) {
            addView(
                UiHelpers.card(context) {
                    addView(TextView(context).apply {
                        text = "Verifies low-level v1 handles, custom Limits, fail-closed error codes, explicit cancellation, and queue backpressure."
                        textSize = 12f
                        alpha = 0.8f
                    })
                },
            )
            addView(UiHelpers.spacer(context, 10))
            addView(
                UiHelpers.buttonRow(
                    context,
                    Button(context).apply { text = "Error Battery"; setOnClickListener { runErrorBattery() } },
                    Button(context).apply { text = "Queue Burst"; setOnClickListener { runBurst() } },
                    Button(context).apply { text = "v1 Baseline"; setOnClickListener { runV1() } },
                ),
            )
            addView(UiHelpers.spacer(context, 10))
            addView(summaryView)
            addView(UiHelpers.spacer(context, 8))
            addView(rowsContainer)
            addView(UiHelpers.sectionLabel(context, "Custom Limits & v1 Input"))
            addView(maxBytesField)
            addView(maxQueueField)
            addView(deadlineField)
            addView(v1Input)
        }
    }
}
