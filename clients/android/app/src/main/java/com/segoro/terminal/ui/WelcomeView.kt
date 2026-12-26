package com.segoro.terminal.ui

import android.content.Context
import android.graphics.Typeface
import android.view.Gravity
import android.view.View
import android.view.ViewGroup.LayoutParams
import android.widget.FrameLayout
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

        val frame = FrameLayout(context)
        val column = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(24), dp(36), dp(24), dp(36))
        }
        column.addView(ImageView(context).apply {
            setImageResource(R.drawable.logo)
            contentDescription = "Segoro"
            scaleType = ImageView.ScaleType.FIT_START
        }, LinearLayout.LayoutParams(dp(184), dp(44)))

        column.addView(
            text("A real terminal on your phone.", 16f, TerminalTheme.TEXT_INK),
            margins(top = 18)
        )

        column.addView(
            View(context).apply { setBackgroundColor(TerminalTheme.LINE_HAIR) },
            LinearLayout.LayoutParams(LayoutParams.MATCH_PARENT, dp(1)).apply { topMargin = dp(28) }
        )

        TIPS.forEachIndexed { i, (title, body) ->
            column.addView(
                text(title, 14f, TerminalTheme.TEXT_INK, bold = true),
                margins(top = if (i == 0) 24 else 18)
            )
            column.addView(
                text(body, 13.5f, TerminalTheme.TEXT_SECONDARY),
                margins(top = 4)
            )
        }

        column.addView(
            actionButton(
                label = "Connect to a server",
                fill = TerminalTheme.ACCENT_SUBTLE_BG,
                pressedFill = TerminalTheme.ACCENT_SUBTLE_PRESSED,
                stroke = TerminalTheme.ACCENT,
                textColor = TerminalTheme.TEXT_INK,
                bold = true,
                action = onConnect
            ),
            margins(top = 36)
        )
        column.addView(
            actionButton(
                label = "Open local terminal",
                fill = TerminalTheme.BG_KEY,
                pressedFill = TerminalTheme.BG_KEY_PRESSED,
                stroke = TerminalTheme.LINE_CONTROL,
                textColor = TerminalTheme.TEXT_SECONDARY,
                bold = false,
                action = onOpenTerminal
            ),
            margins(top = 12)
        )

        val maxW = minOf(resources.displayMetrics.widthPixels, dp(480))
        frame.addView(
            column,
            FrameLayout.LayoutParams(maxW, LayoutParams.WRAP_CONTENT, Gravity.CENTER)
        )
        addView(frame, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT))
    }

    private fun text(value: String, sizeSp: Float, color: Int, bold: Boolean = false) = TextView(context).apply {
        text = value
        textSize = sizeSp
        setTextColor(color)
        if (bold) typeface = Typeface.DEFAULT_BOLD
        setLineSpacing(dp(4).toFloat(), 1f)
    }

    private fun actionButton(
        label: String,
        fill: Int,
        pressedFill: Int,
        stroke: Int,
        textColor: Int,
        bold: Boolean,
        action: () -> Unit
    ) = text(label, 15f, textColor, bold).apply {
        gravity = Gravity.CENTER
        minHeight = dp(48)
        isFocusable = true
        isClickable = true
        setPadding(dp(16), dp(12), dp(16), dp(12))
        background = TerminalTheme.pressableBox(context, fill, pressedFill, 6, stroke)
        setOnClickListener { action() }
    }

    private fun margins(top: Int) =
        LinearLayout.LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT).apply { topMargin = dp(top) }

    private companion object {
        val TIPS = listOf(
            "Type directly on the canvas" to "Tap anywhere to open the keyboard. The bottom keybar holds ESC, TAB, CTRL and arrows.",
            "Hold for more actions" to "Press and hold text to select and copy. Hold a tab to rename or duplicate it.",
            "Keep SSH sessions alive" to "Connections stay active in the background when you switch apps."
        )
    }
}
