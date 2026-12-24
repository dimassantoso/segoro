package com.segoro.terminal.session

import android.content.Context
import org.json.JSONArray
import org.json.JSONObject
import java.util.UUID

data class SavedHost(
    val id: String,
    val label: String,
    val user: String,
    val host: String,
    val port: Int = 22,
    val keyId: String? = null
) {
    fun toTarget(): SshTarget = SshTarget(user, host, port)

    fun subtitle(): String = if (port == 22) "$user@$host" else "$user@$host:$port"
}

/**
 * Stores SSH host bookmarks in app-private SharedPreferences.
 * Never persists passwords, passphrases, or private key bytes.
 */
class HostStore(context: Context) {
    companion object {
        private const val PREFS = "segoro_hosts"
        private const val KEY_HOSTS_JSON = "hosts_json"
        private const val MAX_HOSTS = 200
        private const val MAX_LABEL_LEN = 48
    }

    private val prefs = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)

    fun list(): List<SavedHost> {
        val raw = prefs.getString(KEY_HOSTS_JSON, null) ?: return emptyList()
        val arr = runCatching { JSONArray(raw) }.getOrNull() ?: return emptyList()
        val out = ArrayList<SavedHost>(arr.length())
        for (i in 0 until arr.length()) {
            val obj = arr.optJSONObject(i) ?: continue
            val id = obj.optString("id").trim()
            val user = obj.optString("user").trim()
            val host = obj.optString("host").trim()
            val port = obj.optInt("port", 22)
            if (id.isEmpty() || TerminalSessionManager.validateTarget(user, host, port).isFailure) {
                continue
            }
            val label = obj.optString("label").trim().ifEmpty { "$user@$host" }.take(MAX_LABEL_LEN)
            val keyId = obj.optString("keyId").trim().takeIf { it.isNotEmpty() }
            out.add(SavedHost(id, label, user, host, port, keyId))
        }
        return out
    }

    fun findById(id: String): SavedHost? = list().firstOrNull { it.id == id }

    fun upsert(
        label: String,
        user: String,
        host: String,
        port: Int,
        keyId: String? = null,
        existingId: String? = null
    ): Result<SavedHost> {
        val validated = TerminalSessionManager.validateTarget(user, host, port)
            .getOrElse { return Result.failure(it) }
        val cleanLabel = label.trim().ifEmpty { validated.display() }.take(MAX_LABEL_LEN)
        val cleanKeyId = keyId?.trim()?.takeIf { it.isNotEmpty() }

        val current = list().toMutableList()
        val id = existingId?.takeIf { it.isNotBlank() } ?: UUID.randomUUID().toString()
        val entry = SavedHost(id, cleanLabel, validated.user, validated.host, validated.port, cleanKeyId)
        val idx = current.indexOfFirst { it.id == id }
        if (idx >= 0) {
            current[idx] = entry
        } else {
            if (current.size >= MAX_HOSTS) {
                return Result.failure(IllegalStateException("Host limit ($MAX_HOSTS) reached"))
            }
            current.add(0, entry)
        }
        saveAll(current)
        return Result.success(entry)
    }

    fun delete(id: String) {
        val updated = list().filterNot { it.id == id }
        saveAll(updated)
    }

    fun clearKeyReferences(keyId: String) {
        val updated = list().map { if (it.keyId == keyId) it.copy(keyId = null) else it }
        saveAll(updated)
    }

    private fun saveAll(hosts: List<SavedHost>) {
        val arr = JSONArray()
        for (h in hosts) {
            val obj = JSONObject()
                .put("id", h.id)
                .put("label", h.label)
                .put("user", h.user)
                .put("host", h.host)
                .put("port", h.port)
            if (h.keyId != null) {
                obj.put("keyId", h.keyId)
            }
            arr.put(obj)
        }
        prefs.edit().putString(KEY_HOSTS_JSON, arr.toString()).apply()
    }
}
