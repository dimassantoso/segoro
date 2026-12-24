package com.segoro.terminal.core

import android.graphics.Color
import android.util.Base64
import org.json.JSONArray
import java.nio.charset.StandardCharsets

data class RenderRun(
    val text: String,
    val fg: Int,
    val bg: Int,
    val flags: Int
)

data class SearchHit(
    val absLine: Int,
    val scrollBack: Int,
    val row: Int,
    val col: Int,
    val len: Int
)

class ParsedFrame(
    val cols: Int,
    val rows: Int,
    val cursorCol: Int,
    val cursorRow: Int,
    val cursorVisible: Boolean,
    val scrollbackLen: Int,
    val altScreen: Boolean,
    val mouseMode: Int,
    val defaultBg: Int,
    val appCursorKeys: Boolean,
    val bracketedPaste: Boolean,
    val bellCount: Long,
    val title: String,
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
        val mouseMode = headerParts.getOrNull(7)?.toIntOrNull() ?: 0
        val defaultBg = headerParts.getOrNull(8)?.takeIf { it.length == 6 }
            ?.let { parseHexRgb(it, 0, DEFAULT_BG) }
            ?: DEFAULT_BG
        val modeFlags = headerParts.getOrNull(9)?.toIntOrNull() ?: 0
        val appCursorKeys = (modeFlags and 1) != 0
        val bracketedPaste = (modeFlags and 2) != 0
        val bellCount = headerParts.getOrNull(10)?.toLongOrNull() ?: 0L
        val title = decodeTitle(headerParts)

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
            lines.add(parseRuns(lineStr, defaultBg))
        }
        return ParsedFrame(
            cols, rows, cursorCol, cursorRow, cursorVisible,
            scrollbackLen, altScreen, mouseMode, defaultBg,
            appCursorKeys, bracketedPaste, bellCount, title, lines
        )
    }

    /** Reads only the terminal title, for tabs that are not on screen. */
    fun parseTitle(encoded: String): String =
        decodeTitle(encoded.substringBefore('\n').split(','))

    private fun decodeTitle(headerParts: List<String>): String =
        headerParts.getOrNull(11)?.takeIf { it.isNotEmpty() }?.let { b64 ->
            runCatching {
                String(Base64.decode(b64, Base64.DEFAULT), StandardCharsets.UTF_8)
            }.getOrDefault("")
        } ?: ""

    fun parseSearchHits(json: String?): List<SearchHit> {
        if (json.isNullOrEmpty()) return emptyList()
        val arr = runCatching { JSONArray(json) }.getOrNull() ?: return emptyList()
        val out = ArrayList<SearchHit>(arr.length())
        for (i in 0 until arr.length()) {
            val obj = arr.optJSONObject(i) ?: continue
            out.add(
                SearchHit(
                    absLine = obj.optInt("abs_line", 0),
                    scrollBack = obj.optInt("scroll_back", 0),
                    row = obj.optInt("row", 0),
                    col = obj.optInt("col", 0),
                    len = obj.optInt("len", 0)
                )
            )
        }
        return out
    }

    fun parseProfileNames(json: String?): List<String> {
        if (json.isNullOrEmpty()) return listOf("True Black")
        val arr = runCatching { JSONArray(json) }.getOrNull() ?: return listOf("True Black")
        val out = ArrayList<String>(arr.length())
        for (i in 0 until arr.length()) {
            val name = arr.optString(i)
            if (name.isNotEmpty()) out.add(name)
        }
        return if (out.isEmpty()) listOf("True Black") else out
    }

    private fun parseRuns(line: String, defaultBg: Int): List<RenderRun> {
        if (line.isEmpty()) return emptyList()
        val runs = ArrayList<RenderRun>(4)
        var fg = DEFAULT_FG
        var bg = defaultBg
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
