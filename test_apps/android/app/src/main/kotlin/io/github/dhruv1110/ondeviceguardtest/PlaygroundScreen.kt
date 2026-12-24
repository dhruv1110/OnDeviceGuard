package io.github.dhruv1110.ondeviceguardtest

import android.content.Context
import android.graphics.Typeface
import android.view.View
import android.widget.ArrayAdapter
import android.widget.Button
import android.widget.LinearLayout
import android.widget.Spinner
import android.widget.TextView
import androidx.appcompat.app.AlertDialog
import io.github.dhruv1110.ondeviceguard.Action
import io.github.dhruv1110.ondeviceguard.GuardDetectors
import io.github.dhruv1110.ondeviceguard.GuardEngine
import io.github.dhruv1110.ondeviceguard.GuardException
import io.github.dhruv1110.ondeviceguard.GuardPacks
import io.github.dhruv1110.ondeviceguard.PackDetectorDescriptor
import io.github.dhruv1110.ondeviceguard.PackReport
import io.github.dhruv1110.ondeviceguard.PackRuleSpec
import io.github.dhruv1110.ondeviceguard.packCatalogModel
import io.github.dhruv1110.ondeviceguard.textSession
import io.github.dhruv1110.ondeviceguard.useSuspending
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

internal object PlaygroundScreen {
    private data class PolicyConfig(
        var useExtended: Boolean = true,
        var includeLabeled: Boolean = true,
        var mandatoryCreds: Boolean = true,
        var excludeEmail: Boolean = false,
        var overrideCard: Boolean = false,
        var enableRegex: Boolean = true,
        var pattern: String = """\bDEMO-[0-9]{4}\b""",
        var allowlistTerm: String = "",
        var action: Action = Action.BLOCK,
    ) {
        fun summary(): String = buildList {
            add(if (useExtended) "Extended Privacy v1" else "Baseline v1")
            if (includeLabeled) add("Labeled Secrets")
            if (mandatoryCreds) add("Mandatory Creds")
            if (enableRegex) add("Custom Regex")
            if (excludeEmail) add("No Email")
            if (overrideCard) add("Card→${action.name.lowercase()}")
        }.joinToString(" · ")
    }

