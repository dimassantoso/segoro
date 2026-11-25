package com.segoro.terminal

import android.content.Context
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Typeface
import android.view.GestureDetector
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.View
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputMethodManager
import kotlin.math.abs
import kotlin.math.floor
import kotlin.math.max

interface TerminalInputListener {
    fun onTextInput(text: String)
    fun onBackspace()
    fun onEnter()
    fun onSpecialKey(seq: String)
    fun onControlKey(ctrlByte: Int)
    fun onGridResize(cols: Int, rows: Int)
    fun onScrollChanged(scrollBack: Int)
    fun onLongPressMenu()
}

private data class RenderRun(
    val text: String,
    val fg: Int,
    val bg: Int,
    val flags: Int
)

private class ParsedFrame(
    val cols: Int,
    val rows: Int,
    val cursorCol: Int,
    val cursorRow: Int,
    val cursorVisible: Boolean,
    val scrollbackLen: Int,
    val altScreen: Boolean,
    val lines: List<List<RenderRun>>
)

/**
 * Native Android terminal canvas rendering the Rust `segoro_core` VT100 grid directly on #000000.
 * Accepts direct typing via Android IME (Samsung Keyboard, Gboard, hardware keyboards) with no
 * separate chat input box.
 */
class TerminalCanvasView(
    context: Context,
    private val inputListener: TerminalInputListener
) : View(context) {

    companion object {
        private val BG_BLACK = Color.BLACK
        private val CURSOR_ACCENT = Color.parseColor("#58A6FF")
        private val SCROLL_BADGE_BG = Color.parseColor("#1C1C1C")
        private val SCROLL_BADGE_TEXT = Color.parseColor("#B4B4B4")
        private const val MIN_FONT_SP = 10f
        private const val MAX_FONT_SP = 18f
    }

    private val textPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        typeface = Typeface.MONOSPACE
        color = Color.parseColor("#F2F2F2")
    }
    private val bgPaint = Paint().apply { style = Paint.Style.FILL }
    private val cursorPaint = Paint().apply {
        style = Paint.Style.FILL
        color = CURSOR_ACCENT
    }
    private val badgeTextPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        typeface = Typeface.MONOSPACE
        color = SCROLL_BADGE_TEXT
    }

    private var fontSizeSp = 13f
    private var charWidth = 1f
    private var lineHeight = 1f
    private var baselineOffset = 1f
    private val padH = (10 * resources.displayMetrics.density).toInt()
    private val padV = (8 * resources.displayMetrics.density).toInt()

    private var gridCols = 52
    private var gridRows = 24
    private var scrollBack = 0
    private var scrollAccumPx = 0f
    private var isDragging = false
    private var lastTouchY = 0f

    @Volatile private var frame: ParsedFrame? = null

    private val gestureDetector = GestureDetector(context, object : GestureDetector.SimpleOnGestureListener() {
        override fun onSingleTapUp(e: MotionEvent): Boolean {
            if (scrollBack > 0 && e.y < padV + lineHeight * 2 && e.x > width * 0.65f) {
                resetScroll()
                return true
            }
            focusAndShowKeyboard()
            return true
        }

        override fun onLongPress(e: MotionEvent) {
            inputListener.onLongPressMenu()
        }
    })

    init {
        isFocusable = true
        isFocusableInTouchMode = true
        isClickable = true
        setBackgroundColor(BG_BLACK)
        applyFontSize(fontSizeSp)
    }

    fun adjustFontSize(deltaSp: Float) {
        val next = (fontSizeSp + deltaSp).coerceIn(MIN_FONT_SP, MAX_FONT_SP)
        if (abs(next - fontSizeSp) >= 0.5f) {
            applyFontSize(next)
            recomputeGridSize(width, height)
            invalidate()
        }
    }

    private fun applyFontSize(sp: Float) {
        fontSizeSp = sp
        val px = sp * resources.displayMetrics.scaledDensity
        textPaint.textSize = px
        badgeTextPaint.textSize = 11f * resources.displayMetrics.scaledDensity
        val fm = textPaint.fontMetrics
        charWidth = max(1f, textPaint.measureText("M"))
        lineHeight = max(1f, (fm.descent - fm.ascent) * 1.15f)
        baselineOffset = -fm.ascent + (lineHeight - (fm.descent - fm.ascent)) * 0.5f
    }

    fun currentCols(): Int = gridCols
    fun currentRows(): Int = gridRows
    fun currentScrollBack(): Int = scrollBack

    fun resetScroll() {
        if (scrollBack != 0) {
            scrollBack = 0
            inputListener.onScrollChanged(0)
        }
    }

    fun focusAndShowKeyboard() {
        requestFocus()
        val imm = context.getSystemService(Context.INPUT_METHOD_SERVICE) as? InputMethodManager
        imm?.showSoftInput(this, InputMethodManager.SHOW_IMPLICIT)
    }

    fun updateFrame(encoded: String) {
        if (encoded.isEmpty()) return
        frame = parseFrame(encoded)
        val maxSb = frame?.scrollbackLen ?: 0
        if (scrollBack > maxSb) {
            scrollBack = maxSb
        }
        invalidate()
    }

    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
        super.onSizeChanged(w, h, oldw, oldh)
        recomputeGridSize(w, h)
    }

    private fun recomputeGridSize(w: Int, h: Int) {
        if (w <= 0 || h <= 0) return
        val usableW = max(1, w - padH * 2)
        val usableH = max(1, h - padV * 2)
        val newCols = floor(usableW / charWidth).toInt().coerceIn(20, 200)
        val newRows = floor(usableH / lineHeight).toInt().coerceIn(6, 120)
        if (newCols != gridCols || newRows != gridRows) {
            gridCols = newCols
            gridRows = newRows
            inputListener.onGridResize(newCols, newRows)
        }
    }

    override fun onTouchEvent(event: MotionEvent): Boolean {
        gestureDetector.onTouchEvent(event)
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                lastTouchY = event.y
                scrollAccumPx = 0f
                isDragging = false
                return true
            }
            MotionEvent.ACTION_MOVE -> {
                val dy = event.y - lastTouchY
                lastTouchY = event.y
                val maxSb = frame?.scrollbackLen ?: 0
                if (maxSb > 0 && (isDragging || abs(dy) > 4f)) {
                    isDragging = true
                    scrollAccumPx += dy
                    val lineDelta = (scrollAccumPx / lineHeight).toInt()
                    if (lineDelta != 0) {
                        scrollAccumPx -= lineDelta * lineHeight
                        val next = (scrollBack + lineDelta).coerceIn(0, maxSb)
                        if (next != scrollBack) {
                            scrollBack = next
                            inputListener.onScrollChanged(scrollBack)
                        }
                    }
                }
                return true
            }
            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                isDragging = false
                return true
            }
        }
        return super.onTouchEvent(event)
    }

    override fun onCheckIsTextEditor(): Boolean = true

    override fun onCreateInputConnection(outAttrs: EditorInfo): InputConnection {
        // TYPE_NULL matches Termux's TerminalView: disables IME composing/autocorrect so every key
        // goes straight to the shell on Samsung Keyboard and Gboard.
        outAttrs.inputType = android.text.InputType.TYPE_NULL
        outAttrs.imeOptions = EditorInfo.IME_FLAG_NO_FULLSCREEN or EditorInfo.IME_ACTION_NONE
        return object : BaseInputConnection(this, false) {
            override fun commitText(text: CharSequence?, newCursorPosition: Int): Boolean {
                val s = text?.toString() ?: return true
                if (s.isNotEmpty()) {
                    resetScroll()
                    if (s == "\n" || s == "\r") {
                        inputListener.onEnter()
                    } else {
                        inputListener.onTextInput(s)
                    }
                }
                return true
            }

            override fun deleteSurroundingText(beforeLength: Int, afterLength: Int): Boolean {
                resetScroll()
                val count = beforeLength.coerceIn(1, 64)
                repeat(count) { inputListener.onBackspace() }
                return true
            }

            override fun sendKeyEvent(event: KeyEvent): Boolean {
                // Route once through View.dispatchKeyEvent -> onKeyDown (no duplicate keystrokes)
                return dispatchKeyEvent(event)
            }
        }
    }

    override fun onKeyDown(keyCode: Int, event: KeyEvent): Boolean {
        if (event.action != KeyEvent.ACTION_DOWN) return super.onKeyDown(keyCode, event)
        resetScroll()

        when (keyCode) {
            KeyEvent.KEYCODE_DEL -> {
                inputListener.onBackspace()
                return true
            }
            KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER -> {
                inputListener.onEnter()
                return true
            }
            KeyEvent.KEYCODE_TAB -> {
                inputListener.onSpecialKey("\t")
                return true
            }
            KeyEvent.KEYCODE_ESCAPE -> {
                inputListener.onSpecialKey("\u001B")
                return true
            }
            KeyEvent.KEYCODE_DPAD_UP -> {
                inputListener.onSpecialKey("\u001B[A")
                return true
            }
            KeyEvent.KEYCODE_DPAD_DOWN -> {
                inputListener.onSpecialKey("\u001B[B")
                return true
            }
            KeyEvent.KEYCODE_DPAD_RIGHT -> {
                inputListener.onSpecialKey("\u001B[C")
                return true
            }
            KeyEvent.KEYCODE_DPAD_LEFT -> {
                inputListener.onSpecialKey("\u001B[D")
                return true
            }
        }

        val unicode = event.unicodeChar
        if (event.isCtrlPressed && unicode in 1..127) {
            val ctrl = unicode and 0x1F
            inputListener.onControlKey(ctrl)
            return true
        }
        if (unicode != 0 && !event.isAltPressed && !event.isMetaPressed) {
            inputListener.onTextInput(String(Character.toChars(unicode)))
            return true
        }
        return super.onKeyDown(keyCode, event)
    }

    override fun onDraw(canvas: Canvas) {
        canvas.drawColor(BG_BLACK)
        val f = frame ?: return

        var y = padV.toFloat()
        for (r in 0 until f.rows) {
            val runs = f.lines.getOrNull(r)
            if (runs != null) {
                var col = 0
                for (run in runs) {
                    val x = padH + col * charWidth
                    val runWidth = run.text.length * charWidth
                    if (run.bg != BG_BLACK) {
                        bgPaint.color = run.bg
                        canvas.drawRect(x, y, x + runWidth, y + lineHeight, bgPaint)
                    }

                    val bold = (run.flags and 1) != 0
                    val dim = (run.flags and 2) != 0
                    val underline = (run.flags and 4) != 0
                    textPaint.isFakeBoldText = bold
                    textPaint.isUnderlineText = underline
                    textPaint.color = if (dim) dimColor(run.fg) else run.fg

                    // Skip drawing pure spaces when no underline is active
                    if (underline || run.text.any { it != ' ' }) {
                        canvas.drawText(run.text, x, y + baselineOffset, textPaint)
                    }
                    col += run.text.length
                }
            }

            // Draw solid accent block cursor at live prompt cell
            if (f.cursorVisible && r == f.cursorRow && f.cursorCol in 0 until f.cols) {
                val cx = padH + f.cursorCol * charWidth
                canvas.drawRect(cx, y, cx + charWidth, y + lineHeight, cursorPaint)
                val charUnder = charAt(runs, f.cursorCol)
                if (charUnder != ' ') {
                    textPaint.isFakeBoldText = false
                    textPaint.isUnderlineText = false
                    textPaint.color = BG_BLACK
                    canvas.drawText(charUnder.toString(), cx, y + baselineOffset, textPaint)
                }
            }
            y += lineHeight
        }

        // Quiet scrollback indicator only when scrolled up
        if (scrollBack > 0) {
            val label = "History -$scrollBack  (tap for live)"
            val tw = badgeTextPaint.measureText(label)
            val dp = resources.displayMetrics.density
            val left = width - padH - tw - 16 * dp
            val top = padV.toFloat()
            bgPaint.color = SCROLL_BADGE_BG
            canvas.drawRoundRect(left, top, width - padH.toFloat(), top + 24 * dp, 4 * dp, 4 * dp, bgPaint)
            canvas.drawText(label, left + 8 * dp, top + 16 * dp, badgeTextPaint)
        }
    }

    private fun charAt(runs: List<RenderRun>?, targetCol: Int): Char {
        if (runs == null) return ' '
        var offset = 0
        for (run in runs) {
            if (targetCol < offset + run.text.length) {
                return run.text[targetCol - offset]
            }
            offset += run.text.length
        }
        return ' '
    }

    private fun dimColor(color: Int): Int {
        val r = (Color.red(color) * 2) / 3
        val g = (Color.green(color) * 2) / 3
        val b = (Color.blue(color) * 2) / 3
        return Color.rgb(r, g, b)
    }

    private fun parseFrame(encoded: String): ParsedFrame? {
        val firstNl = encoded.indexOf('\n')
        if (firstNl <= 0) return null
        val headerParts = encoded.substring(0, firstNl).split(',')
        if (headerParts.size < 7) return null

        val cols = headerParts[0].toIntOrNull() ?: return null
        val rows = headerParts[1].toIntOrNull() ?: return null
        val cursorCol = headerParts[2].toIntOrNull() ?: 0
        val cursorRow = headerParts[3].toIntOrNull() ?: 0
        val cursorVisible = headerParts[4] == "1"
        val scrollbackLen = headerParts[5].toIntOrNull() ?: 0
        val altScreen = headerParts[6] == "1"

        val lines = ArrayList<List<RenderRun>>(rows)
        var pos = firstNl + 1
        val len = encoded.length
        for (r in 0 until rows) {
            if (pos > len) {
                lines.add(emptyList())
                continue
            }
            val nl = encoded.indexOf('\n', pos).let { if (it < 0) len else it }
            val lineStr = encoded.substring(pos, nl)
            pos = nl + 1
            lines.add(parseRuns(lineStr))
        }
        return ParsedFrame(cols, rows, cursorCol, cursorRow, cursorVisible, scrollbackLen, altScreen, lines)
    }

    private fun parseRuns(line: String): List<RenderRun> {
        if (line.isEmpty()) return emptyList()
        val runs = ArrayList<RenderRun>(4)
        var fg = Color.parseColor("#F2F2F2")
        var bg = BG_BLACK
        var flags = 0
        var i = 0
        val n = line.length

        while (i < n) {
            if (line[i] == '\u0001') {
                val endStyle = line.indexOf('\u0002', i + 1)
                if (endStyle > i + 1) {
                    val spec = line.substring(i + 1, endStyle)
                    // Format: RRGGBB,RRGGBB,F
                    if (spec.length >= 15 && spec[6] == ',' && spec[13] == ',') {
                        fg = parseHexRgb(spec, 0, fg)
                        bg = parseHexRgb(spec, 7, bg)
                        flags = (spec[14] - '0').coerceIn(0, 7)
                    }
                    i = endStyle + 1
                    continue
                }
            }
            val nextStyle = line.indexOf('\u0001', i).let { if (it < 0) n else it }
            if (nextStyle > i) {
                runs.add(RenderRun(line.substring(i, nextStyle), fg, bg, flags))
            }
            i = nextStyle
        }
        return runs
    }

    private fun parseHexRgb(s: String, offset: Int, fallback: Int): Int {
        var value = 0
        for (k in 0 until 6) {
            val d = Character.digit(s[offset + k], 16)
            if (d < 0) return fallback
            value = (value shl 4) or d
        }
        return (0xFF shl 24) or value
    }
}
