package io.github.dhruv1110.ondeviceguardtest

import android.content.Context
import android.graphics.Typeface
import android.text.Editable
import android.text.TextWatcher
import android.view.View
import android.widget.Button
import android.widget.LinearLayout
import android.widget.TextView
import io.github.dhruv1110.ondeviceguard.Action
import io.github.dhruv1110.ondeviceguard.GuardDetectors
import io.github.dhruv1110.ondeviceguard.GuardEngine
import io.github.dhruv1110.ondeviceguard.GuardPacks
import io.github.dhruv1110.ondeviceguard.PackDetectorDescriptor
import io.github.dhruv1110.ondeviceguard.normalizeAllowlistTerm
import io.github.dhruv1110.ondeviceguard.packCatalogModel
import io.github.dhruv1110.ondeviceguard.packPolicy
import io.github.dhruv1110.ondeviceguard.useSuspending
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

internal object CatalogSuiteScreen {
    fun build(context: Context, scope: CoroutineScope): View {
        val searchField = UiHelpers.editBox(context, "Filter detectors by ID, category, or algorithm", "")
        val termField = UiHelpers.editBox(context, "Allowlist term to normalize", "de\u200B89 3704")
        val statsRow = LinearLayout(context).apply { orientation = LinearLayout.HORIZONTAL }
        val extraBox = LinearLayout(context).apply { orientation = LinearLayout.VERTICAL }
        val listBox = LinearLayout(context).apply { orientation = LinearLayout.VERTICAL }

        var allDetectors: List<PackDetectorDescriptor> = emptyList()
        var packCount = 0

        fun renderList() {
            val q = searchField.text.toString().trim().lowercase()
            val filtered = if (q.isEmpty()) {
                allDetectors
            } else {
                allDetectors.filter {
                    it.id.lowercase().contains(q) ||
                        it.algorithm.lowercase().contains(q) ||
                        it.category.lowercase().contains(q)
                }
            }

            statsRow.removeAllViews()
            val gap = UiHelpers.dp(context, 6)
            listOf(
                Triple("Detectors", "${allDetectors.size}", "embedded"),
                Triple("Packs", "$packCount", "official"),
                Triple("Showing", "${filtered.size}", "filtered"),
            ).forEachIndexed { idx, (label, value, sub) ->
                val lp = LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f)
                if (idx > 0) lp.marginStart = gap
                statsRow.addView(UiHelpers.metricTile(context, label, value, sub), lp)
            }

            listBox.removeAllViews()
            for (d in filtered) {
                listBox.addView(
                    UiHelpers.card(context) {
                        addView(
                            LinearLayout(context).apply {
                                orientation = LinearLayout.HORIZONTAL
                                addView(TextView(context).apply {
                                    text = d.id
                                    textSize = 12f
                                    typeface = Typeface.MONOSPACE
                                    setTypeface(typeface, Typeface.BOLD)
                                })
                                addView(View(context).apply { layoutParams = LinearLayout.LayoutParams(0, 1, 1f) })
                                addView(UiHelpers.pill(context, friendlyCategory(d.category), 0x203F51B5, 0xFF3F51B5.toInt()))
                            },
                        )
                        addView(TextView(context).apply { text = "Method: ${d.algorithm}"; textSize = 12f })
                        addView(TextView(context).apply {
                            text = "Evidence: ${d.evidence} · View: ${d.view} · Coverage: ${d.coverage}"
                            textSize = 11f
                            alpha = 0.75f
                        })
                    },
                )
                listBox.addView(UiHelpers.spacer(context, 6))
            }
        }

        fun showExtra(text: String) {
            extraBox.removeAllViews()
            extraBox.addView(
                UiHelpers.card(context) {
                    addView(TextView(context).apply {
                        this.text = text
                        textSize = 11f
                        typeface = Typeface.MONOSPACE
                        setTextIsSelectable(true)
                    })
                },
            )
            extraBox.addView(UiHelpers.spacer(context, 8))
        }

        searchField.addTextChangedListener(object : TextWatcher {
            override fun beforeTextChanged(s: CharSequence?, start: Int, count: Int, after: Int) = Unit
            override fun onTextChanged(s: CharSequence?, start: Int, before: Int, count: Int) = renderList()
            override fun afterTextChanged(s: Editable?) = Unit
        })

        // Load catalog immediately
        scope.launch {
            val loaded = withContext(Dispatchers.Default) {
                runCatching {
                    GuardEngine(null).useSuspending { it.packCatalogModel() }
                }.getOrNull()
            }
            if (loaded != null) {
                allDetectors = loaded.detectors
                packCount = loaded.packs.size
                renderList()
            }
        }

        return UiHelpers.scrollableColumn(context) {
            addView(statsRow)
            addView(UiHelpers.spacer(context, 10))
            addView(
                UiHelpers.buttonRow(
                    context,
                    Button(context).apply {
                        text = "Describe Plan"
                        setOnClickListener {
                            scope.launch {
                                val res = withContext(Dispatchers.Default) {
                                    runCatching {
                                        GuardEngine(null).useSuspending { engine ->
                                            val doc = packPolicy(id = "android.sample", version = "1") {
                                                mandatory(GuardPacks.CREDENTIALS_ALL_V1)
                                                pack(GuardPacks.PRIVACY_EXTENDED_V1)
                                                exclude(GuardDetectors.EMAIL_ADDRESS_V1)
                                                override(GuardDetectors.PAYMENT_CARD_V1, onMatch = Action.BLOCK)
                                            }
                                            val compiled = engine.compilePlan(doc)
                                            try { "describePlan():\n${compiled.describePlan()}" } finally { compiled.destroy() }
                                        }
                                    }.getOrElse { "Describe error: ${it::class.simpleName}" }
                                }
                                showExtra(res)
                            }
                        }
                    },
                    Button(context).apply {
                        text = "Normalize Term"
                        setOnClickListener {
                            val raw = termField.text.toString()
                            scope.launch {
                                val res = withContext(Dispatchers.Default) {
                                    runCatching { "Normalized allowlist term: ${normalizeAllowlistTerm(raw)}" }
                                        .getOrElse { "Normalize error: ${it::class.simpleName}" }
                                }
                                showExtra(res)
                            }
                        }
                    },
                    Button(context).apply {
                        text = "Notices Asset"
                        setOnClickListener {
                            scope.launch {
                                val res = withContext(Dispatchers.IO) {
                                    runCatching {
                                        val txt = context.assets.open("ondevice_guard/THIRD_PARTY_NOTICES.txt").bufferedReader().use { it.readText() }
                                        val preview = if (txt.length > 2000) txt.substring(0, 2000) + "\n…(truncated)" else txt
                                        "ThirdPartyNotices (${txt.length} chars):\n\n$preview"
                                    }.getOrElse { "Notices error: ${it::class.simpleName}" }
                                }
                                showExtra(res)
                            }
                        }
                    },
                ),
            )
            addView(UiHelpers.spacer(context, 8))
            addView(termField)
            addView(UiHelpers.spacer(context, 8))
            addView(extraBox)
            addView(searchField)
            addView(UiHelpers.spacer(context, 8))
            addView(listBox)
        }
    }
}