    fun build(context: Context, scope: CoroutineScope): View {
        val cfg = PolicyConfig()
        var catalogMap: Map<String, PackDetectorDescriptor> = emptyMap()

        val policySummaryText = TextView(context).apply {
            text = cfg.summary()
            textSize = 13f
            setTypeface(null, Typeface.BOLD)
        }
        val hintText = TextView(context).apply {
            text = SyntheticSamples.all.first().hint
            textSize = 12f
            alpha = 0.75f
        }
        val input = UiHelpers.editBox(context, "Synthetic test input", SyntheticSamples.all.first().text, lines = 3)
        val resultContainer = LinearLayout(context).apply { orientation = LinearLayout.VERTICAL }

        fun showPlaceholder(msg: String) {
            resultContainer.removeAllViews()
            resultContainer.addView(
                UiHelpers.card(context) {
                    addView(TextView(context).apply { text = msg; textSize = 12f; alpha = 0.8f })
                },
            )
        }

        fun renderDashboard(report: PackReport, redacted: String?, apiUsed: String, submitNote: String?) {
            resultContainer.removeAllViews()
            val completed = report.coverage.count { it.state == "completed" }
            val (verdictLabel, bgColor, fgColor) = when {
                report.canSubmit -> Triple("ALLOWED · Safe to Submit", 0x262E7D32, 0xFF1B5E20.toInt())
                report.action == "redact" -> Triple("REDACTED · Submit Held", 0x26EF6C00, 0xFFE65100.toInt())
                report.action == "warn" -> Triple("WARN · Confirm Required", 0x26F9A825, 0xFFF57F17.toInt())
                else -> Triple("${report.action.uppercase()} · Submit Held", 0x26C62828, 0xFFB71C1C.toInt())
            }

            resultContainer.addView(
                UiHelpers.card(context) {
                    // 1. Verdict & API
                    addView(
                        LinearLayout(context).apply {
                            orientation = LinearLayout.HORIZONTAL
                            addView(UiHelpers.pill(context, verdictLabel, bgColor, fgColor))
                            addView(View(context).apply { layoutParams = LinearLayout.LayoutParams(0, 1, 1f) })
                            addView(TextView(context).apply {
                                text = "status: ${report.status}"
                                textSize = 11f
                                typeface = Typeface.MONOSPACE
                                alpha = 0.7f
                            })
                        },
                    )
                    addView(UiHelpers.spacer(context, 4))
                    addView(TextView(context).apply {
                        text = "API: $apiUsed${if (submitNote != null) " · $submitNote" else ""}"
                        textSize = 11f
                        alpha = 0.75f
                    })
                    addView(UiHelpers.spacer(context, 10))

                    // 2. 3-Column Metrics Strip
                    addView(
                        LinearLayout(context).apply {
                            orientation = LinearLayout.HORIZONTAL
                            val gap = UiHelpers.dp(context, 6)
                            val tiles = listOf(
                                UiHelpers.metricTile(context, "Scan Time", formatMicros(report.elapsedMicros), "${report.elapsedMicros} µs"),
                                UiHelpers.metricTile(context, "Queue Wait", formatMicros(report.queueWaitMicros), "${report.queueWaitMicros} µs"),
                                UiHelpers.metricTile(context, "Rules / Hits", "$completed/${report.coverage.size}", "${report.findings.size} hit(s)"),
                            )
                            tiles.forEachIndexed { idx, tile ->
                                val lp = LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f)
                                if (idx > 0) lp.marginStart = gap
                                addView(tile, lp)
                            }
                        },
                    )

                    // 3. Redacted Output
                    if (redacted != null) {
                        addView(UiHelpers.spacer(context, 10))
                        addView(
                            UiHelpers.card(context, bgColor = 0x0A808080) {
                                addView(TextView(context).apply {
                                    text = "Redacted Output"
                                    textSize = 11f
                                    setTypeface(null, Typeface.BOLD)
                                    alpha = 0.7f
                                })
                                addView(TextView(context).apply {
                                    text = redacted
                                    textSize = 13f
                                    setTextIsSelectable(true)
                                })
                            },
                        )
                    }

                    // 4. Per-Match Detection Method Cards
                    addView(UiHelpers.sectionLabel(context, "Detected Matches & Methods (${report.findings.size})"))
                    if (report.findings.isEmpty()) {
                        addView(TextView(context).apply {
                            text = "No sensitive patterns matched across all active rules."
                            textSize = 12f
                            alpha = 0.75f
                        })
                    } else {
                        for (f in report.findings) {
                            val meta = catalogMap[f.detector]
                            val method = if (f.detector == GuardDetectors.CUSTOM_REGEX_V1 && cfg.pattern.isNotEmpty()) {
                                "Bounded Rust regex (${cfg.pattern})"
                            } else {
                                meta?.algorithm ?: f.detector
                            }
                            val viewName = meta?.view ?: "original"

                            addView(
                                UiHelpers.card(context, bgColor = 0x0A808080) {
                                    addView(
                                        LinearLayout(context).apply {
                                            orientation = LinearLayout.HORIZONTAL
                                            addView(TextView(context).apply {
                                                text = f.detector
                                                textSize = 12f
                                                typeface = Typeface.MONOSPACE
                                                setTypeface(typeface, Typeface.BOLD)
                                            })
                                            addView(View(context).apply { layoutParams = LinearLayout.LayoutParams(0, 1, 1f) })
                                            addView(UiHelpers.pill(context, friendlyCategory(f.category), 0x203F51B5, 0xFF3F51B5.toInt()))
                                        },
                                    )
                                    addView(TextView(context).apply { text = "Method: $method"; textSize = 12f })
                                    addView(TextView(context).apply {
                                        text = "Evidence: ${f.evidence} · View: $viewName · Rule: ${f.ruleId}"
                                        textSize = 11f
                                        alpha = 0.75f
                                    })
                                    addView(TextView(context).apply {
                                        text = "Span  UTF-16: ${f.startUtf16}..${f.endUtf16}  ·  UTF-8: ${f.startUtf8}..${f.endUtf8}"
                                        textSize = 11f
                                        typeface = Typeface.MONOSPACE
                                        alpha = 0.75f
                                    })
                                },
                            )
                            addView(UiHelpers.spacer(context, 6))
                        }
                    }

                    // 5. Collapsible Rule Coverage & IDs
                    val coverageBody = LinearLayout(context).apply {
                        orientation = LinearLayout.VERTICAL
                        visibility = View.GONE
                        addView(TextView(context).apply {
                            text = "policy: ${report.policyId}@${report.policyVersion}\n" +
                                "packs: ${report.packs.joinToString(", ")}\n" +
                                "evalId: ${report.evaluationId} · snapId: ${report.snapshotId}"
                            textSize = 11f
                            typeface = Typeface.MONOSPACE
                            alpha = 0.75f
                        })
                        for (c in report.coverage) {
                            addView(TextView(context).apply {
                                text = "${c.ruleId}  →  ${c.state} · ${c.processedUtf8Bytes}B"
                                textSize = 11f
                                typeface = Typeface.MONOSPACE
                            })
                        }
                    }
                    val toggleBtn = Button(context).apply {
                        text = "▸ Show rule coverage & IDs ($completed/${report.coverage.size} ok)"
                        setOnClickListener {
                            val show = coverageBody.visibility != View.VISIBLE
                            coverageBody.visibility = if (show) View.VISIBLE else View.GONE
                            text = if (show) {
                                "▾ Hide rule coverage & IDs"
                            } else {
                                "▸ Show rule coverage & IDs ($completed/${report.coverage.size} ok)"
                            }
                        }
                    }
                    addView(UiHelpers.spacer(context, 4))
                    addView(toggleBtn)
                    addView(coverageBody)
                },
            )
        }

