package io.github.dhruv1110.ondeviceguardtest

import android.content.Context
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.view.Gravity
import android.view.View
import android.widget.Button
import android.widget.CheckBox
import android.widget.EditText
import android.widget.HorizontalScrollView
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView

internal object UiHelpers {
    fun dp(context: Context, value: Int): Int =
        (value * context.resources.displayMetrics.density).toInt()

    fun scrollableColumn(context: Context, build: LinearLayout.() -> Unit): ScrollView {
        val pad = dp(context, 16)
        val column = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(pad, pad, pad, pad)
            build()
        }
        return ScrollView(context).apply { addView(column) }
    }

    fun card(context: Context, bgColor: Int = 0x10808080, build: LinearLayout.() -> Unit): LinearLayout {
        val pad = dp(context, 12)
        return LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(pad, pad, pad, pad)
            background = GradientDrawable().apply {
                setColor(bgColor)
                cornerRadius = dp(context, 12).toFloat()
                setStroke(dp(context, 1), 0x26808080)
            }
            build()
        }
    }

    fun pill(context: Context, text: String, bgColor: Int, textColor: Int): TextView = TextView(context).apply {
        this.text = text
        textSize = 11f
        setTypeface(null, Typeface.BOLD)
        setTextColor(textColor)
        setPadding(dp(context, 10), dp(context, 4), dp(context, 10), dp(context, 4))
        background = GradientDrawable().apply {
            setColor(bgColor)
            cornerRadius = dp(context, 99).toFloat()
        }
    }

    fun metricTile(context: Context, label: String, value: String, sub: String): LinearLayout =
        card(context, bgColor = 0x0A808080) {
            gravity = Gravity.CENTER_HORIZONTAL
            addView(TextView(context).apply { text = label; textSize = 11f; alpha = 0.7f })
            addView(TextView(context).apply {
                text = value
                textSize = 13f
                typeface = Typeface.MONOSPACE
                setTypeface(typeface, Typeface.BOLD)
            })
            addView(TextView(context).apply { text = sub; textSize = 10f; alpha = 0.7f })
        }

    fun sectionLabel(context: Context, text: String): TextView = TextView(context).apply {
        this.text = text
        textSize = 12f
        setTypeface(null, Typeface.BOLD)
        alpha = 0.75f
        setPadding(0, dp(context, 10), 0, dp(context, 4))
    }

    fun buttonRow(context: Context, vararg buttons: Button): HorizontalScrollView {
        val row = LinearLayout(context).apply {
            orientation = LinearLayout.HORIZONTAL
            val gap = dp(context, 8)
            buttons.forEachIndexed { idx, btn ->
                val lp = LinearLayout.LayoutParams(
                    LinearLayout.LayoutParams.WRAP_CONTENT,
                    LinearLayout.LayoutParams.WRAP_CONTENT,
                )
                if (idx > 0) lp.marginStart = gap
                addView(btn, lp)
            }
        }
        return HorizontalScrollView(context).apply {
            isHorizontalScrollBarEnabled = false
            addView(row)
        }
    }

    fun editBox(context: Context, hint: String, initial: String, lines: Int = 1): EditText =
        EditText(context).apply {
            this.hint = hint
            setText(initial)
            minLines = lines
        }

    fun checkBox(context: Context, label: String, checked: Boolean): CheckBox =
        CheckBox(context).apply {
            text = label
            isChecked = checked
        }

    fun spacer(context: Context, heightDp: Int = 8): View = View(context).apply {
        layoutParams = LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT,
            dp(context, heightDp),
        )
    }
}
