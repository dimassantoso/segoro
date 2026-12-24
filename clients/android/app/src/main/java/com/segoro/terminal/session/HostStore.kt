package com.segoro.terminal.session

import android.content.Context
import org.json.JSONArray
import org.json.JSONObject
import java.util.UUID

data class LocalForward(
    val localPort: Int,
    val remoteHost: String,
    val remotePort: Int
) {
    fun specString(): String = "$localPort:$remoteHost:$remotePort"
}

data class SavedHost(
    val id: String,
    val label: String,
    val user: String,
    val host: String,
    val port: Int = 22,
    val keyId: String? = null,
    val jumpHostId: String? = null,
    val localForwards: List<LocalForward> = emptyList(),
    val autoReconnect: Boolean = true
) {
    fun toTarget(): SshTarget = SshTarget(user, host, port)

    fun subtitle(): String = if (port == 22) "$user@$host" else "$user@$host:$port"
}

/**
 * Stores SSH host bookmarks in app-private SharedPreferences.
 * Passwords the user chose to save are kept apart, encrypted, in [passwords].
 */
class HostStore(context: Context) {
    companion object {
        private const val PREFS = "segoro_hosts"
        private const val KEY_HOSTS_JSON = "hosts_json"
        private const val MAX_HOSTS = 200
        private const val MAX_LABEL_LEN = 48
        private const val MAX_FORWARDS = 16

        fun parseLocalForwardsInput(raw: String): Result<List<LocalForward>> {
            val cleaned = raw.trim()
            if (cleaned.isEmpty()) return Result.success(emptyList())
            val out = ArrayList<LocalForward>()
            val items = cleaned.split(Regex("""[\s,;]+""")).filter { it.isNotEmpty() }
            if (items.size > MAX_FORWARDS) {
                return Result.failure(IllegalArgumentException("Max $MAX_FORWARDS port forwards allowed"))
            }
            for (item in items) {
                val parts = item.split(':')
                if (parts.size != 3) {
                    return Result.failure(IllegalArgumentException("Invalid forward '$item' (use local:host:remote)"))
                }
                val lp = parts[0].toIntOrNull()
                val rh = parts[1].trim()
                val rp = parts[2].toIntOrNull()
                if (lp == null || lp !in 1024..65535) {
                    return Result.failure(IllegalArgumentException("Local port must be 1024 to 65535"))
                }
                if (rp == null || rp !in 1..65535) {
                    return Result.failure(IllegalArgumentException("Remote port must be 1 to 65535"))
                }
                if (TerminalSessionManager.validateTarget("u", rh, rp).isFailure) {
                    return Result.failure(IllegalArgumentException("Invalid forward host: $rh"))
                }
                out.add(LocalForward(lp, rh, rp))
            }
            return Result.success(out)
        }
    }

