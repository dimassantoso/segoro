package com.segoro.terminal.core

/** Inclusive cell range within the visible rows, in reading order. */
data class CellRange(val startRow: Int, val startCol: Int, val endRow: Int, val endCol: Int) {
    fun contains(row: Int, col: Int): Boolean = colsInRow(row, Int.MAX_VALUE)?.contains(col) == true

    /** Columns covered in [row], or null when the row is outside the range. */
    fun colsInRow(row: Int, cols: Int): IntRange? {
        if (row !in startRow..endRow) return null
        return (if (row == startRow) startCol else 0)..(if (row == endRow) endCol else cols - 1)
    }
}

class TerminalLink(val url: String, val range: CellRange)

/** Pure text logic for selection and link detection over the visible terminal rows. */
object TerminalText {
    private val URL = Regex("""(?:https?://|www\.)[^\s<>"'`{}|\\^\u2500-\u259F]+""", RegexOption.IGNORE_CASE)
    private const val WORD_PUNCTUATION = "_-./~@:%+=#?&"

    private fun isBlockArt(ch: Char) = ch in '\u2500'..'\u259F'

    /** True when [row] is filled to the last column and its text carries on in the next row. */
    private fun continues(rows: List<String>, row: Int, cols: Int): Boolean {
        val last = rows[row].getOrNull(cols - 1) ?: return false
        val next = rows.getOrNull(row + 1)?.firstOrNull() ?: return false
        return last != ' ' && next != ' ' && !isBlockArt(last) && !isBlockArt(next)
    }

    fun findLinks(rows: List<String>, cols: Int): List<TerminalLink> {
        val links = ArrayList<TerminalLink>()
        var row = 0
        while (row < rows.size) {
            val first = row
            while (row < rows.size - 1 && continues(rows, row, cols)) row++
            // Every row but the last is at least `cols` long, so offsets map straight back to cells
            val line = (first..row).joinToString("") { if (it < row) rows[it].take(cols) else rows[it] }
            for (match in URL.findAll(line)) {
                val text = trimUrl(match.value)
                if (text.substringAfter("://").removePrefix("www.").isEmpty()) continue
                val start = match.range.first
                val end = start + text.length - 1
                val url = if (text.startsWith("www.", ignoreCase = true)) "https://$text" else text
                links.add(TerminalLink(url, CellRange(first + start / cols, start % cols, first + end / cols, end % cols)))
            }
            row++
        }
        return links
    }

    /** Drop sentence punctuation and closing brackets that were not opened inside the URL. */
    private fun trimUrl(raw: String): String {
        var s = raw
        while (s.isNotEmpty()) {
            val c = s.last()
            val drop = when (c) {
                ')' -> s.count { it == ')' } > s.count { it == '(' }
                ']' -> s.count { it == ']' } > s.count { it == '[' }
                else -> c in ".,;:!?*"
            }
            if (!drop) break
            s = s.dropLast(1)
        }
        return s
    }

    /** Word (path, flag, identifier) around a cell, or null when the cell is blank. */
    fun wordAt(rows: List<String>, row: Int, col: Int): CellRange? {
        val line = rows.getOrNull(row) ?: return null
        val ch = line.getOrNull(col) ?: return null
        if (ch == ' ') return null
        fun isWord(c: Char) = c.isLetterOrDigit() || c in WORD_PUNCTUATION
        var a = col
        var b = col
        if (isWord(ch)) {
            while (a > 0 && isWord(line[a - 1])) a--
            while (b < line.length - 1 && isWord(line[b + 1])) b++
        }
        return CellRange(row, a, row, b)
    }

    /** Selected text with padding trimmed and soft-wrapped rows joined back together. */
    fun extract(rows: List<String>, cols: Int, range: CellRange): String {
        val out = StringBuilder()
        for (row in range.startRow..minOf(range.endRow, rows.size - 1)) {
            val line = rows[row]
            val span = range.colsInRow(row, maxOf(cols, line.length)) ?: continue
            val from = span.first.coerceAtMost(line.length)
            val part = line.substring(from, (span.last + 1).coerceIn(from, line.length))
            when {
                row == range.endRow -> out.append(part.trimEnd())
                continues(rows, row, cols) -> out.append(part)
                else -> out.append(part.trimEnd()).append('\n')
            }
        }
        return out.toString()
    }
}
