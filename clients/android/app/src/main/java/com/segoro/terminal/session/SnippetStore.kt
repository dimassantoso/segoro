package com.segoro.terminal.session

import android.content.Context
import org.json.JSONArray
import org.json.JSONObject
import java.util.UUID

data class SavedSnippet(
    val id: String,
    val label: String,
    val command: String,
    val sendEnter: Boolean = true
)

/**
 * Reusable quick-command snippets persisted in app-private SharedPreferences.
 */
class SnippetStore(context: Context) {
    companion object {
        private const val PREFS = "segoro_snippets"
        private const val KEY_JSON = "snippets_json"
        private const val KEY_SEEDED = "seeded_v1"
        private const val MAX_SNIPPETS = 100
        private const val MAX_LABEL_LEN = 40
        private const val MAX_CMD_LEN = 2048
    }

    private val prefs = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)

    init {
        if (!prefs.getBoolean(KEY_SEEDED, false)) {
            val defaults = listOf(
                SavedSnippet(UUID.randomUUID().toString(), "tmux attach", "tmux attach || tmux", true),
                SavedSnippet(UUID.randomUUID().toString(), "docker ps", "docker ps --format 'table {{.Names}}\\t{{.Status}}'", true),
                SavedSnippet(UUID.randomUUID().toString(), "disk usage", "df -h", true),
                SavedSnippet(UUID.randomUUID().toString(), "htop", "htop", true)
            )
            saveAll(defaults)
            prefs.edit().putBoolean(KEY_SEEDED, true).apply()
        }
    }

    fun list(): List<SavedSnippet> {
        val raw = prefs.getString(KEY_JSON, null) ?: return emptyList()
        val arr = runCatching { JSONArray(raw) }.getOrNull() ?: return emptyList()
        val out = ArrayList<SavedSnippet>(arr.length())
        for (i in 0 until arr.length()) {
            val obj = arr.optJSONObject(i) ?: continue
            val id = obj.optString("id").trim()
            val cmd = obj.optString("command")
            if (id.isEmpty() || cmd.isBlank()) continue
            val label = obj.optString("label").trim().ifEmpty { cmd.take(24) }.take(MAX_LABEL_LEN)
            val sendEnter = obj.optBoolean("sendEnter", true)
            out.add(SavedSnippet(id, label, cmd.take(MAX_CMD_LEN), sendEnter))
        }
        return out
    }

    fun upsert(label: String, command: String, sendEnter: Boolean, existingId: String? = null): Result<SavedSnippet> {
        val cleanCmd = command.trim().take(MAX_CMD_LEN)
        if (cleanCmd.isEmpty()) {
            return Result.failure(IllegalArgumentException("Command cannot be empty"))
        }
        val cleanLabel = label.trim().ifEmpty { cleanCmd.take(24) }.take(MAX_LABEL_LEN)
        val current = list().toMutableList()
        val id = existingId?.takeIf { it.isNotBlank() } ?: UUID.randomUUID().toString()
        val item = SavedSnippet(id, cleanLabel, cleanCmd, sendEnter)
        val idx = current.indexOfFirst { it.id == id }
        if (idx >= 0) {
            current[idx] = item
        } else {
            if (current.size >= MAX_SNIPPETS) {
                return Result.failure(IllegalStateException("Snippet limit ($MAX_SNIPPETS) reached"))
            }
            current.add(item)
        }
        saveAll(current)
        return Result.success(item)
    }

    fun delete(id: String) {
        saveAll(list().filterNot { it.id == id })
    }

    private fun saveAll(items: List<SavedSnippet>) {
        val arr = JSONArray()
        for (s in items) {
            arr.put(
                JSONObject()
                    .put("id", s.id)
                    .put("label", s.label)
                    .put("command", s.command)
                    .put("sendEnter", s.sendEnter)
            )
        }
        prefs.edit().putString(KEY_JSON, arr.toString()).apply()
    }
}
