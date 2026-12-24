package io.github.dhruv1110.ondeviceguardtest

import android.content.Context
import android.graphics.Typeface
import android.view.View
import android.widget.Button
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.TextView
import kotlinx.coroutines.CoroutineScope

/** Register future Android test suites here without modifying top-level navigation. */
internal data class FeatureSuite(
    val id: String,
    val group: String,
    val title: String,
    val subtitle: String,
    val buildView: (Context, CoroutineScope) -> View,
)

internal object SuitesScreen {
    private val suites = listOf(
        FeatureSuite(
            id = "limits",
            group = "Core Engine & Reliability",
            title = "v1 Low-Level, Limits & Stress",
            subtitle = "v1 handles, cancel, fail-closed error battery & queue burst",
            buildView = { ctx, scope -> LimitsSuiteScreen.build(ctx, scope) },
        ),
        FeatureSuite(
            id = "streaming",
            group = "LLM & Moderation (0.2.0)",
            title = "Streaming Holdback Lab",
            subtitle = "Live Flow RedactInStream vs HoldOnMatch & upstream cancel",
            buildView = { ctx, scope -> StreamingSuiteScreen.build(ctx, scope) },
        ),
        FeatureSuite(
            id = "escalation",
            group = "LLM & Moderation (0.2.0)",
            title = "Lexicon & Local LLM Escalation",
            subtitle = "Obfuscated wordlists, Tier-0 short-circuit, GuardEscalator & diagnostics",
            buildView = { ctx, scope -> EscalationLexiconSuiteScreen.build(ctx, scope) },
        ),
        FeatureSuite(
            id = "catalog",
            group = "Metadata & Compliance",
            title = "Catalog, Plan & Notices",
            subtitle = "Search 41 detectors + algorithms, describePlan, allowlist & notices",
            buildView = { ctx, scope -> CatalogSuiteScreen.build(ctx, scope) },
        ),
    )

    fun build(context: Context, scope: CoroutineScope): View {
        val host = FrameLayout(context)
        showList(context, scope, host)
        return host
    }

    private fun showList(context: Context, scope: CoroutineScope, host: FrameLayout) {
        host.removeAllViews()
        val listView = UiHelpers.scrollableColumn(context) {
            addView(TextView(context).apply {
                text = "Guided test labs for every native Kotlin SDK capability. Add future features by appending one entry in SuitesScreen.kt."
                textSize = 12f
                alpha = 0.75f
            })
            addView(UiHelpers.spacer(context, 10))
            for (suite in suites) {
                addView(UiHelpers.sectionLabel(context, suite.group.uppercase()))
                addView(
                    UiHelpers.card(context) {
                        isClickable = true
                        setOnClickListener { showSuite(context, scope, host, suite) }
                        addView(TextView(context).apply {
                            text = "${suite.title}  ›"
                            textSize = 14f
                            setTypeface(null, Typeface.BOLD)
                        })
                        addView(UiHelpers.spacer(context, 2))
                        addView(TextView(context).apply {
                            text = suite.subtitle
                            textSize = 12f
                            alpha = 0.75f
                        })
                    },
                )
                addView(UiHelpers.spacer(context, 8))
            }
        }
        host.addView(listView)
    }

    private fun showSuite(context: Context, scope: CoroutineScope, host: FrameLayout, suite: FeatureSuite) {
        host.removeAllViews()
        val wrapper = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            addView(
                LinearLayout(context).apply {
                    orientation = LinearLayout.HORIZONTAL
                    val p = UiHelpers.dp(context, 12)
                    setPadding(p, UiHelpers.dp(context, 8), p, 0)
                    addView(
                        Button(context).apply {
                            text = "← Suites"
                            setOnClickListener { showList(context, scope, host) }
                        },
                    )
                    addView(TextView(context).apply {
                        text = suite.title
                        textSize = 15f
                        setTypeface(null, Typeface.BOLD)
                        setPadding(UiHelpers.dp(context, 10), 0, 0, 0)
                    })
                },
            )
            addView(
                suite.buildView(context, scope),
                LinearLayout.LayoutParams(
                    LinearLayout.LayoutParams.MATCH_PARENT,
                    0,
                    1f,
                ),
            )
        }
        host.addView(wrapper)
    }
}