        fun openPolicyDialog() {
            val useExt = UiHelpers.checkBox(context, "Extended Privacy v1 (unchecked = Baseline 5)", cfg.useExtended)
            val incLab = UiHelpers.checkBox(context, "Include contextual.labeledSecrets@v1", cfg.includeLabeled)
            val mandCred = UiHelpers.checkBox(context, "Mandatory credentials.all@v1", cfg.mandatoryCreds)
            val exclEmail = UiHelpers.checkBox(context, "Exclude emailAddress@v1", cfg.excludeEmail)
            val ovCard = UiHelpers.checkBox(context, "Override paymentCard@v1 action", cfg.overrideCard)
            val useRegex = UiHelpers.checkBox(context, "Enable custom regex app pack", cfg.enableRegex)
            val patField = UiHelpers.editBox(context, "Custom Rust regex", cfg.pattern)
            val allowField = UiHelpers.editBox(context, "Optional allowlist term (e.g. DEMO-1234)", cfg.allowlistTerm)
            val actions = Action.entries
            val spinner = Spinner(context).apply {
                adapter = ArrayAdapter(context, android.R.layout.simple_spinner_dropdown_item, actions.map { it.name })
                setSelection(actions.indexOf(cfg.action))
            }

            val body = UiHelpers.scrollableColumn(context) {
                addView(useExt)
                addView(incLab)
                addView(mandCred)
                addView(exclEmail)
                addView(ovCard)
                addView(useRegex)
                addView(UiHelpers.sectionLabel(context, "Custom / Override Action"))
                addView(spinner)
                addView(patField)
                addView(allowField)
            }

            AlertDialog.Builder(context)
                .setTitle("Policy Configuration")
                .setView(body)
                .setPositiveButton("Done") { _, _ ->
                    cfg.useExtended = useExt.isChecked
                    cfg.includeLabeled = incLab.isChecked
                    cfg.mandatoryCreds = mandCred.isChecked
                    cfg.excludeEmail = exclEmail.isChecked
                    cfg.overrideCard = ovCard.isChecked
                    cfg.enableRegex = useRegex.isChecked
                    cfg.pattern = patField.text.toString().trim()
                    cfg.allowlistTerm = allowField.text.toString().trim()
                    cfg.action = actions[spinner.selectedItemPosition]
                    policySummaryText.text = cfg.summary()
                }
                .show()
        }

