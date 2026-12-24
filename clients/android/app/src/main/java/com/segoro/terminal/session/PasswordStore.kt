package com.segoro.terminal.session

import android.content.Context
import java.io.File
import java.nio.charset.StandardCharsets
import java.security.MessageDigest

/**
 * SSH passwords the user chose to save, encrypted with the Android Keystore.
 * Each one belongs to an exact `user@host:port`, so it is never offered to another server.
 */
class PasswordStore(context: Context) {
    private val files = EncryptedFiles(File(context.filesDir, "ssh_passwords"), "segoro_ssh_passwords_v1")

    fun has(target: SshTarget): Boolean = files.exists(name(target))

    fun load(target: SshTarget): String? {
        val bytes = files.read(name(target)) ?: return null
        return try {
            String(bytes, StandardCharsets.UTF_8).ifEmpty { null }
        } finally {
            bytes.fill(0)
        }
    }

    fun save(target: SshTarget, password: String): Boolean {
        val bytes = password.toByteArray(StandardCharsets.UTF_8)
        return try {
            files.write(name(target), bytes)
            true
        } catch (_: Exception) {
            files.delete(name(target))
            false
        } finally {
            bytes.fill(0)
        }
    }

    fun delete(target: SshTarget) = files.delete(name(target))

    /** Deletes every password whose host is no longer saved. */
    fun retainOnly(targets: Collection<SshTarget>) {
        val keep = targets.mapTo(HashSet()) { name(it) }
        files.names().filterNot { it in keep }.forEach { files.delete(it) }
    }

    private fun name(target: SshTarget): String =
        MessageDigest.getInstance("SHA-256")
            .digest("${target.user}@${target.host}:${target.port}".toByteArray(StandardCharsets.UTF_8))
            .joinToString("") { "%02x".format(it) }
}
