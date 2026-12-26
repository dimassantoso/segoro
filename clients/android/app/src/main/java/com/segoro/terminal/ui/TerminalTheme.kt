package com.segoro.terminal.ui

import android.app.AlertDialog
import android.content.Context
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.Drawable
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.LayerDrawable
import android.graphics.drawable.StateListDrawable
import android.widget.EditText

/**
 * Neutral dark palette and tactile flat-surface helpers for the Segoro Android terminal UI.
 */
object TerminalTheme {
    val BG_GROUND = Color.BLACK
    val BG_CHROME = Color.parseColor("#111111")
    val BG_TAB_ACTIVE = Color.parseColor("#191919")
    val BG_KEY = Color.parseColor("#1C1C1C")
    val BG_KEY_PRESSED = Color.parseColor("#2A2A2A")
    val LINE_HAIR = Color.parseColor("#222222")
    val LINE_CONTROL = Color.parseColor("#333333")
    val TEXT_INK = Color.parseColor("#F2F2F2")
    val TEXT_SECONDARY = Color.parseColor("#B4B4B4")
    val TEXT_META = Color.parseColor("#8E8E8E")
    val ACCENT = Color.parseColor("#58A6FF")
    val ACCENT_SUBTLE_BG = Color.parseColor("#132236")
    val ACCENT_SUBTLE_PRESSED = Color.parseColor("#1B314D")
    val SELECTION_BG = Color.parseColor("#6658A6FF")
    val STATUS_LIVE = Color.parseColor("#3FC07A")
    val STATUS_IDLE = Color.parseColor("#6E6E6E")
    val DANGER_INK = Color.parseColor("#E5566F")
    val DANGER_BG = Color.parseColor("#241216")
    val DANGER_PRESSED = Color.parseColor("#331820")
    val DANGER_LINE = Color.parseColor("#5A2430")
    val WARN_INK = Color.parseColor("#E0B050")

    fun dp(context: Context, value: Int): Int = (value * context.resources.displayMetrics.density).toInt()

    fun flatBox(context: Context, fill: Int, radiusDp: Int, stroke: Int? = null): GradientDrawable {
        return GradientDrawable().apply {
            shape = GradientDrawable.RECTANGLE
            cornerRadius = dp(context, radiusDp).toFloat()
            setColor(fill)
            if (stroke != null) setStroke(dp(context, 1), stroke)
        }
    }

    /** Flat control surface with crisp pressed and keyboard-focus states (no glow or bounce). */
    fun pressableBox(
        context: Context,
        fill: Int,
        pressedFill: Int,
        radiusDp: Int,
        stroke: Int? = null,
        focusStroke: Int = ACCENT
    ): Drawable {
        val states = StateListDrawable()
        states.addState(
            intArrayOf(android.R.attr.state_pressed),
            flatBox(context, pressedFill, radiusDp, stroke)
        )
        states.addState(
            intArrayOf(android.R.attr.state_focused),
            flatBox(context, fill, radiusDp, focusStroke)
        )
        states.addState(
            intArrayOf(),
            flatBox(context, fill, radiusDp, stroke)
        )
        return states
    }

    /** Utilitarian tab background: flat ground for inactive, subtle surface + 2dp accent bottom bar for active. */
    fun tabBox(context: Context, active: Boolean): Drawable {
        if (!active) {
            return pressableBox(context, BG_CHROME, BG_KEY, 4, LINE_HAIR)
        }
        val fill = GradientDrawable().apply {
            shape = GradientDrawable.RECTANGLE
            cornerRadii = floatArrayOf(
                dp(context, 4).toFloat(), dp(context, 4).toFloat(),
                dp(context, 4).toFloat(), dp(context, 4).toFloat(),
                0f, 0f, 0f, 0f
            )
            setColor(BG_TAB_ACTIVE)
        }
        val underline = GradientDrawable().apply {
            shape = GradientDrawable.RECTANGLE
            setColor(ACCENT)
        }
        val layers = LayerDrawable(arrayOf(fill, underline))
        layers.setLayerHeight(1, dp(context, 2))
        layers.setLayerGravity(1, android.view.Gravity.BOTTOM)
        return layers
    }

    /** Styled dark monospace input with 44dp touch height and visible focus border. */
    fun styleInput(context: Context, editText: EditText, monospace: Boolean = true): EditText {
        val states = StateListDrawable()
        states.addState(
            intArrayOf(android.R.attr.state_focused),
            flatBox(context, BG_KEY, 6, ACCENT)
        )
        states.addState(
            intArrayOf(),
            flatBox(context, BG_KEY, 6, LINE_CONTROL)
        )
        editText.apply {
            setTextColor(TEXT_INK)
            setHintTextColor(TEXT_META)
            if (monospace) typeface = Typeface.MONOSPACE
            textSize = 13.5f
            minHeight = dp(context, 44)
            background = states
            setPadding(dp(context, 12), dp(context, 10), dp(context, 12), dp(context, 10))
        }
        return editText
    }

    /** Applies Segoro neutral dark chrome to an AlertDialog after [AlertDialog.show]. */
    fun styleDialog(context: Context, dialog: AlertDialog): AlertDialog {
        dialog.window?.setBackgroundDrawable(flatBox(context, BG_CHROME, 8, LINE_HAIR))
        dialog.getButton(AlertDialog.BUTTON_POSITIVE)?.setTextColor(ACCENT)
        dialog.getButton(AlertDialog.BUTTON_NEGATIVE)?.setTextColor(TEXT_SECONDARY)
        dialog.getButton(AlertDialog.BUTTON_NEUTRAL)?.setTextColor(TEXT_SECONDARY)
        return dialog
    }
}
