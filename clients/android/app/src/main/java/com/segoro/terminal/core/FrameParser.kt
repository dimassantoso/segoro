package com.segoro.terminal.core

import android.graphics.Color

data class RenderRun(
    val text: String,
    val fg: Int,
    val bg: Int,
    val flags: Int
)

class ParsedFrame(
    val cols: Int,
    val rows: Int,
    val cursorCol: Int,
    val cursorRow: Int,
    val cursorVisible: Boolean,
    val scrollbackLen: Int,
    val altScreen: Boolean,
    val lines: List<List<RenderRun>>
) {
    val rowTexts: List<String> = lines.map { runs -> runs.joinToString("") { it.text } }
    val links: List<TerminalLink> = TerminalText.findLinks(rowTexts, cols)
}

/**
 * Decodes the compact ANSI frame format emitted by `crates/segoro-core/src/ffi/frame.rs`.
 */
object FrameParser {
    private val DEFAULT_FG = Color.parseColor("#F2F2F2")
    private val DEFAULT_BG = Color.BLACK

    fun parse(encoded: String): ParsedFrame? {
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
        var fg = DEFAULT_FG
        var bg = DEFAULT_BG
        var flags = 0
        var i = 0
        val n = line.length

        while (i < n) {
            if (line[i] == '\u0001') {
                val endStyle = line.indexOf('\u0002', i + 1)
                if (endStyle > i + 1) {
                    val spec = line.substring(i + 1, endStyle)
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
