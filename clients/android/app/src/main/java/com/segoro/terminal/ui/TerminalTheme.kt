package com.segoro.terminal.ui

import android.content.Context
import android.graphics.Color
import android.graphics.drawable.GradientDrawable

/**
 * Neutral dark palette and flat box helper for the Segoro Android terminal UI.
 */
object TerminalTheme {
    val BG_GROUND = Color.BLACK
    val BG_CHROME = Color.parseColor("#111111")
    val BG_KEY = Color.parseColor("#1C1C1C")
    val LINE_HAIR = Color.parseColor("#222222")
    val LINE_CONTROL = Color.parseColor("#333333")
    val TEXT_INK = Color.parseColor("#F2F2F2")
    val TEXT_SECONDARY = Color.parseColor("#B4B4B4")
    val TEXT_META = Color.parseColor("#8E8E8E")
    val ACCENT = Color.parseColor("#58A6FF")
    val SELECTION_BG = Color.parseColor("#6658A6FF")
    val STATUS_LIVE = Color.parseColor("#3FC07A")
    val STATUS_IDLE = Color.parseColor("#6E6E6E")
    val DANGER_INK = Color.parseColor("#E5566F")
    val DANGER_BG = Color.parseColor("#241216")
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
}