    private val prefs = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
    val passwords = PasswordStore(context)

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
            val jumpHostId = obj.optString("jumpHostId").trim().takeIf { it.isNotEmpty() && it != id }
            val autoReconnect = obj.optBoolean("autoReconnect", true)
            val forwards = ArrayList<LocalForward>()
            val fwdArr = obj.optJSONArray("localForwards")
            if (fwdArr != null) {
                for (fi in 0 until minOf(fwdArr.length(), MAX_FORWARDS)) {
                    val fobj = fwdArr.optJSONObject(fi) ?: continue
                    val lp = fobj.optInt("localPort", 0)
                    val rh = fobj.optString("remoteHost").trim()
                    val rp = fobj.optInt("remotePort", 0)
                    if (lp in 1024..65535 && rp in 1..65535 && TerminalSessionManager.validateTarget("u", rh, rp).isSuccess) {
                        forwards.add(LocalForward(lp, rh, rp))
                    }
                }
            }
            out.add(SavedHost(id, label, user, host, port, keyId, jumpHostId, forwards, autoReconnect))
        }
        return out
    }

    fun findByTarget(target: SshTarget): SavedHost? = list().firstOrNull { it.toTarget() == target }

    fun findById(id: String): SavedHost? = list().firstOrNull { it.id == id }

    fun upsert(
        label: String,
        user: String,
        host: String,
        port: Int,
        keyId: String? = null,
        jumpHostId: String? = null,
        localForwards: List<LocalForward> = emptyList(),
        autoReconnect: Boolean = true,
        existingId: String? = null
    ): Result<SavedHost> {
        val validated = TerminalSessionManager.validateTarget(user, host, port)
            .getOrElse { return Result.failure(it) }
        val cleanLabel = label.trim().ifEmpty { validated.display() }.take(MAX_LABEL_LEN)
        val cleanKeyId = keyId?.trim()?.takeIf { it.isNotEmpty() }
        val id = existingId?.takeIf { it.isNotBlank() } ?: UUID.randomUUID().toString()
        val cleanJumpId = jumpHostId?.trim()?.takeIf { it.isNotEmpty() && it != id }

        val current = list().toMutableList()
        val entry = SavedHost(
            id, cleanLabel, validated.user, validated.host, validated.port,
            cleanKeyId, cleanJumpId, localForwards.take(MAX_FORWARDS), autoReconnect
        )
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
        val updated = list()
            .filterNot { it.id == id }
            .map { if (it.jumpHostId == id) it.copy(jumpHostId = null) else it }
        saveAll(updated)
    }

    fun clearKeyReferences(keyId: String) {
        val updated = list().map { if (it.keyId == keyId) it.copy(keyId = null) else it }
        saveAll(updated)
    }

    /**
     * Imports validated host records emitted by `NativeBridge.parseSshConfigJson`.
     * Returns the count of newly added hosts.
     */
    fun importFromSshConfigJson(json: String): Int {
        val arr = runCatching { JSONArray(json) }.getOrNull() ?: return 0
        val existing = list().toMutableList()
        val existingKeys = existing.map { "${it.user}@${it.host}:${it.port}" }.toMutableSet()
        val aliasToId = existing.associate { it.label to it.id }.toMutableMap()
        val pendingJumpAliases = HashMap<String, String>()
        var imported = 0

        for (i in 0 until arr.length()) {
            if (existing.size >= MAX_HOSTS) break
            val obj = arr.optJSONObject(i) ?: continue
            val alias = obj.optString("alias").trim()
            val hostname = obj.optString("hostname").trim().ifEmpty { alias }
            val user = obj.optString("user").trim().ifEmpty { "root" }
            val port = obj.optInt("port", 22)
            if (alias.isEmpty() || TerminalSessionManager.validateTarget(user, hostname, port).isFailure) {
                continue
            }
            val key = "$user@$hostname:$port"
            if (!existingKeys.add(key)) continue

            val forwards = ArrayList<LocalForward>()
            val fwdArr = obj.optJSONArray("local_forwards")
            if (fwdArr != null) {
                for (fi in 0 until minOf(fwdArr.length(), MAX_FORWARDS)) {
                    val fobj = fwdArr.optJSONObject(fi) ?: continue
                    val lp = fobj.optInt("local_port", 0)
                    val rh = fobj.optString("remote_host").trim()
                    val rp = fobj.optInt("remote_port", 0)
                    if (lp in 1024..65535 && rp in 1..65535 && TerminalSessionManager.validateTarget("u", rh, rp).isSuccess) {
                        forwards.add(LocalForward(lp, rh, rp))
                    }
                }
            }

            val id = UUID.randomUUID().toString()
            val entry = SavedHost(id, alias.take(MAX_LABEL_LEN), user, hostname, port, null, null, forwards, true)
            existing.add(entry)
            aliasToId[alias] = id
            val jumpAlias = obj.optString("proxy_jump").trim()
            if (jumpAlias.isNotEmpty() && jumpAlias != "null") {
                pendingJumpAliases[id] = jumpAlias
            }
            imported += 1
        }

        if (pendingJumpAliases.isNotEmpty()) {
            for (i in existing.indices) {
                val h = existing[i]
                val jumpAlias = pendingJumpAliases[h.id] ?: continue
                val jumpId = aliasToId[jumpAlias] ?: continue
                if (jumpId != h.id) {
                    existing[i] = h.copy(jumpHostId = jumpId)
                }
            }
        }

        if (imported > 0) {
            saveAll(existing)
        }
        return imported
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
                .put("autoReconnect", h.autoReconnect)
            if (h.keyId != null) obj.put("keyId", h.keyId)
            if (h.jumpHostId != null) obj.put("jumpHostId", h.jumpHostId)
            if (h.localForwards.isNotEmpty()) {
                val fArr = JSONArray()
                for (f in h.localForwards) {
                    fArr.put(
                        JSONObject()
                            .put("localPort", f.localPort)
                            .put("remoteHost", f.remoteHost)
                            .put("remotePort", f.remotePort)
                    )
                }
                obj.put("localForwards", fArr)
            }
            arr.put(obj)
        }
        prefs.edit().putString(KEY_HOSTS_JSON, arr.toString()).apply()
        passwords.retainOnly(hosts.map { it.toTarget() })
    }
}