        fun runMode(mode: String) {
            val text = input.text.toString()
            showPlaceholder("Scanning ($mode)…")
            scope.launch {
                data class RunOutcome(
                    val report: PackReport?,
                    val redacted: String?,
                    val apiUsed: String,
                    val submitNote: String?,
                    val error: String?,
                )
                val outcome = withContext(Dispatchers.Default) {
                    try {
                        GuardEngine(null).useSuspending { engine ->
                            if (catalogMap.isEmpty()) {
                                catalogMap = runCatching {
                                    engine.packCatalogModel().detectors.associateBy { it.id }
                                }.getOrDefault(emptyMap())
                            }
                            engine.textSession(id = "android.playground", version = "1") {
                                pack(
                                    if (cfg.useExtended) GuardPacks.PRIVACY_EXTENDED_V1
                                    else GuardPacks.BASELINE_SUPPORTED_PII_AND_SECRETS_V1,
                                )
                                if (cfg.includeLabeled) pack(GuardPacks.CONTEXTUAL_LABELED_SECRETS_V1)
                                if (cfg.mandatoryCreds) mandatory(GuardPacks.CREDENTIALS_ALL_V1)
                                if (cfg.excludeEmail) exclude(GuardDetectors.EMAIL_ADDRESS_V1)
                                if (cfg.overrideCard) override(GuardDetectors.PAYMENT_CARD_V1, onMatch = cfg.action)
                                if (cfg.enableRegex && cfg.pattern.isNotEmpty()) {
                                    definePack(
                                        id = "com.example.androidplayground",
                                        version = 1,
                                        rules = listOf(
                                            PackRuleSpec(
                                                id = "custom_ticket",
                                                detector = GuardDetectors.CUSTOM_REGEX_V1,
                                                pattern = cfg.pattern,
                                                onMatch = cfg.action,
                                                allowlist = if (cfg.allowlistTerm.isEmpty()) emptyList() else listOf(cfg.allowlistTerm),
                                            ),
                                        ),
                                    )
                                }
                            }.use { session ->
                                when (mode) {
                                    "evaluate" -> RunOutcome(session.evaluateReport(text), null, "GuardTextSession.evaluateReport()", null, null)
                                    "redact" -> {
                                        val res = session.redact(text)
                                        RunOutcome(res.report, res.redactedText, "GuardTextSession.redact()", null, null)
                                    }
                                    else -> {
                                        val returned = session.submitReturning(text) { checked ->
                                            "${checked.toByteArray(Charsets.UTF_8).size} UTF-8 bytes"
                                        }
                                        val r = session.evaluateReport(text)
                                        val note = if (returned != null) "callback invoked ($returned)" else "callback held"
                                        RunOutcome(r, null, "GuardTextSession.submitReturning()", note, null)
                                    }
                                }
                            }
                        }
                    } catch (e: GuardException) {
                        RunOutcome(null, null, "", null, "GuardException: ${e::class.simpleName} (${e.message ?: "no reason"})")
                    } catch (_: Throwable) {
                        RunOutcome(null, null, "", null, "Unexpected error while running scan.")
                    }
                }
                if (outcome.error != null) {
                    showPlaceholder(outcome.error)
                } else if (outcome.report != null) {
                    renderDashboard(outcome.report, outcome.redacted, outcome.apiUsed, outcome.submitNote)
                }
            }
        }

        val sampleButtons = SyntheticSamples.all.map { sample ->
            Button(context).apply {
                text = sample.label
                setOnClickListener {
                    input.setText(sample.text)
                    hintText.text = sample.hint
                }
            }
        }.toTypedArray()

        showPlaceholder("Tap Redact, Evaluate, or Submit to inspect scan time, queue wait, detection methods, spans, and rule coverage.")

        return UiHelpers.scrollableColumn(context) {
            // 1. Compact Active Policy Card
            addView(
                UiHelpers.card(context) {
                    addView(
                        LinearLayout(context).apply {
                            orientation = LinearLayout.HORIZONTAL
                            addView(
                                LinearLayout(context).apply {
                                    orientation = LinearLayout.VERTICAL
                                    layoutParams = LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f)
                                    addView(TextView(context).apply { text = "Active Policy"; textSize = 11f; alpha = 0.7f })
                                    addView(policySummaryText)
                                },
                            )
                            addView(
                                Button(context).apply {
                                    text = "⚙ Policy"
                                    setOnClickListener { openPolicyDialog() }
                                },
                            )
                        },
                    )
                },
            )
            addView(UiHelpers.spacer(context, 10))
            // 2. Sample Chips + Hint
            addView(UiHelpers.buttonRow(context, *sampleButtons))
            addView(UiHelpers.spacer(context, 4))
            addView(hintText)
            addView(UiHelpers.spacer(context, 8))
            // 3. Input + Clean Action Row
            addView(input)
            addView(UiHelpers.spacer(context, 8))
            addView(
                LinearLayout(context).apply {
                    orientation = LinearLayout.HORIZONTAL
                    val gap = UiHelpers.dp(context, 6)
                    listOf(
                        "Redact" to "redact",
                        "Evaluate" to "evaluate",
                        "Submit" to "submit",
                    ).forEachIndexed { idx, (label, mode) ->
                        val btn = Button(context).apply {
                            text = label
                            setOnClickListener { runMode(mode) }
                        }
                        val lp = LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f)
                        if (idx > 0) lp.marginStart = gap
                        addView(btn, lp)
                    }
                },
            )
            addView(UiHelpers.spacer(context, 12))
            // 4. Decluttered Result Dashboard
            addView(resultContainer)
        }
    }
}
