package com.segoro.terminal.ui

import android.content.Context
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Rect
import android.graphics.Typeface
import android.view.ActionMode
import android.view.GestureDetector
import android.view.HapticFeedbackConstants
import android.view.KeyEvent
import android.view.Menu
import android.view.MenuItem
import android.view.MotionEvent
import android.view.ScaleGestureDetector
import android.view.View
import android.view.ViewConfiguration
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputMethodManager
import com.segoro.terminal.core.CellRange
import com.segoro.terminal.core.FrameParser
import com.segoro.terminal.core.ParsedFrame
import com.segoro.terminal.core.RenderRun
import com.segoro.terminal.core.SearchHit
import com.segoro.terminal.core.TerminalLink
import com.segoro.terminal.core.TerminalText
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
    fun onFontSizeChanged(sp: Float)
    fun onLongPressMenu()
    fun onCopyText(text: String)
    fun onPasteRequest()
    fun onOpenLink(url: String)
}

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
        private const val MENU_OPEN = 1
        private const val MENU_COPY = 2
        private const val MENU_PASTE = 3
        private const val MENU_SELECT_ALL = 4
        private const val MENU_MORE = 5
        private const val MIN_FONT_SP = 10f
        private const val MAX_FONT_SP = 18f
    }

    private val textPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        typeface = Typeface.MONOSPACE
        color = TerminalTheme.TEXT_INK
    }
    private val bgPaint = Paint().apply { style = Paint.Style.FILL }
    private val cursorPaint = Paint().apply {
        style = Paint.Style.FILL
        color = TerminalTheme.ACCENT
    }
    private val handlePaint = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = TerminalTheme.ACCENT }
    private val badgeTextPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        typeface = Typeface.MONOSPACE
        color = TerminalTheme.TEXT_SECONDARY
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

    private var lastBellCount: Long = 0L
    private var bellFlashUntilMs: Long = 0L
    private var altScrollAccumPx: Float = 0f

    @Volatile private var frame: ParsedFrame? = null
    private var searchHits: List<SearchHit> = emptyList()
    private var activeSearchIndex: Int = -1
    private var isScaling = false

    private val scaleDetector = ScaleGestureDetector(context, object : ScaleGestureDetector.SimpleOnScaleGestureListener() {
        override fun onScaleBegin(detector: ScaleGestureDetector): Boolean {
            isScaling = true
            clearSelection()
            return true
        }

        override fun onScale(detector: ScaleGestureDetector): Boolean {
            val factor = detector.scaleFactor
            if (factor.isFinite() && factor > 0.5f && factor < 2.0f) {
                setFontSizeSp(fontSizeSp * factor, notify = true)
            }
            return true
        }

        override fun onScaleEnd(detector: ScaleGestureDetector) {
            isScaling = false
        }
    })

    private var selFixed: Pair<Int, Int>? = null
    private var selMoving: Pair<Int, Int>? = null
    private var selWord: CellRange? = null
    private var draggingHandle = false
    private var dragOffsetX = 0f
    private var dragOffsetY = 0f
    private var downX = 0f
    private var downY = 0f
    private var actionMode: ActionMode? = null
    private val touchSlop = ViewConfiguration.get(context).scaledTouchSlop
    private val handleRadius = 8 * resources.displayMetrics.density
    private val handleTouchRadius = 24 * resources.displayMetrics.density

    private val gestureDetector = GestureDetector(context, object : GestureDetector.SimpleOnGestureListener() {
        override fun onSingleTapUp(e: MotionEvent): Boolean {
            if (selection() != null) {
                clearSelection()
                return true
            }
            if (scrollBack > 0 && e.y < padV + lineHeight * 2 && e.x > width * 0.65f) {
                resetScroll()
                return true
            }
            linkAt(e.x, e.y)?.let {
                inputListener.onOpenLink(it.url)
                return true
            }
            val f = frame
            if (f != null && f.mouseMode > 0 && scrollBack == 0) {
                val (row, col) = cellAt(e.x, e.y)
                val col1 = (col + 1).coerceAtLeast(1)
                val row1 = (row + 1).coerceAtLeast(1)
                if (f.mouseMode == 2) {
                    inputListener.onSpecialKey("\u001B[<0;$col1;${row1}M\u001B[<0;$col1;${row1}m")
                } else if (col1 <= 223 && row1 <= 223) {
                    val x = (32 + col1).toChar()
                    val y = (32 + row1).toChar()
                    inputListener.onSpecialKey("\u001B[M $x$y\u001B[M#$x$y")
                }
                requestFocus()
                return true
            }
            focusAndShowKeyboard()
            return true
        }

        override fun onLongPress(e: MotionEvent) {
            val f = frame
            val (row, col) = cellAt(e.x, e.y)
            val target = linkAt(e.x, e.y)?.range ?: f?.let { TerminalText.wordAt(it.rowTexts, row, col) }
            if (target == null) {
                clearSelection()
                inputListener.onLongPressMenu()
                return
            }
            performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
            select(target)
            selWord = target
        }
    })

    init {
        isFocusable = true
        isFocusableInTouchMode = true
        isClickable = true
        setBackgroundColor(TerminalTheme.BG_GROUND)
        applyFontSize(fontSizeSp)
    }

    fun adjustFontSize(deltaSp: Float) {
        setFontSizeSp(fontSizeSp + deltaSp, notify = true)
    }

    fun setFontSizeSp(targetSp: Float, notify: Boolean = false) {
        val next = targetSp.coerceIn(MIN_FONT_SP, MAX_FONT_SP)
        if (abs(next - fontSizeSp) >= 0.25f) {
            clearSelection()
            applyFontSize(next)
            recomputeGridSize(width, height)
            invalidate()
            if (notify) {
                inputListener.onFontSizeChanged(fontSizeSp)
            }
        }
    }

    fun currentFontSizeSp(): Float = fontSizeSp

    fun scrollToBack(targetScrollBack: Int) {
        clearSelection()
        val maxSb = frame?.scrollbackLen ?: targetScrollBack.coerceAtLeast(0)
        val clamped = targetScrollBack.coerceIn(0, maxSb)
        if (clamped != scrollBack) {
            scrollBack = clamped
            inputListener.onScrollChanged(scrollBack)
        } else {
            invalidate()
        }
    }

    fun setSearchHighlights(hits: List<SearchHit>, activeIndex: Int) {
        searchHits = hits
        activeSearchIndex = activeIndex
        invalidate()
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
    fun currentFrame(): ParsedFrame? = frame

    fun syncBellBaseline(bellCount: Long) {
        lastBellCount = bellCount
    }

    fun resetScroll() {
        clearSelection()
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
        if (encoded.isEmpty() || selection() != null) return
        val parsed = FrameParser.parse(encoded)
        frame = parsed
        if (parsed != null) {
            if (parsed.bellCount > lastBellCount) {
                lastBellCount = parsed.bellCount
                bellFlashUntilMs = android.os.SystemClock.uptimeMillis() + 140L
                performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK)
                postDelayed({ invalidate() }, 150L)
            }
            val maxSb = parsed.scrollbackLen
            if (scrollBack > maxSb) {
                scrollBack = maxSb
            }
        }
        invalidate()
    }

    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
        super.onSizeChanged(w, h, oldw, oldh)
        clearSelection()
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

    // --- Text selection & links ---

    private fun cellAt(x: Float, y: Float): Pair<Int, Int> {
        val f = frame ?: return 0 to 0
        val row = floor((y - padV) / lineHeight).toInt().coerceIn(0, max(0, f.rows - 1))
        val col = floor((x - padH) / charWidth).toInt().coerceIn(0, max(0, f.cols - 1))
        return row to col
    }

    private fun linkAt(x: Float, y: Float): TerminalLink? {
        val f = frame ?: return null
        val row = floor((y - padV) / lineHeight).toInt()
        val col = floor((x - padH) / charWidth).toInt()
        return f.links.firstOrNull { it.range.contains(row, col) }
    }

    private fun isAfter(a: Pair<Int, Int>, b: Pair<Int, Int>) =
        a.first > b.first || (a.first == b.first && a.second > b.second)

    private fun selection(): CellRange? {
        val a = selFixed ?: return null
        val b = selMoving ?: return null
        val (s, e) = if (isAfter(a, b)) b to a else a to b
        return CellRange(s.first, s.second, e.first, e.second)
    }

    private fun select(range: CellRange) {
        selFixed = range.startRow to range.startCol
        selMoving = range.endRow to range.endCol
        invalidate()
    }

    fun clearSelection() {
        if (selFixed == null) return
        selFixed = null
        selMoving = null
        selWord = null
        draggingHandle = false
        actionMode?.finish()
        actionMode = null
        invalidate()
        inputListener.onScrollChanged(scrollBack)
    }

    private fun handleCenter(range: CellRange, atEnd: Boolean): Pair<Float, Float> {
        val row = if (atEnd) range.endRow else range.startRow
        val col = if (atEnd) range.endCol + 1 else range.startCol
        return (padH + col * charWidth) to (padV + (row + 1) * lineHeight + handleRadius * 0.6f)
    }

    private fun grabHandle(x: Float, y: Float): Boolean {
        val range = selection() ?: return false
        fun distance(atEnd: Boolean): Float {
            val (hx, hy) = handleCenter(range, atEnd)
            return kotlin.math.hypot(x - hx, y - hy)
        }
        val atEnd = distance(true) <= distance(false)
        if (distance(atEnd) > handleTouchRadius) return false
        val start = range.startRow to range.startCol
        val end = range.endRow to range.endCol
        selFixed = if (atEnd) start else end
        selMoving = if (atEnd) end else start
        val moving = if (atEnd) end else start
        dragOffsetX = padH + (moving.second + 0.5f) * charWidth - x
        dragOffsetY = padV + (moving.first + 0.5f) * lineHeight - y
        draggingHandle = true
        return true
    }

    private fun onSelectionTouch(event: MotionEvent) {
        when (event.actionMasked) {
            MotionEvent.ACTION_MOVE -> {
                val word = selWord
                if (draggingHandle) {
                    selMoving = cellAt(event.x + dragOffsetX, event.y + dragOffsetY)
                } else if (word != null) {
                    if (kotlin.math.hypot(event.x - downX, event.y - downY) < touchSlop) return
                    val cell = cellAt(event.x, event.y)
                    val wordStart = word.startRow to word.startCol
                    selFixed = if (isAfter(wordStart, cell)) word.endRow to word.endCol else wordStart
                    selMoving = cell
                } else {
                    return
                }
                actionMode?.hide(ActionMode.DEFAULT_HIDE_DURATION.toLong())
                invalidate()
            }
            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                if (!draggingHandle && selWord == null) return
                draggingHandle = false
                selWord = null
                showSelectionMenu()
            }
        }
    }

    private fun selectedLink(): TerminalLink? {
        val range = selection() ?: return null
        return frame?.links?.firstOrNull { it.range == range }
    }

    private fun showSelectionMenu() {
        actionMode?.let {
            it.invalidate()
            it.invalidateContentRect()
            it.hide(0)
            return
        }
        actionMode = startActionMode(object : ActionMode.Callback2() {
            override fun onCreateActionMode(mode: ActionMode, menu: Menu): Boolean {
                menu.add(Menu.NONE, MENU_OPEN, 0, "Open link")
                menu.add(Menu.NONE, MENU_COPY, 1, "Copy")
                menu.add(Menu.NONE, MENU_PASTE, 2, "Paste")
                menu.add(Menu.NONE, MENU_SELECT_ALL, 3, "Select all")
                menu.add(Menu.NONE, MENU_MORE, 4, "More")
                return true
            }

            override fun onPrepareActionMode(mode: ActionMode, menu: Menu): Boolean {
                menu.findItem(MENU_OPEN).isVisible = selectedLink() != null
                return true
            }

            override fun onActionItemClicked(mode: ActionMode, item: MenuItem): Boolean = onSelectionAction(item.itemId)

            override fun onDestroyActionMode(mode: ActionMode) {
                actionMode = null
                clearSelection()
            }

            override fun onGetContentRect(mode: ActionMode, view: View, outRect: Rect) {
                val r = selection() ?: return super.onGetContentRect(mode, view, outRect)
                val oneRow = r.startRow == r.endRow
                outRect.set(
                    if (oneRow) (padH + r.startCol * charWidth).toInt() else padH,
                    (padV + r.startRow * lineHeight).toInt(),
                    if (oneRow) (padH + (r.endCol + 1) * charWidth).toInt() else width - padH,
                    (padV + (r.endRow + 1) * lineHeight + handleRadius * 2).toInt()
                )
            }
        }, ActionMode.TYPE_FLOATING)
    }

    private fun onSelectionAction(itemId: Int): Boolean {
        val f = frame ?: return false
        val range = selection() ?: return false
        when (itemId) {
            MENU_SELECT_ALL -> {
                select(CellRange(0, 0, f.rows - 1, f.cols - 1))
                showSelectionMenu()
                return true
            }
            MENU_OPEN -> selectedLink()?.let { inputListener.onOpenLink(it.url) }
            MENU_COPY -> inputListener.onCopyText(TerminalText.extract(f.rowTexts, f.cols, range))
            MENU_PASTE -> inputListener.onPasteRequest()
            MENU_MORE -> inputListener.onLongPressMenu()
            else -> return false
        }
        clearSelection()
        return true
    }

    override fun onTouchEvent(event: MotionEvent): Boolean {
        if (event.actionMasked == MotionEvent.ACTION_DOWN) {
            downX = event.x
            downY = event.y
            if (grabHandle(event.x, event.y)) return true
        }
        if (draggingHandle) {
            onSelectionTouch(event)
            return true
        }
        scaleDetector.onTouchEvent(event)
        if (isScaling || scaleDetector.isInProgress || event.pointerCount > 1) {
            isDragging = false
            return true
        }
        val hadSelection = selection() != null
        gestureDetector.onTouchEvent(event)
        if (hadSelection || selection() != null) {
            onSelectionTouch(event)
            return true
        }
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                lastTouchY = event.y
                scrollAccumPx = 0f
                altScrollAccumPx = 0f
                isDragging = false
                return true
            }
            MotionEvent.ACTION_MOVE -> {
                val dy = event.y - lastTouchY
                lastTouchY = event.y
                val f = frame
                val maxSb = f?.scrollbackLen ?: 0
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
                } else if (f != null && maxSb == 0 && (f.mouseMode > 0 || f.altScreen) && (isDragging || abs(dy) > 6f)) {
                    isDragging = true
                    altScrollAccumPx += dy
                    val ticks = (altScrollAccumPx / lineHeight).toInt()
                    if (ticks != 0) {
                        altScrollAccumPx -= ticks * lineHeight
                        val scrollUp = ticks > 0
                        val count = abs(ticks).coerceAtMost(5)
                        val (row, col) = cellAt(event.x, event.y)
                        val col1 = (col + 1).coerceAtLeast(1)
                        val row1 = (row + 1).coerceAtLeast(1)
                        repeat(count) {
                            if (f.mouseMode == 2) {
                                val btn = if (scrollUp) 64 else 65
                                inputListener.onSpecialKey("\u001B[<$btn;$col1;${row1}M")
                            } else if (f.appCursorKeys) {
                                inputListener.onSpecialKey(if (scrollUp) "\u001BOA" else "\u001BOB")
                            } else {
                                inputListener.onSpecialKey(if (scrollUp) "\u001B[A" else "\u001B[B")
                            }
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

            override fun sendKeyEvent(event: KeyEvent): Boolean = dispatchKeyEvent(event)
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
                val seq = if (frame?.appCursorKeys == true) "\u001BOA" else "\u001B[A"
                inputListener.onSpecialKey(seq)
                return true
            }
            KeyEvent.KEYCODE_DPAD_DOWN -> {
                val seq = if (frame?.appCursorKeys == true) "\u001BOB" else "\u001B[B"
                inputListener.onSpecialKey(seq)
                return true
            }
            KeyEvent.KEYCODE_DPAD_RIGHT -> {
                val seq = if (frame?.appCursorKeys == true) "\u001BOC" else "\u001B[C"
                inputListener.onSpecialKey(seq)
                return true
            }
            KeyEvent.KEYCODE_DPAD_LEFT -> {
                val seq = if (frame?.appCursorKeys == true) "\u001BOD" else "\u001B[D"
                inputListener.onSpecialKey(seq)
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
        val f = frame
        val canvasBg = f?.defaultBg ?: TerminalTheme.BG_GROUND
        canvas.drawColor(canvasBg)
        if (android.os.SystemClock.uptimeMillis() < bellFlashUntilMs) {
            bgPaint.color = 0x22FFFFFF
            canvas.drawRect(0f, 0f, width.toFloat(), height.toFloat(), bgPaint)
        }
        if (f == null) return

        val startAbsLine = if (f.altScreen) 0 else (f.scrollbackLen - scrollBack).coerceAtLeast(0)
        var y = padV.toFloat()
        for (r in 0 until f.rows) {
            val runs = f.lines.getOrNull(r)
            if (runs != null) {
                var col = 0
                for (run in runs) {
                    val x = padH + col * charWidth
                    val runWidth = run.text.length * charWidth
                    if (run.bg != canvasBg) {
                        bgPaint.color = run.bg
                        canvas.drawRect(x, y, x + runWidth, y + lineHeight, bgPaint)
                    }

                    val bold = (run.flags and 1) != 0
                    val dim = (run.flags and 2) != 0
                    val underline = (run.flags and 4) != 0
                    textPaint.isFakeBoldText = bold
                    textPaint.isUnderlineText = underline
                    textPaint.color = if (dim) dimColor(run.fg) else run.fg

                    if (underline || run.text.any { it != ' ' }) {
                        canvas.drawText(run.text, x, y + baselineOffset, textPaint)
                    }
                    col += run.text.length
                }
            }

            if (searchHits.isNotEmpty()) {
                val absLine = startAbsLine + r
                for (i in searchHits.indices) {
                    val hit = searchHits[i]
                    if (hit.absLine != absLine) continue
                    val startCol = hit.col.coerceIn(0, f.cols)
                    val endCol = (hit.col + hit.len).coerceIn(startCol, f.cols)
                    if (endCol > startCol) {
                        bgPaint.color = if (i == activeSearchIndex) 0x8858A6FF.toInt() else 0x55E0B050.toInt()
                        canvas.drawRect(
                            padH + startCol * charWidth, y,
                            padH + endCol * charWidth, y + lineHeight, bgPaint
                        )
                    }
                }
            }

            for (link in f.links) {
                val cols = link.range.colsInRow(r, f.cols) ?: continue
                val underlineY = y + lineHeight - resources.displayMetrics.density
                bgPaint.color = TerminalTheme.ACCENT
                canvas.drawRect(
                    padH + cols.first * charWidth, underlineY,
                    padH + (cols.last + 1) * charWidth, y + lineHeight, bgPaint
                )
            }

            if (f.cursorVisible && r == f.cursorRow && f.cursorCol in 0 until f.cols) {
                val cx = padH + f.cursorCol * charWidth
                canvas.drawRect(cx, y, cx + charWidth, y + lineHeight, cursorPaint)
                val charUnder = charAt(runs, f.cursorCol)
                if (charUnder != ' ') {
                    textPaint.isFakeBoldText = false
                    textPaint.isUnderlineText = false
                    textPaint.color = canvasBg
                    canvas.drawText(charUnder.toString(), cx, y + baselineOffset, textPaint)
                }
            }
            y += lineHeight
        }

        selection()?.let { sel ->
            bgPaint.color = TerminalTheme.SELECTION_BG
            for (r in sel.startRow..sel.endRow) {
                val cols = sel.colsInRow(r, f.cols) ?: continue
                val top = padV + r * lineHeight
                canvas.drawRect(
                    padH + cols.first * charWidth, top,
                    padH + (cols.last + 1) * charWidth, top + lineHeight, bgPaint
                )
            }
            for (atEnd in listOf(false, true)) {
                val (hx, hy) = handleCenter(sel, atEnd)
                canvas.drawCircle(hx, hy, handleRadius, handlePaint)
            }
        }

        if (scrollBack > 0) {
            val label = "History -$scrollBack  (tap for live)"
            val tw = badgeTextPaint.measureText(label)
            val dp = resources.displayMetrics.density
            val left = width - padH - tw - 16 * dp
            val top = padV.toFloat()
            bgPaint.color = TerminalTheme.BG_KEY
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
}
