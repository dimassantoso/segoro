package com.segoro.terminal.ui

import android.content.Context
import android.graphics.Typeface
import android.view.Gravity
import android.view.ViewGroup.LayoutParams
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import com.segoro.terminal.R

/** Shown once over the terminal, the first time the app opens. */
class WelcomeView(
    context: Context,
    onConnect: () -> Unit,
    onOpenTerminal: () -> Unit
) : ScrollView(context) {
    private fun dp(value: Int) = TerminalTheme.dp(context, value)

    init {
        setBackgroundColor(TerminalTheme.BG_GROUND)
        isFillViewport = true
        isClickable = true // Keep taps from reaching the terminal behind
        fitsSystemWindows = true

        val column = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(28), dp(32), dp(28), dp(32))
        }
        column.addView(ImageView(context).apply {
            setImageResource(R.drawable.logo)
            contentDescription = "Segoro"
        }, LinearLayout.LayoutParams(dp(200), dp(48)))
        column.addView(text("A real terminal on your phone.", 16f, TerminalTheme.TEXT_INK), margins(top = 20))

        TIPS.forEachIndexed { i, (title, body) ->
            column.addView(
                text(title, 14f, TerminalTheme.TEXT_INK, bold = true), margins(top = if (i == 0) 36 else 20)
            )
            column.addView(text(body, 14f, TerminalTheme.TEXT_SECONDARY), margins(top = 4))
        }

        column.addView(button("Connect to a server", TerminalTheme.ACCENT, onConnect), margins(top = 40))
        column.addView(button("Open the terminal", TerminalTheme.LINE_CONTROL, onOpenTerminal), margins(top = 12))
        addView(column, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT))
    }

    private fun text(value: String, sizeSp: Float, color: Int, bold: Boolean = false) = TextView(context).apply {
        text = value
        textSize = sizeSp
        setTextColor(color)
        if (bold) typeface = Typeface.DEFAULT_BOLD
        setLineSpacing(dp(3).toFloat(), 1f)
    }

    private fun button(label: String, stroke: Int, action: () -> Unit) = text(label, 15f, TerminalTheme.TEXT_INK).apply {
        gravity = Gravity.CENTER
        minHeight = dp(48)
        isFocusable = true
        background = TerminalTheme.flatBox(context, TerminalTheme.BG_KEY, 6, stroke)
        setOnClickListener { action() }
    }

    private fun margins(top: Int) =
        LinearLayout.LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT).apply { topMargin = dp(top) }

    private companion object {
        val TIPS = listOf(
            "Type on the screen" to "Tap the terminal to open the keyboard. The bottom row has ESC, TAB, CTRL and arrows.",
            "Press and hold" to "Hold text to copy it. Hold a tab to rename or duplicate it.",
            "Stay connected" to "SSH sessions keep running when you leave the app."
        )
    }
}
